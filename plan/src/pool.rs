//! Interned strings by id.
//!
//! Static and mapped plans borrow pre-validated UTF-8 spans directly from the
//! input bytes with compact checkpoints and zero per-lookup UTF-8 revalidation.
//! Owned plans keep flat validated text by default so looking up an id never
//! scans an owned string again; callers may opt into lazily materialized 16 KiB
//! LZ4 pages via `PlanInput::decode_paged_strings`. Later additions keep their
//! ids.

use crate::{
    bytes::{from_utf8, Reader, Writer},
    PlanError,
};
use alloc::{borrow::ToOwned, boxed::Box, string::String, vec::Vec};

const STATIC_PAGE_SHIFT: usize = 13;
const PAGED_MIN_BYTES: usize = 64 * 1024;
const PAGED_TARGET_BYTES: usize = 16 * 1024;
const PAGED_MAX_BYTES: usize = 32 * 1024;
const PAGED_ID_BUCKET_SHIFT: usize = 6;
const RAW_PAGE_FLAG: u32 = 1 << 31;
const SOLO_PAGE_FLAG: u32 = 1 << 30;
const PAGE_LEN_MASK: u32 = !(RAW_PAGE_FLAG | SOLO_PAGE_FLAG);

#[cfg(not(exact_core_no_std))]
type PageCell = std::sync::OnceLock<Box<str>>;
#[cfg(exact_core_no_std)]
type PageCell = core::cell::OnceCell<Box<str>>;

struct PagedPool {
    count: u32,
    /// Relative end offset within its page for each string (0 for solo >64 KiB strings).
    ends: Box<[u16]>,
    /// First string id of each page (`pages + 1` entries, ending at `count`).
    page_first_id: Box<[u32]>,
    /// First page index covering each `1 << PAGED_ID_BUCKET_SHIFT` string-id bucket.
    id_buckets: Box<[u16]>,
    /// Concatenated LZ4-compressed (or raw when `RAW_PAGE_FLAG` is set) page payloads.
    compressed: Box<[u8]>,
    /// Byte offset in `compressed` of each page (`pages + 1` entries).
    comp_offsets: Box<[u32]>,
    /// Uncompressed UTF-8 length of each page plus `RAW_PAGE_FLAG` / `SOLO_PAGE_FLAG`.
    page_raw_len: Box<[u32]>,
    /// Lazily materialized pages; never evicted so `&str` borrows stay valid.
    decoded: Box<[PageCell]>,
}

impl Clone for PagedPool {
    fn clone(&self) -> Self {
        let decoded = (0..self.decoded.len())
            .map(|_| PageCell::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        PagedPool {
            count: self.count,
            ends: self.ends.clone(),
            page_first_id: self.page_first_id.clone(),
            id_buckets: self.id_buckets.clone(),
            compressed: self.compressed.clone(),
            comp_offsets: self.comp_offsets.clone(),
            page_raw_len: self.page_raw_len.clone(),
            decoded,
        }
    }
}

#[derive(Clone)]
struct StaticPool {
    /// Wire records `[len: u32 LE][utf8]` borrowed directly from the plan bytes.
    raw: &'static [u8],
    /// Exclusive byte end in `raw` of each record (`[len: u32 LE][utf8]`).
    ends: Box<[u32]>,
    /// Pre-validated zero-copy `&'static str` spans covering every string in `raw`.
    spans: Box<[&'static str]>,
    /// Start byte offset in `raw` of each span in `spans`.
    span_starts: Box<[u32]>,
    /// Last span index with `span_starts[i] <= page_start` for each 8 KiB page of `raw`.
    page_spans: Box<[u32]>,
}

impl StaticPool {
    fn decode(
        n: usize,
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: &'static [u8],
    ) -> Result<Self, PlanError> {
        let start = whole.len() - r.remaining();
        let mut ends = Vec::with_capacity(r.reserve(n, 4));
        let mut spans: Vec<&'static str> = Vec::new();
        let mut span_starts: Vec<u32> = Vec::new();
        let mut span_start = 0usize;
        for _ in 0..n {
            let rec_start = whole.len() - r.remaining() - start;
            let len = match r.count() {
                Ok(len) => len,
                Err(err) => {
                    if rec_start > span_start
                        && from_utf8(&lent[start + span_start..start + rec_start]).is_err()
                    {
                        return Err(PlanError::BadUtf8);
                    }
                    return Err(err);
                }
            };
            if let Err(err) = r.bytes(len) {
                if rec_start > span_start
                    && from_utf8(&lent[start + span_start..start + rec_start]).is_err()
                {
                    return Err(PlanError::BadUtf8);
                }
                return Err(err);
            }
            let rec_end = whole.len() - r.remaining() - start;
            ends.push(u32::try_from(rec_end).map_err(|_| PlanError::BadCount(u32::MAX))?);
            // A 4-byte LE length with no high bit set is four ASCII bytes, so the
            // record stays inside the current valid UTF-8 span without breaking.
            if (len as u32) & 0x8080_8080 != 0 {
                if rec_start > span_start {
                    let s = from_utf8(&lent[start + span_start..start + rec_start])
                        .map_err(|_| PlanError::BadUtf8)?;
                    spans.push(s);
                    span_starts.push(span_start as u32);
                }
                let s = from_utf8(&lent[start + rec_start + 4..start + rec_end])
                    .map_err(|_| PlanError::BadUtf8)?;
                spans.push(s);
                span_starts.push((rec_start + 4) as u32);
                span_start = rec_end;
            }
        }
        let pool_end = whole.len() - r.remaining() - start;
        if pool_end > span_start {
            let s = from_utf8(&lent[start + span_start..start + pool_end])
                .map_err(|_| PlanError::BadUtf8)?;
            spans.push(s);
            span_starts.push(span_start as u32);
        }
        let page_spans = if spans.len() <= 1 {
            Box::new([])
        } else {
            let pages = (pool_end >> STATIC_PAGE_SHIFT) + 1;
            let mut dir = Vec::with_capacity(pages);
            let mut cur = 0usize;
            for p in 0..pages {
                let page_off = (p << STATIC_PAGE_SHIFT) as u32;
                while cur + 1 < span_starts.len() && span_starts[cur + 1] <= page_off {
                    cur += 1;
                }
                dir.push(cur as u32);
            }
            dir.into_boxed_slice()
        };
        Ok(StaticPool {
            raw: &lent[start..start + pool_end],
            ends: ends.into_boxed_slice(),
            spans: spans.into_boxed_slice(),
            span_starts: span_starts.into_boxed_slice(),
            page_spans,
        })
    }

    #[inline]
    fn slice_span(&self, text_start: usize, text_end: usize) -> Option<&'static str> {
        let base0 = self.span_starts[0] as usize;
        let s0 = self.spans[0];
        if text_start >= base0 && text_end <= base0 + s0.len() {
            return s0.get(text_start - base0..text_end - base0);
        }
        let p = text_start >> STATIC_PAGE_SHIFT;
        let lo = *self.page_spans.get(p)? as usize;
        let idx = if lo + 1 == self.spans.len() || text_start < self.span_starts[lo + 1] as usize {
            lo
        } else {
            let hi = self.page_spans.get(p + 1).map_or(self.spans.len(), |&v| {
                (v as usize + 1).min(self.spans.len())
            });
            let rel = self.span_starts[lo..hi].partition_point(|&off| off as usize <= text_start);
            lo + rel.checked_sub(1)?
        };
        let base = self.span_starts[idx] as usize;
        self.spans[idx].get(text_start - base..text_end - base)
    }

    #[inline]
    fn get(&self, id: usize) -> Option<&'static str> {
        let text_end = *self.ends.get(id)? as usize;
        let text_start = if id == 0 {
            4
        } else {
            self.ends[id - 1] as usize + 4
        };
        self.slice_span(text_start, text_end)
    }
}

impl PagedPool {
    #[inline]
    fn page_of(&self, id: usize) -> usize {
        let bucket = id >> PAGED_ID_BUCKET_SHIFT;
        let lo = self.id_buckets[bucket] as usize;
        if id < self.page_first_id[lo + 1] as usize {
            return lo;
        }
        let pages = self.page_raw_len.len();
        let hi = self
            .id_buckets
            .get(bucket + 1)
            .map_or(pages, |&v| (v as usize + 1).min(pages));
        if lo + 2 == hi {
            lo + 1
        } else {
            lo + self.page_first_id[lo..hi].partition_point(|&first| first as usize <= id) - 1
        }
    }

    fn decompress_into(&self, page: usize, out: &mut Vec<u8>) {
        let meta = self.page_raw_len[page];
        let raw_len = (meta & PAGE_LEN_MASK) as usize;
        let payload = &self.compressed
            [self.comp_offsets[page] as usize..self.comp_offsets[page + 1] as usize];
        if meta & RAW_PAGE_FLAG != 0 {
            out.clear();
            out.extend_from_slice(payload);
        } else {
            lz4::decompress(payload, raw_len, out);
        }
    }

    fn decompress_page(&self, page: usize) -> Box<str> {
        let meta = self.page_raw_len[page];
        let raw_len = (meta & PAGE_LEN_MASK) as usize;
        let mut buf = Vec::with_capacity(raw_len);
        self.decompress_into(page, &mut buf);
        String::from_utf8(buf)
            .expect("validated plan string page")
            .into_boxed_str()
    }

    #[inline]
    fn slice_in_page<'a>(&self, page: usize, id: usize, text: &'a str) -> Option<&'a str> {
        if self.page_raw_len[page] & SOLO_PAGE_FLAG != 0 {
            return Some(text);
        }
        let first = self.page_first_id[page] as usize;
        let start = if id == first {
            0
        } else {
            self.ends[id - 1] as usize
        };
        let end = self.ends[id] as usize;
        text.get(start..end)
    }

    #[inline]
    fn get(&self, id: usize) -> Option<&str> {
        if id >= self.count as usize {
            return None;
        }
        let page = self.page_of(id);
        let text = self.decoded[page].get_or_init(|| self.decompress_page(page));
        self.slice_in_page(page, id, text)
    }

    fn page_str<'a>(&'a self, page: usize, scratch: &'a mut Vec<u8>) -> &'a str {
        if let Some(text) = self.decoded[page].get() {
            return text;
        }
        self.decompress_into(page, scratch);
        from_utf8(scratch).expect("validated plan string page")
    }

    fn contains(&self, needle: &str) -> bool {
        let mut scratch = Vec::new();
        for page in 0..self.page_raw_len.len() {
            let text = self.page_str(page, &mut scratch);
            if self.page_raw_len[page] & SOLO_PAGE_FLAG != 0 {
                if text == needle {
                    return true;
                }
                continue;
            }
            let first = self.page_first_id[page] as usize;
            let last = self.page_first_id[page + 1] as usize;
            let mut start = 0usize;
            for id in first..last {
                let end = self.ends[id] as usize;
                if &text[start..end] == needle {
                    return true;
                }
                start = end;
            }
        }
        false
    }

    fn encode_into(&self, w: &mut Writer) {
        let mut scratch = Vec::new();
        for page in 0..self.page_raw_len.len() {
            let text = self.page_str(page, &mut scratch);
            if self.page_raw_len[page] & SOLO_PAGE_FLAG != 0 {
                w.string(text);
                continue;
            }
            let first = self.page_first_id[page] as usize;
            let last = self.page_first_id[page + 1] as usize;
            let mut start = 0usize;
            for id in first..last {
                let end = self.ends[id] as usize;
                w.string(&text[start..end]);
                start = end;
            }
        }
    }

    fn decode(n: usize, total: usize, r: &mut Reader<'_>) -> Result<Pool, PlanError> {
        let mut ends = Vec::with_capacity(n);
        let mut page_first_id = Vec::with_capacity(total / PAGED_TARGET_BYTES + 2);
        let mut compressed = Vec::with_capacity(total / 3);
        let mut comp_offsets = Vec::with_capacity(total / PAGED_TARGET_BYTES + 2);
        let mut page_raw_len = Vec::with_capacity(total / PAGED_TARGET_BYTES + 1);
        page_first_id.push(0u32);
        comp_offsets.push(0u32);

        let mut page_buf = Vec::with_capacity(PAGED_TARGET_BYTES);
        let mut lz4_scratch = Vec::with_capacity(PAGED_TARGET_BYTES + 64);
        let mut hash_table = [0u16; 4096];
        let mut cur_first = 0usize;

        let flush_normal = |next_id: usize,
                            page_buf: &mut Vec<u8>,
                            lz4_scratch: &mut Vec<u8>,
                            hash_table: &mut [u16; 4096],
                            compressed: &mut Vec<u8>,
                            comp_offsets: &mut Vec<u32>,
                            page_raw_len: &mut Vec<u32>,
                            page_first_id: &mut Vec<u32>| {
            lz4::compress(page_buf, lz4_scratch, hash_table);
            if lz4_scratch.len() + 64 < page_buf.len() {
                compressed.extend_from_slice(lz4_scratch);
                page_raw_len.push(page_buf.len() as u32);
            } else {
                compressed.extend_from_slice(page_buf);
                page_raw_len.push((page_buf.len() as u32) | RAW_PAGE_FLAG);
            }
            comp_offsets.push(compressed.len() as u32);
            page_first_id.push(next_id as u32);
            page_buf.clear();
        };

        for i in 0..n {
            let word = r.str()?;
            if word.len() > PAGED_MAX_BYTES {
                if i > cur_first {
                    flush_normal(
                        i,
                        &mut page_buf,
                        &mut lz4_scratch,
                        &mut hash_table,
                        &mut compressed,
                        &mut comp_offsets,
                        &mut page_raw_len,
                        &mut page_first_id,
                    );
                }
                if word.len() <= u16::MAX as usize {
                    ends.push(word.len() as u16);
                    page_buf.extend_from_slice(word.as_bytes());
                    flush_normal(
                        i + 1,
                        &mut page_buf,
                        &mut lz4_scratch,
                        &mut hash_table,
                        &mut compressed,
                        &mut comp_offsets,
                        &mut page_raw_len,
                        &mut page_first_id,
                    );
                } else {
                    ends.push(0);
                    compressed.extend_from_slice(word.as_bytes());
                    let raw_len =
                        u32::try_from(word.len()).map_err(|_| PlanError::BadCount(u32::MAX))?;
                    page_raw_len.push(raw_len | RAW_PAGE_FLAG | SOLO_PAGE_FLAG);
                    comp_offsets.push(compressed.len() as u32);
                    page_first_id.push((i + 1) as u32);
                }
                cur_first = i + 1;
                continue;
            }
            if i > cur_first && page_buf.len() + word.len() > PAGED_TARGET_BYTES {
                flush_normal(
                    i,
                    &mut page_buf,
                    &mut lz4_scratch,
                    &mut hash_table,
                    &mut compressed,
                    &mut comp_offsets,
                    &mut page_raw_len,
                    &mut page_first_id,
                );
                cur_first = i;
            }
            page_buf.extend_from_slice(word.as_bytes());
            ends.push(page_buf.len() as u16);
            if page_buf.len() >= PAGED_TARGET_BYTES {
                flush_normal(
                    i + 1,
                    &mut page_buf,
                    &mut lz4_scratch,
                    &mut hash_table,
                    &mut compressed,
                    &mut comp_offsets,
                    &mut page_raw_len,
                    &mut page_first_id,
                );
                cur_first = i + 1;
            }
        }
        if n > cur_first {
            flush_normal(
                n,
                &mut page_buf,
                &mut lz4_scratch,
                &mut hash_table,
                &mut compressed,
                &mut comp_offsets,
                &mut page_raw_len,
                &mut page_first_id,
            );
        }

        let pages = page_raw_len.len();
        let buckets = ((n.saturating_sub(1)) >> PAGED_ID_BUCKET_SHIFT) + 1;
        let overhead = ends.len() * 2
            + page_first_id.len() * 4
            + buckets * 2
            + comp_offsets.len() * 4
            + page_raw_len.len() * 4
            + pages * core::mem::size_of::<PageCell>();
        let flat_cost = total + n * 4;
        if pages > u16::MAX as usize || compressed.len() + overhead > flat_cost - flat_cost / 8 {
            // Incompressible or tiny savings: materialize flat validated text once.
            let mut text = String::with_capacity(total);
            let mut flat_ends = Vec::with_capacity(n);
            let mut scratch = Vec::new();
            for page in 0..pages {
                let meta = page_raw_len[page];
                let raw_len = (meta & PAGE_LEN_MASK) as usize;
                let payload =
                    &compressed[comp_offsets[page] as usize..comp_offsets[page + 1] as usize];
                let bytes: &[u8] = if meta & RAW_PAGE_FLAG != 0 {
                    payload
                } else {
                    lz4::decompress(payload, raw_len, &mut scratch);
                    &scratch
                };
                let page_str = from_utf8(bytes).expect("validated plan string page");
                let base = text.len();
                text.push_str(page_str);
                if meta & SOLO_PAGE_FLAG != 0 {
                    flat_ends.push(text.len() as u32);
                } else {
                    let first = page_first_id[page] as usize;
                    let last = page_first_id[page + 1] as usize;
                    for &e in &ends[first..last] {
                        flat_ends.push((base + e as usize) as u32);
                    }
                }
            }
            return Ok(Pool::Text {
                text: text.into_boxed_str(),
                ends: flat_ends,
            });
        }

        let mut id_buckets = Vec::with_capacity(buckets);
        let mut cur = 0usize;
        for b in 0..buckets {
            let id = (b << PAGED_ID_BUCKET_SHIFT) as u32;
            while cur + 1 < pages && page_first_id[cur + 1] <= id {
                cur += 1;
            }
            id_buckets.push(cur as u16);
        }
        let decoded = (0..pages)
            .map(|_| PageCell::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        // Copy into an exact-sized slice rather than shrinking in-place so
        // allocators that retain over-capacity large blocks release the slack.
        let compressed: Box<[u8]> = if compressed.capacity() > compressed.len() + 4096 {
            Box::from(compressed.as_slice())
        } else {
            compressed.into_boxed_slice()
        };
        Ok(Pool::Paged(Box::new(PagedPool {
            count: n as u32,
            ends: ends.into_boxed_slice(),
            page_first_id: page_first_id.into_boxed_slice(),
            id_buckets: id_buckets.into_boxed_slice(),
            compressed,
            comp_offsets: comp_offsets.into_boxed_slice(),
            page_raw_len: page_raw_len.into_boxed_slice(),
            decoded,
        })))
    }
}

#[derive(Clone, Default)]
enum Pool {
    #[default]
    Empty,
    /// Validated flat UTF-8 text without wire lengths.
    Text { text: Box<str>, ends: Vec<u32> },
    /// Pre-validated zero-copy spans sliced directly from static or mapped wire bytes.
    Static(Box<StaticPool>),
    /// Owned LZ4-compressed 16 KiB pages decompressed lazily on `&str` lookup.
    Paged(Box<PagedPool>),
}

/// A plan's strings by id: the pool its bytes decoded to, then those interned since.
#[derive(Clone, Default)]
pub struct Strings {
    pool: Pool,
    /// Strings interned after the decode; their ids follow the pool's.
    extra: Vec<String>,
}

/// Reusable scratch reader for sequential or one-shot reads that must not pin
/// cold compressed pages in an owned paged pool.
pub(crate) struct StringReader<'a> {
    strings: &'a Strings,
    page: Option<usize>,
    scratch: Vec<u8>,
}

impl<'a> StringReader<'a> {
    pub(crate) fn new(strings: &'a Strings) -> Self {
        Self {
            strings,
            page: None,
            scratch: Vec::new(),
        }
    }

    pub(crate) fn get(&mut self, id: usize) -> Option<&str> {
        let Pool::Paged(paged) = &self.strings.pool else {
            return self.strings.get(id);
        };
        if id >= paged.count as usize {
            return self
                .strings
                .extra
                .get(id - paged.count as usize)
                .map(String::as_str);
        }
        let page = paged.page_of(id);
        if let Some(text) = paged.decoded[page].get() {
            return paged.slice_in_page(page, id, text);
        }
        if self.page != Some(page) {
            paged.decompress_into(page, &mut self.scratch);
            self.page = Some(page);
        }
        let text = from_utf8(&self.scratch).expect("validated plan string page");
        paged.slice_in_page(page, id, text)
    }
}

impl Strings {
    /// Decode the pool at `r`, which reads `whole`; `lent` is `whole` when it
    /// lives as long as the program, so the pool stays in it.
    #[cfg(test)]
    pub(crate) fn decode(
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: Option<&'static [u8]>,
    ) -> Result<Self, PlanError> {
        let n = r.count()?;
        Self::decode_count(n, r, whole, lent)
    }

    /// Decode an owned string pool with opt-in lazily materialized LZ4 pages.
    #[cfg(test)]
    pub(crate) fn decode_paged(r: &mut Reader<'_>) -> Result<Self, PlanError> {
        let n = r.count()?;
        Self::decode_paged_count(n, r)
    }

    /// Decode a non-empty string pool signaled by `pool_mask` bit 0 in Format-7.
    pub(crate) fn decode_nonempty(
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: Option<&'static [u8]>,
    ) -> Result<Self, PlanError> {
        let n = r.count()?;
        if n == 0 {
            return Err(PlanError::BadCount(0));
        }
        Self::decode_count(n, r, whole, lent)
    }

    /// Decode a non-empty owned string pool using opt-in lazily materialized LZ4 pages.
    pub(crate) fn decode_nonempty_paged(r: &mut Reader<'_>) -> Result<Self, PlanError> {
        let n = r.count()?;
        if n == 0 {
            return Err(PlanError::BadCount(0));
        }
        Self::decode_paged_count(n, r)
    }

    fn decode_count(
        n: usize,
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: Option<&'static [u8]>,
    ) -> Result<Self, PlanError> {
        if n == 0 {
            return Ok(Strings::default());
        }
        if let Some(bytes) = lent {
            let static_pool = StaticPool::decode(n, r, whole, bytes)?;
            return Ok(Strings {
                pool: Pool::Static(Box::new(static_pool)),
                extra: Vec::new(),
            });
        }
        // Count only complete records. The consuming pass must report an
        // earlier UTF-8 error before any later malformed length.
        let (total, _) = Self::scan_owned_total(n, r);
        Self::decode_flat(n, total, r)
    }

    fn decode_paged_count(n: usize, r: &mut Reader<'_>) -> Result<Self, PlanError> {
        if n == 0 {
            return Ok(Strings::default());
        }
        let (total, complete) = Self::scan_owned_total(n, r);
        if complete && total >= PAGED_MIN_BYTES {
            let pool = PagedPool::decode(n, total, r)?;
            return Ok(Strings {
                pool,
                extra: Vec::new(),
            });
        }
        Self::decode_flat(n, total, r)
    }

    fn scan_owned_total(n: usize, r: &Reader<'_>) -> (usize, bool) {
        let mut total = 0usize;
        let mut complete = true;
        let mut scan = r.clone();
        for _ in 0..n {
            let Ok(len) = scan.count() else {
                complete = false;
                break;
            };
            if scan.bytes(len).is_err() {
                complete = false;
                break;
            }
            total += len;
        }
        (total, complete)
    }

    fn decode_flat(n: usize, total: usize, r: &mut Reader<'_>) -> Result<Self, PlanError> {
        let mut ends = Vec::with_capacity(r.reserve(n, 4));
        let mut text = String::with_capacity(total);
        for _ in 0..n {
            let word = r.str()?;
            text.push_str(word);
            ends.push(u32::try_from(text.len()).map_err(|_| PlanError::BadCount(u32::MAX))?);
        }
        Ok(Strings {
            pool: Pool::Text {
                text: text.into_boxed_str(),
                ends,
            },
            extra: Vec::new(),
        })
    }

    #[inline]
    fn pooled_len(&self) -> usize {
        match &self.pool {
            Pool::Empty => 0,
            Pool::Text { ends, .. } => ends.len(),
            Pool::Static(pool) => pool.ends.len(),
            Pool::Paged(pool) => pool.count as usize,
        }
    }

    /// How many strings have ids.
    #[inline]
    pub fn len(&self) -> usize {
        self.pooled_len() + self.extra.len()
    }

    /// Whether none has.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The string with id `id`, if there is one.
    #[inline]
    pub fn get(&self, id: usize) -> Option<&str> {
        match &self.pool {
            Pool::Empty => self.extra.get(id).map(String::as_str),
            Pool::Text { text, ends } => match ends.get(id) {
                Some(&end) => {
                    let start = if id == 0 { 0 } else { ends[id - 1] as usize };
                    text.get(start..end as usize)
                }
                None => self.extra.get(id - ends.len()).map(String::as_str),
            },
            Pool::Static(pool) => match pool.get(id) {
                Some(s) => Some(s),
                None => self.extra.get(id - pool.ends.len()).map(String::as_str),
            },
            Pool::Paged(pool) => match pool.get(id) {
                Some(s) => Some(s),
                None => self.extra.get(id - pool.count as usize).map(String::as_str),
            },
        }
    }

    /// Whether any interned string equals `needle`, without pinning cold
    /// compressed pages in an owned paged pool.
    pub fn contains(&self, needle: &str) -> bool {
        let found = match &self.pool {
            Pool::Empty => false,
            Pool::Text { .. } | Pool::Static(_) => {
                (0..self.pooled_len()).any(|id| self.get(id) == Some(needle))
            }
            Pool::Paged(pool) => pool.contains(needle),
        };
        found || self.extra.iter().any(|s| s == needle)
    }

    /// Write the Format-7 string pool records without pinning cold pages.
    pub(crate) fn encode_into(&self, w: &mut Writer) {
        w.u32(self.len() as u32);
        match &self.pool {
            Pool::Empty => {}
            Pool::Text { text, ends } => {
                let mut start = 0usize;
                for &end in ends {
                    let end = end as usize;
                    w.string(&text[start..end]);
                    start = end;
                }
            }
            Pool::Static(pool) => w.bytes(pool.raw),
            Pool::Paged(pool) => pool.encode_into(w),
        }
        for s in &self.extra {
            w.string(s);
        }
    }

    /// Whether the decoded pool uses lazily materialized LZ4 pages.
    #[inline]
    pub(crate) fn is_paged(&self) -> bool {
        matches!(self.pool, Pool::Paged(_))
    }

    /// Reusable non-pinning reader for sequential validation passes.
    pub(crate) fn reader(&self) -> StringReader<'_> {
        StringReader::new(self)
    }

    /// Every string, by id.
    pub fn iter(&self) -> StringsIter<'_> {
        StringsIter {
            strings: self,
            front: 0,
            back: self.len(),
        }
    }

    /// Intern `s` with the next id, `len()` before the call.
    pub fn push(&mut self, s: impl Into<String>) {
        self.extra.push(s.into());
    }

    /// Intern each, with the ids from `len()` on.
    pub fn extend<I: IntoIterator<Item = String>>(&mut self, strings: I) {
        self.extra.extend(strings);
    }

    /// Replace the string with id `id`.
    pub fn set(&mut self, id: usize, s: impl Into<String>) {
        let pooled = self.pooled_len();
        if id < pooled {
            // A pooled string moves out of the pool: the ids after it stay.
            let mut all = Vec::with_capacity(self.len());
            for i in 0..pooled {
                all.push(self[i].to_owned());
            }
            all.append(&mut self.extra);
            self.pool = Pool::Empty;
            self.extra = all;
        }
        let offset = self.pooled_len();
        self.extra[id - offset] = s.into();
    }

    /// Which plan's strings these are, for a cache keyed by the plan: the
    /// address of their backing storage or offset table.
    pub fn identity(&self) -> usize {
        match &self.pool {
            Pool::Empty => self.extra.as_ptr() as usize,
            Pool::Static(pool) => pool.raw.as_ptr() as usize,
            // Even a nonempty pool may consist entirely of empty strings.
            Pool::Text { ends, .. } => ends.as_ptr() as usize,
            Pool::Paged(pool) => pool.compressed.as_ptr() as usize,
        }
    }

    /// Diagnostic counters for tests and benchmarks: `(is_paged, pages, materialized_pages, retained_bytes)`.
    #[doc(hidden)]
    pub fn storage_stats(&self) -> (bool, usize, usize, usize) {
        match &self.pool {
            Pool::Empty => (false, 0, 0, 0),
            Pool::Text { text, ends } => (false, 0, 0, text.len() + ends.capacity() * 4),
            Pool::Static(pool) => (
                false,
                0,
                0,
                pool.ends.len() * 4
                    + pool.spans.len() * core::mem::size_of::<&str>()
                    + pool.span_starts.len() * 4
                    + pool.page_spans.len() * 4,
            ),
            Pool::Paged(pool) => {
                let mut materialized = 0usize;
                let mut mat_bytes = 0usize;
                for cell in pool.decoded.iter() {
                    if let Some(s) = cell.get() {
                        materialized += 1;
                        mat_bytes += s.len();
                    }
                }
                let base = pool.ends.len() * 2
                    + pool.page_first_id.len() * 4
                    + pool.id_buckets.len() * 2
                    + pool.compressed.len()
                    + pool.comp_offsets.len() * 4
                    + pool.page_raw_len.len() * 4
                    + pool.decoded.len() * core::mem::size_of::<PageCell>();
                (true, pool.decoded.len(), materialized, base + mat_bytes)
            }
        }
    }

    /// Whether the decoded pool borrows permanent static/mapped bytes.
    #[doc(hidden)]
    pub fn is_lent(&self) -> bool {
        matches!(self.pool, Pool::Static(_))
    }
}

/// Iterator over [`Strings`] by id.
pub struct StringsIter<'a> {
    strings: &'a Strings,
    front: usize,
    back: usize,
}

impl<'a> Iterator for StringsIter<'a> {
    type Item = &'a str;

    #[inline]
    fn next(&mut self) -> Option<&'a str> {
        if self.front >= self.back {
            return None;
        }
        let id = self.front;
        self.front += 1;
        Some(&self.strings[id])
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.back - self.front;
        (len, Some(len))
    }
}

impl<'a> DoubleEndedIterator for StringsIter<'a> {
    #[inline]
    fn next_back(&mut self) -> Option<&'a str> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        Some(&self.strings[self.back])
    }
}

impl ExactSizeIterator for StringsIter<'_> {}

impl core::ops::Index<usize> for Strings {
    type Output = str;
    fn index(&self, id: usize) -> &str {
        self.get(id)
            .unwrap_or_else(|| panic!("string id {id} of {}", self.len()))
    }
}

impl<'a> IntoIterator for &'a Strings {
    type Item = &'a str;
    type IntoIter = StringsIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl core::fmt::Debug for Strings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for Strings {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        let mut a = self.reader();
        let mut b = other.reader();
        (0..self.len()).all(|id| a.get(id) == b.get(id))
    }
}

mod lz4 {
    use alloc::vec::Vec;

    const MIN_MATCH: usize = 4;
    const LAST_LITERALS: usize = 5;
    const MF_LIMIT: usize = 12;

    #[inline]
    fn read_u32(src: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([src[at], src[at + 1], src[at + 2], src[at + 3]])
    }

    #[inline]
    fn match_len(src: &[u8], a: usize, b: usize, limit: usize) -> usize {
        let mut n = MIN_MATCH;
        while b + n + 8 <= limit {
            let va = u64::from_le_bytes(src[a + n..a + n + 8].try_into().unwrap());
            let vb = u64::from_le_bytes(src[b + n..b + n + 8].try_into().unwrap());
            let diff = va ^ vb;
            if diff != 0 {
                return n + (diff.trailing_zeros() as usize >> 3);
            }
            n += 8;
        }
        while b + n < limit && src[a + n] == src[b + n] {
            n += 1;
        }
        n
    }

    #[inline]
    fn push_extra_len(out: &mut Vec<u8>, mut extra: usize) {
        while extra >= 255 {
            out.push(255);
            extra -= 255;
        }
        out.push(extra as u8);
    }

    pub(super) fn compress(src: &[u8], out: &mut Vec<u8>, table: &mut [u16; 4096]) {
        out.clear();
        if src.is_empty() {
            return;
        }
        table.fill(0);
        let mf_limit = src.len().saturating_sub(MF_LIMIT);
        let match_limit = src.len().saturating_sub(LAST_LITERALS);
        let mut anchor = 0usize;
        let mut ip = 0usize;

        while ip < mf_limit {
            let v = read_u32(src, ip);
            let h = (v.wrapping_mul(2_654_435_761) >> 20) as usize;
            let cand = table[h] as usize;
            table[h] = ip as u16;
            if cand < ip && ip - cand <= u16::MAX as usize && read_u32(src, cand) == v {
                let lit_len = ip - anchor;
                let mlen = match_len(src, cand, ip, match_limit);
                let m_extra = mlen - MIN_MATCH;
                out.push(((lit_len.min(15) << 4) | m_extra.min(15)) as u8);
                if lit_len >= 15 {
                    push_extra_len(out, lit_len - 15);
                }
                out.extend_from_slice(&src[anchor..ip]);
                out.extend_from_slice(&((ip - cand) as u16).to_le_bytes());
                if m_extra >= 15 {
                    push_extra_len(out, m_extra - 15);
                }
                ip += mlen;
                anchor = ip;
                if ip >= 2 && ip < mf_limit {
                    let prev = read_u32(src, ip - 2);
                    table[(prev.wrapping_mul(2_654_435_761) >> 20) as usize] = (ip - 2) as u16;
                }
            } else {
                ip += 1 + ((ip - anchor) >> 6);
            }
        }

        let lit_len = src.len() - anchor;
        out.push((lit_len.min(15) << 4) as u8);
        if lit_len >= 15 {
            push_extra_len(out, lit_len - 15);
        }
        out.extend_from_slice(&src[anchor..]);
    }

    pub(super) fn decompress(src: &[u8], expected_len: usize, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(expected_len);
        let mut ip = 0usize;
        while ip < src.len() {
            let token = src[ip];
            ip += 1;
            let mut lit_len = (token >> 4) as usize;
            if lit_len == 15 {
                loop {
                    let b = src[ip];
                    ip += 1;
                    lit_len += b as usize;
                    if b != 255 {
                        break;
                    }
                }
            }
            out.extend_from_slice(&src[ip..ip + lit_len]);
            ip += lit_len;
            if ip >= src.len() {
                break;
            }
            let dist = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
            ip += 2;
            let mut mlen = (token & 0x0f) as usize + MIN_MATCH;
            if (token & 0x0f) == 15 {
                loop {
                    let b = src[ip];
                    ip += 1;
                    mlen += b as usize;
                    if b != 255 {
                        break;
                    }
                }
            }
            let start = out.len() - dist;
            if dist >= mlen {
                out.extend_from_within(start..start + mlen);
            } else {
                let mut rem = mlen;
                let mut copied = dist;
                while rem > 0 {
                    let take = rem.min(copied);
                    out.extend_from_within(start..start + take);
                    rem -= take;
                    copied += take;
                }
            }
        }
        debug_assert_eq!(out.len(), expected_len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::Writer;
    use alloc::{format, string::ToString};

    fn encoded(strings: &[&str]) -> Vec<u8> {
        let mut w = Writer::default();
        w.u32(strings.len() as u32);
        for s in strings {
            w.string(s);
        }
        w.u32(7);
        w.into_vec()
    }

    #[test]
    fn decoded_strings_read_in_place_and_extend() {
        let bytes = encoded(&["", "a", "héllo", "b"]);
        let mut r = Reader::new(&bytes);
        let mut strings = Strings::decode(&mut r, &bytes, None).unwrap();
        assert_eq!(r.remaining(), 4, "the pool ends where its last string does");
        assert_eq!(strings.len(), 4);
        assert_eq!(strings.get(2), Some("héllo"));
        assert_eq!(&strings[0], "");
        assert_eq!(strings.get(4), None);
        strings.push("after");
        assert_eq!(strings.get(4), Some("after"));
        assert_eq!(
            strings.iter().collect::<Vec<_>>(),
            ["", "a", "héllo", "b", "after"]
        );
        assert_eq!(strings.iter().position(|s| s == "b"), Some(3));
        assert_eq!(
            format!("{strings:?}"),
            r#"["", "a", "héllo", "b", "after"]"#
        );
        strings.set(1, "A");
        assert_eq!(
            strings.iter().collect::<Vec<_>>(),
            ["", "A", "héllo", "b", "after"]
        );
    }

    #[test]
    fn owned_pool_keeps_only_validated_text_between_strings() {
        let words = ["", "é", "", "東京", "\0", "🦀", ""];
        let bytes = encoded(&words);
        let pool = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        assert!(pool.iter().eq(words));
        for index in 1..words.len() {
            assert_eq!(
                pool[index - 1].as_bytes().as_ptr_range().end,
                pool[index].as_ptr()
            );
        }
        assert_eq!(encoded(&pool.iter().collect::<Vec<_>>()), bytes);
    }

    #[test]
    fn a_static_plan_lends_its_bytes() {
        let words = ["", "yz", "é", "", "🦀"];
        let bytes: &'static [u8] = Box::leak(encoded(&words).into_boxed_slice());
        let mut r = Reader::new(bytes);
        let strings = Strings::decode(&mut r, bytes, Some(bytes)).unwrap();
        assert!(strings.iter().eq(words));
        let range = bytes.as_ptr_range();
        assert!(strings.iter().all(|text| range.contains(&text.as_ptr())));
    }

    #[test]
    fn large_owned_pool_defaults_flat_and_pages_when_opted_in() {
        let mut words: Vec<String> = (0..4000)
            .map(|i| format!("component/section-{}/button-label-{i}-padding-12px", i / 16))
            .collect();
        let huge = "long-text-".repeat(7000);
        words.push(huge.clone());
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let bytes = encoded(&refs);

        let default_flat = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        assert!(!default_flat.storage_stats().0);
        assert!(default_flat.iter().eq(refs.iter().copied()));

        let pool = Strings::decode_paged(&mut Reader::new(&bytes)).unwrap();
        let (is_paged, pages, mat, retained) = pool.storage_stats();
        assert!(is_paged && pages > 4 && mat == 0, "{pages} {mat}");
        let raw_text: usize = refs.iter().map(|s| s.len()).sum();
        assert!(
            retained < raw_text / 2,
            "retained={retained} raw={raw_text}"
        );

        // Non-pinning contains, reader, equality, and encode keep materialized == 0.
        assert!(pool.contains("component/section-100/button-label-1605-padding-12px"));
        assert!(!pool.contains("never-present"));
        assert_eq!(pool.reader().get(refs.len() - 1), Some(huge.as_str()));
        let mut w = Writer::default();
        pool.encode_into(&mut w);
        w.u32(7);
        assert_eq!(w.into_vec(), bytes);
        assert_eq!(pool.storage_stats().2, 0);

        // Touching one string materializes only its single page.
        assert_eq!(pool.get(5), Some(refs[5]));
        assert_eq!(pool.storage_stats().2, 1);
        assert_eq!(pool.get(refs.len() - 1), Some(huge.as_str()));
        assert_eq!(pool.storage_stats().2, 2);

        // Clone starts with zero materialized pages and distinct identity.
        let copy = pool.clone();
        assert_eq!(copy.storage_stats().2, 0);
        assert_ne!(copy.identity(), pool.identity());
        assert_eq!(copy, pool);
        assert_eq!(copy.storage_stats().2, 0);

        // Mutation materializes cleanly while preserving all ids.
        let mut edited = copy;
        edited.set(5, "edited");
        assert_eq!(edited.get(5), Some("edited"));
        assert_eq!(edited.get(refs.len() - 1), Some(huge.as_str()));
        assert!(edited.iter().skip(6).eq(refs[6..].iter().copied()));

        // Incompressible pseudo-random ASCII falls back to flat Pool::Text.
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut rand_words = Vec::with_capacity(2048);
        for _ in 0..2048 {
            let mut s = String::with_capacity(48);
            for _ in 0..48 {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                s.push((33 + ((state >> 32) % 90) as u8) as char);
            }
            rand_words.push(s);
        }
        let rand_refs: Vec<&str> = rand_words.iter().map(String::as_str).collect();
        let rand_bytes = encoded(&rand_refs);
        let flat = Strings::decode_paged(&mut Reader::new(&rand_bytes)).unwrap();
        assert!(!flat.storage_stats().0);
        assert!(flat.iter().eq(rand_refs.iter().copied()));
    }

    #[test]
    fn static_spans_handle_high_bit_lengths_empty_boundaries_and_multi_page_lookup() {
        let s128 = "a".repeat(128);
        let s200 = "é".repeat(100);
        let s256 = "b".repeat(256);
        let s384 = "c".repeat(384);
        let s9000 = "d".repeat(9000);
        let mut words: Vec<String> = vec![
            s200.clone(),
            String::new(),
            s128.clone(),
            String::new(),
            "short".into(),
            s256.clone(),
            s384.clone(),
            s9000.clone(),
            String::new(),
        ];
        for i in 0..600 {
            words.push(format!("label/section/{i}/item"));
        }
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let bytes: &'static [u8] = Box::leak(encoded(&refs).into_boxed_slice());
        let mut r = Reader::new(bytes);
        let strings = Strings::decode(&mut r, bytes, Some(bytes)).unwrap();
        assert!(strings.is_lent());
        assert_eq!(strings.len(), refs.len());
        let range = bytes.as_ptr_range();
        for (i, expected) in refs.iter().enumerate() {
            let got = strings.get(i).unwrap();
            assert_eq!(got, *expected, "mismatch at id {i}");
            assert!(range.contains(&got.as_ptr()), "id {i} not borrowed");
        }
        assert!(strings.iter().eq(refs.iter().copied()));
        assert!(strings.iter().rev().eq(refs.iter().rev().copied()));
        assert_eq!(encoded(&strings.iter().collect::<Vec<_>>()), bytes);
    }

    #[test]
    fn static_pool_reports_bad_utf8_before_later_truncation() {
        let mut w = Writer::default();
        w.u32(3);
        w.u32(2);
        w.bytes(&[0xff, 0xfe]);
        w.u32(10);
        w.bytes(b"short");
        let bytes: &'static [u8] = Box::leak(w.into_vec().into_boxed_slice());
        assert_eq!(
            Strings::decode(&mut Reader::new(bytes), bytes, Some(bytes)).err(),
            Some(PlanError::BadUtf8)
        );
    }

    #[test]
    fn even_pools_of_empty_strings_have_distinct_cache_keys() {
        let bytes = encoded(&["", ""]);
        let pool = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        let copy = pool.clone();
        assert_eq!(copy, pool);
        assert_ne!(copy.identity(), pool.identity());
    }

    #[test]
    fn bad_utf8_is_refused_at_decode() {
        let mut w = Writer::default();
        w.u32(1);
        w.u32(2);
        w.bytes(&[0xff, 0xfe]);
        let bytes = w.into_vec();
        let mut r = Reader::new(&bytes);
        assert!(matches!(
            Strings::decode(&mut r, &bytes, None),
            Err(PlanError::BadUtf8)
        ));
    }

    #[test]
    fn equal_by_content_whatever_holds_them() {
        let bytes = encoded(&["p", "q"]);
        let decoded = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        let mut built = Strings::default();
        built.extend(["p".to_string(), "q".to_string()]);
        assert_eq!(decoded, built);
        built.push("r");
        assert_ne!(decoded, built);
    }
}
