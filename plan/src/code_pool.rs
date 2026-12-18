//! Paged compressed storage for owned plan bytecode pools.
//!
//! Borrowed mappings (`PlanInput::decode_mapped`, `Plan::decode_static`) keep
//! zero-copy slices in `Plan.code`. Large owned bytecode pools decoded for
//! execution are split into fixed-size pages, compressed with a fast LZ4-style
//! block codec when that saves meaningful memory, and served through a small
//! bounded LRU hot-page cache.

use alloc::{borrow::Cow, boxed::Box, vec::Vec};
use core::{fmt, ops::Deref};

impl crate::Plan {
    /// Read the entire pool without retaining a flat copy or warming the page cache.
    /// Use [`Self::code_at`] for a single body.
    pub fn code_bytes(&self) -> Cow<'_, [u8]> {
        match &self.code_pages {
            Some(pages) => Cow::Owned(pages.to_vec()),
            None => Cow::Borrowed(&self.code),
        }
    }

    /// Detach this plan's bytecode for editing. Shared plans keep their pages.
    pub fn code_mut(&mut self) -> &mut Vec<u8> {
        if let Some(pages) = self.code_pages.take() {
            self.code = Cow::Owned(pages.to_vec());
        }
        self.code.to_mut()
    }

    /// Install a rewritten pool without first decompressing the old one.
    pub fn replace_code(&mut self, bytes: Vec<u8>) {
        self.code_pages = None;
        self.code = Cow::Owned(bytes);
    }
}

/// Minimum bytecode pool size in bytes before paged compression is attempted.
pub(crate) const PAGED_CODE_THRESHOLD: usize = 64 * 1024;

/// Log2 of the uncompressed page size (16 KiB).
pub(crate) const PAGE_SHIFT: usize = 14;

/// Uncompressed page size in bytes (16 KiB).
pub(crate) const PAGE_SIZE: usize = 1 << PAGE_SHIFT;

/// Maximum number of decompressed pages retained in the hot-page cache (256 KiB cap).
pub(crate) const CACHE_SLOTS: usize = 16;

const HASH4_BITS: u32 = 11;
const HASH4_SIZE: usize = 1 << HASH4_BITS;
const HASH8_BITS: u32 = 12;
const HASH8_SIZE: usize = 1 << HASH8_BITS;
const MIN_MATCH: usize = 4;
const LAST_LITERALS: usize = 5;
const MFLIMIT: usize = 12;

#[cfg(not(exact_core_no_std))]
type SharedPage = alloc::sync::Arc<Box<[u8]>>;
#[cfg(exact_core_no_std)]
type SharedPage = alloc::rc::Rc<Box<[u8]>>;

#[cfg(not(exact_core_no_std))]
type SharedPaged = alloc::sync::Arc<PagedInner>;
#[cfg(exact_core_no_std)]
type SharedPaged = alloc::rc::Rc<PagedInner>;

#[cfg(not(exact_core_no_std))]
type CacheLock = std::sync::Mutex<PageCache>;
#[cfg(exact_core_no_std)]
type CacheLock = core::cell::RefCell<PageCache>;

#[cfg(not(exact_core_no_std))]
type OnceBox = std::sync::OnceLock<Box<[u8]>>;
#[cfg(exact_core_no_std)]
type OnceBox = core::cell::OnceCell<Box<[u8]>>;

/// A read-only view of one bytecode body from a [`crate::Plan`].
///
/// For borrowed or small owned pools this holds a zero-cost slice reference.
/// For paged compressed pools a single-page body holds a reference-counted
/// cached page without copying, and a rare multi-page span owns its assembled
/// bytes.
#[derive(Clone)]
pub struct CodeSlice<'a> {
    inner: SliceInner<'a>,
}

#[derive(Clone)]
enum SliceInner<'a> {
    Borrowed(&'a [u8]),
    Page {
        page: SharedPage,
        start: usize,
        end: usize,
    },
    Owned(Vec<u8>),
}

impl<'a> CodeSlice<'a> {
    /// Wrap a borrowed bytecode slice.
    #[inline]
    pub fn borrowed(bytes: &'a [u8]) -> Self {
        Self {
            inner: SliceInner::Borrowed(bytes),
        }
    }

    #[inline]
    fn from_page(page: SharedPage, start: usize, end: usize) -> Self {
        Self {
            inner: SliceInner::Page { page, start, end },
        }
    }

    #[inline]
    fn owned(bytes: Vec<u8>) -> Self {
        Self {
            inner: SliceInner::Owned(bytes),
        }
    }

    /// Borrow the underlying bytecode bytes.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.inner {
            SliceInner::Borrowed(bytes) => bytes,
            SliceInner::Page { page, start, end } => &page[*start..*end],
            SliceInner::Owned(bytes) => bytes,
        }
    }

    /// Fast 64-bit word-at-a-time digest of the underlying bytecode bytes.
    #[inline]
    pub fn fnv64(&self) -> u64 {
        let bytes = self.as_slice();
        let mut h = (bytes.len() as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let word = u64::from_le_bytes(chunk.try_into().unwrap());
            h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in chunks.remainder() {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        h
    }
}

/// Deduplicates identical bytecode bodies across a [`crate::Plan`] by content
/// without holding decompressed pages pinned in memory.
pub struct CodeInterner<V> {
    buckets: alloc::collections::BTreeMap<(u64, u32), Vec<(crate::Code, V)>>,
}

impl<V> Default for CodeInterner<V> {
    fn default() -> Self {
        Self {
            buckets: alloc::collections::BTreeMap::new(),
        }
    }
}

impl<V: Clone> CodeInterner<V> {
    /// Return the value for a previously seen identical body, or compute and store one.
    pub fn get_or_try_insert<E>(
        &mut self,
        plan: &crate::Plan,
        code: crate::Code,
        build: impl FnOnce(&[u8]) -> Result<V, E>,
    ) -> Result<V, E> {
        let bytes = plan.code_at(code);
        let bucket = self.buckets.entry((bytes.fnv64(), code.len)).or_default();
        if let Some((_, value)) = bucket
            .iter()
            .find(|&&(prev, _)| prev == code || plan.code_at(prev) == bytes)
        {
            return Ok(value.clone());
        }
        let value = build(&bytes)?;
        bucket.push((code, value.clone()));
        Ok(value)
    }
}

impl Deref for CodeSlice<'_> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for CodeSlice<'_> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for CodeSlice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl PartialEq for CodeSlice<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for CodeSlice<'_> {}

impl PartialOrd for CodeSlice<'_> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CodeSlice<'_> {
    #[inline]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

impl core::hash::Hash for CodeSlice<'_> {
    #[inline]
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl PartialEq<[u8]> for CodeSlice<'_> {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[u8]> for CodeSlice<'_> {
    #[inline]
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for CodeSlice<'_> {
    #[inline]
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<Vec<u8>> for CodeSlice<'_> {
    #[inline]
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

struct PageCache {
    pages: [u32; CACHE_SLOTS],
    ticks: [u64; CACHE_SLOTS],
    slots: [Option<SharedPage>; CACHE_SLOTS],
    clock: u64,
    live_bytes: usize,
    occupied: usize,
}

impl PageCache {
    fn new() -> Self {
        Self {
            pages: [u32::MAX; CACHE_SLOTS],
            ticks: [0; CACHE_SLOTS],
            slots: core::array::from_fn(|_| None),
            clock: 0,
            live_bytes: 0,
            occupied: 0,
        }
    }

    #[inline]
    fn get(&mut self, page: u32) -> Option<SharedPage> {
        let idx = self.pages.iter().position(|&id| id == page)?;
        self.clock = self.clock.wrapping_add(1);
        self.ticks[idx] = self.clock;
        self.slots[idx].clone()
    }

    fn insert(&mut self, page: u32, bytes: SharedPage) -> SharedPage {
        if let Some(existing) = self.get(page) {
            return existing;
        }
        let slot = if let Some(empty) = self.pages.iter().position(|&id| id == u32::MAX) {
            self.occupied += 1;
            empty
        } else {
            let mut victim = 0;
            let mut oldest = self.ticks[0];
            for (i, &tick) in self.ticks.iter().enumerate().skip(1) {
                if tick < oldest {
                    oldest = tick;
                    victim = i;
                }
            }
            if let Some(prev) = self.slots[victim].take() {
                self.live_bytes -= prev.len();
            }
            victim
        };
        self.clock = self.clock.wrapping_add(1);
        self.pages[slot] = page;
        self.ticks[slot] = self.clock;
        self.live_bytes += bytes.len();
        self.slots[slot] = Some(bytes.clone());
        bytes
    }
}

struct PagedInner {
    len: usize,
    offsets: Box<[u32]>,
    payload: Box<[u8]>,
    cache: CacheLock,
    materialized: OnceBox,
}

/// Shared paged compressed bytecode storage.
#[derive(Clone)]
pub(crate) struct PagedCode {
    inner: SharedPaged,
}

impl fmt::Debug for PagedCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PagedCode")
            .field("len", &self.inner.len)
            .field("pages", &self.page_count())
            .field("compressed_bytes", &self.compressed_bytes())
            .finish()
    }
}

impl PagedCode {
    /// Compress `raw` into fixed-size pages when `raw` meets the size threshold
    /// and compresses by at least 12.5% including page-offset metadata.
    pub(crate) fn try_compress(raw: &[u8]) -> Option<Self> {
        if raw.len() < PAGED_CODE_THRESHOLD || raw.len() > u32::MAX as usize {
            return None;
        }
        let page_count = raw.len().div_ceil(PAGE_SIZE);
        let mut offsets = Vec::with_capacity(page_count + 1);
        offsets.push(0u32);
        let mut payload = Vec::with_capacity(raw.len() / 4);
        let mut table4 = [[0u16; 2]; HASH4_SIZE];
        let mut table8 = [0u16; HASH8_SIZE];
        let mut scratch = Vec::with_capacity(PAGE_SIZE);
        let limit = (raw.len() * 7) / 8;
        let meta_bytes = (page_count + 1) * core::mem::size_of::<u32>();
        if meta_bytes >= limit {
            return None;
        }
        let max_payload = limit - meta_bytes;

        for chunk in raw.chunks(PAGE_SIZE) {
            if lz4_compress_block(chunk, &mut table4, &mut table8, &mut scratch)
                && scratch.len() < chunk.len()
            {
                payload.extend_from_slice(&scratch);
            } else {
                payload.extend_from_slice(chunk);
            }
            if payload.len() > max_payload {
                return None;
            }
            offsets.push(u32::try_from(payload.len()).ok()?);
        }

        Some(Self {
            inner: SharedPaged::new(PagedInner {
                len: raw.len(),
                offsets: offsets.into_boxed_slice(),
                payload: payload.into_boxed_slice(),
                cache: new_cache_lock(),
                materialized: OnceBox::new(),
            }),
        })
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.inner.len
    }

    #[inline]
    pub(crate) fn page_count(&self) -> usize {
        self.inner.offsets.len().saturating_sub(1)
    }

    #[inline]
    pub(crate) fn compressed_bytes(&self) -> usize {
        self.inner.payload.len() + self.inner.offsets.len() * core::mem::size_of::<u32>()
    }

    /// Total heap bytes currently held by compressed pages, offset table,
    /// cached pages, and any legacy materialized buffer.
    pub(crate) fn owned_bytes(&self) -> usize {
        let cached = self.with_cache(|c| c.live_bytes);
        let flat = self.inner.materialized.get().map_or(0, |b| b.len());
        self.compressed_bytes() + cached + flat
    }

    /// Number of decompressed pages currently resident in the bounded hot-page cache.
    pub(crate) fn cached_pages(&self) -> usize {
        self.with_cache(|c| c.occupied)
    }

    /// Whether the legacy contiguous buffer was ever materialized.
    pub(crate) fn is_materialized(&self) -> bool {
        self.inner.materialized.get().is_some()
    }

    /// Borrow or reconstruct `offset..offset + len` without materializing the pool.
    pub(crate) fn get(&self, offset: usize, len: usize) -> Option<CodeSlice<'_>> {
        let end = offset.checked_add(len)?;
        if end > self.inner.len {
            return None;
        }
        if len == 0 {
            return Some(CodeSlice::borrowed(&[]));
        }
        let first_page = offset >> PAGE_SHIFT;
        let last_page = (end - 1) >> PAGE_SHIFT;
        if first_page == last_page {
            let page_off = offset & (PAGE_SIZE - 1);
            let stored = self.stored_page(first_page);
            if stored.len() == self.raw_page_len(first_page) {
                return Some(CodeSlice::borrowed(&stored[page_off..page_off + len]));
            }
            let page = self.load_page(first_page);
            return Some(CodeSlice::from_page(page, page_off, page_off + len));
        }
        let mut out = Vec::with_capacity(len);
        let mut pos = offset;
        for page_idx in first_page..=last_page {
            let page_start = page_idx << PAGE_SHIFT;
            let local_start = pos - page_start;
            let take = (end - pos).min(self.raw_page_len(page_idx) - local_start);
            let stored = self.stored_page(page_idx);
            if stored.len() == self.raw_page_len(page_idx) {
                out.extend_from_slice(&stored[local_start..local_start + take]);
            } else {
                let page = self.load_page(page_idx);
                out.extend_from_slice(&page[local_start..local_start + take]);
            }
            pos += take;
        }
        Some(CodeSlice::owned(out))
    }

    /// Stream every uncompressed byte into `out` without polluting the hot-page cache.
    pub(crate) fn write_all(&self, out: &mut Vec<u8>) {
        out.reserve(self.inner.len);
        let mut scratch = Vec::with_capacity(PAGE_SIZE);
        for page_idx in 0..self.page_count() {
            let slice = self.read_page_uncached(page_idx, &mut scratch);
            out.extend_from_slice(slice);
        }
    }

    /// Reconstruct a fresh uncompressed copy without populating the legacy cache.
    pub(crate) fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.inner.len);
        self.write_all(&mut out);
        out
    }

    /// Compare uncompressed bytes against a flat slice without allocating or caching.
    pub(crate) fn eq_slice(&self, other: &[u8]) -> bool {
        if self.inner.len != other.len() {
            return false;
        }
        let mut scratch = Vec::with_capacity(PAGE_SIZE);
        let mut pos = 0;
        for page_idx in 0..self.page_count() {
            let slice = self.read_page_uncached(page_idx, &mut scratch);
            if &other[pos..pos + slice.len()] != slice {
                return false;
            }
            pos += slice.len();
        }
        true
    }

    /// Compare two paged pools byte-for-byte without allocating or caching.
    pub(crate) fn eq_paged(&self, other: &Self) -> bool {
        if SharedPaged::ptr_eq(&self.inner, &other.inner) {
            return true;
        }
        if self.inner.len != other.inner.len {
            return false;
        }
        if self.inner.offsets == other.inner.offsets && self.inner.payload == other.inner.payload {
            return true;
        }
        let mut a = Vec::with_capacity(PAGE_SIZE);
        let mut b = Vec::with_capacity(PAGE_SIZE);
        for page_idx in 0..self.page_count() {
            if self.read_page_uncached(page_idx, &mut a)
                != other.read_page_uncached(page_idx, &mut b)
            {
                return false;
            }
        }
        true
    }

    /// Legacy fallback for callers using `Plan::code(&self, c) -> &[u8]`.
    pub(crate) fn materialize(&self) -> &[u8] {
        self.inner
            .materialized
            .get_or_init(|| self.to_vec().into_boxed_slice())
    }

    #[inline]
    fn raw_page_len(&self, page_idx: usize) -> usize {
        let start = page_idx << PAGE_SHIFT;
        (self.inner.len - start).min(PAGE_SIZE)
    }

    #[inline]
    fn stored_page(&self, page_idx: usize) -> &[u8] {
        let start = self.inner.offsets[page_idx] as usize;
        let end = self.inner.offsets[page_idx + 1] as usize;
        &self.inner.payload[start..end]
    }

    fn read_page_uncached<'a>(&'a self, page_idx: usize, scratch: &'a mut Vec<u8>) -> &'a [u8] {
        let raw_len = self.raw_page_len(page_idx);
        let stored = self.stored_page(page_idx);
        if stored.len() == raw_len {
            return stored;
        }
        scratch.clear();
        let ok = lz4_decompress_block(stored, raw_len, scratch);
        assert!(ok, "internally compressed bytecode page must decode");
        scratch.as_slice()
    }

    fn load_page(&self, page_idx: usize) -> SharedPage {
        let key = page_idx as u32;
        if let Some(hit) = self.with_cache(|c| c.get(key)) {
            return hit;
        }
        let raw_len = self.raw_page_len(page_idx);
        let stored = self.stored_page(page_idx);
        let mut buf = Vec::with_capacity(raw_len);
        let ok = lz4_decompress_block(stored, raw_len, &mut buf);
        assert!(ok, "internally compressed bytecode page must decode");
        let page = SharedPage::new(buf.into_boxed_slice());
        self.with_cache(|c| c.insert(key, page))
    }

    #[cfg(not(exact_core_no_std))]
    #[inline]
    fn with_cache<R>(&self, f: impl FnOnce(&mut PageCache) -> R) -> R {
        let mut guard = self
            .inner
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    #[cfg(exact_core_no_std)]
    #[inline]
    fn with_cache<R>(&self, f: impl FnOnce(&mut PageCache) -> R) -> R {
        f(&mut self.inner.cache.borrow_mut())
    }
}

#[cfg(not(exact_core_no_std))]
fn new_cache_lock() -> CacheLock {
    std::sync::Mutex::new(PageCache::new())
}

#[cfg(exact_core_no_std)]
fn new_cache_lock() -> CacheLock {
    core::cell::RefCell::new(PageCache::new())
}

#[inline]
fn write_len_ext(out: &mut Vec<u8>, mut extra: usize) {
    while extra >= 255 {
        out.push(255);
        extra -= 255;
    }
    out.push(extra as u8);
}

#[inline]
fn hash4(src: &[u8], at: usize) -> usize {
    let v = u32::from_le_bytes(src[at..at + 4].try_into().unwrap());
    (v.wrapping_mul(2_654_435_761) >> (32 - HASH4_BITS)) as usize
}

#[inline]
fn hash8(src: &[u8], at: usize) -> usize {
    let v = u64::from_le_bytes(src[at..at + 8].try_into().unwrap());
    (v.wrapping_mul(11_400_714_819_323_198_485) >> (64 - HASH8_BITS)) as usize
}

#[inline]
fn match_len_at(src: &[u8], cand: usize, ip: usize, match_limit: usize) -> usize {
    if cand >= ip || src[cand..cand + 4] != src[ip..ip + 4] {
        return 0;
    }
    let mut m_src = cand + MIN_MATCH;
    let mut m_ip = ip + MIN_MATCH;
    while m_ip + 8 <= match_limit {
        let a = u64::from_le_bytes(src[m_src..m_src + 8].try_into().unwrap());
        let b = u64::from_le_bytes(src[m_ip..m_ip + 8].try_into().unwrap());
        let diff = a ^ b;
        if diff != 0 {
            return (m_ip - ip) + (diff.trailing_zeros() >> 3) as usize;
        }
        m_src += 8;
        m_ip += 8;
    }
    while m_ip < match_limit && src[m_src] == src[m_ip] {
        m_src += 1;
        m_ip += 1;
    }
    m_ip - ip
}

#[inline]
fn best_match(
    src: &[u8],
    ip: usize,
    match_limit: usize,
    table4: &mut [[u16; 2]; HASH4_SIZE],
    table8: &mut [u16; HASH8_SIZE],
) -> (usize, usize) {
    let h8 = hash8(src, ip);
    let c8 = table8[h8] as usize;
    table8[h8] = ip as u16;
    let mut best_cand = c8;
    let mut best_len = match_len_at(src, c8, ip, match_limit);

    let h4 = hash4(src, ip);
    let [c4a, c4b] = table4[h4];
    table4[h4] = [ip as u16, c4a];

    if best_len < 32 {
        for cand in [c4a as usize, c4b as usize] {
            if cand != best_cand {
                let len = match_len_at(src, cand, ip, match_limit);
                if len > best_len {
                    best_len = len;
                    best_cand = cand;
                }
            }
        }
    }
    (best_cand, best_len)
}

/// Compress one `<= PAGE_SIZE` block in LZ4 block framing using a dual 8-byte + 2-way 4-byte
/// hash with 1-step lazy evaluation. Returns `false` if output would not shrink below `src.len()`.
pub(crate) fn lz4_compress_block(
    src: &[u8],
    table4: &mut [[u16; 2]; HASH4_SIZE],
    table8: &mut [u16; HASH8_SIZE],
    out: &mut Vec<u8>,
) -> bool {
    out.clear();
    if src.len() < MFLIMIT {
        return false;
    }
    debug_assert!(src.len() <= PAGE_SIZE);
    table4.fill([0, 0]);
    table8.fill(0);
    let match_limit = src.len() - LAST_LITERALS;
    let hash_limit = src.len() - MFLIMIT;
    let mut ip = 0usize;
    let mut anchor = 0usize;
    let mut step_acc = 1usize << 7;

    while ip <= hash_limit {
        let (mut cand, mut mlen) = best_match(src, ip, match_limit, table4, table8);
        if mlen >= MIN_MATCH {
            // One-step lazy check: if `ip + 1` yields a strictly longer match, emit 1 literal
            // and take the longer match (avoids locking onto zero-padded operand prefixes).
            if mlen < 24 && ip + 1 <= hash_limit {
                let (next_cand, next_len) = best_match(src, ip + 1, match_limit, table4, table8);
                if next_len > mlen + 1 {
                    ip += 1;
                    cand = next_cand;
                    mlen = next_len;
                }
            }
            let lit_len = ip - anchor;
            let match_extra = mlen - MIN_MATCH;
            out.push(((lit_len.min(15) as u8) << 4) | (match_extra.min(15) as u8));
            if lit_len >= 15 {
                write_len_ext(out, lit_len - 15);
            }
            out.extend_from_slice(&src[anchor..ip]);
            let dist = (ip - cand) as u16;
            out.extend_from_slice(&dist.to_le_bytes());
            if match_extra >= 15 {
                write_len_ext(out, match_extra - 15);
            }
            if out.len() >= src.len() {
                return false;
            }
            let next_ip = ip + mlen;
            // Index a few interior points so long matches stay discoverable for later instructions.
            let mut idx = ip + 2;
            let end_idx = next_ip.min(hash_limit + 1);
            while idx < end_idx {
                let h8 = hash8(src, idx);
                table8[h8] = idx as u16;
                idx += 4;
            }
            ip = next_ip;
            anchor = ip;
            step_acc = 1 << 7;
        } else {
            ip += step_acc >> 7;
            step_acc += 1;
        }
    }

    let lit_len = src.len() - anchor;
    out.push((lit_len.min(15) as u8) << 4);
    if lit_len >= 15 {
        write_len_ext(out, lit_len - 15);
    }
    out.extend_from_slice(&src[anchor..]);
    out.len() < src.len()
}

/// Decompress one LZ4-framed block into `dst`, checking exact output length `expected_len`.
pub(crate) fn lz4_decompress_block(src: &[u8], expected_len: usize, dst: &mut Vec<u8>) -> bool {
    dst.clear();
    let mut ip = 0usize;
    while ip < src.len() {
        let token = src[ip];
        ip += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if ip >= src.len() {
                    return false;
                }
                let extra = src[ip] as usize;
                ip += 1;
                let Some(next) = lit_len.checked_add(extra) else {
                    return false;
                };
                lit_len = next;
                if extra != 255 {
                    break;
                }
            }
        }
        let Some(src_end) = ip.checked_add(lit_len) else {
            return false;
        };
        if src_end > src.len() || dst.len().saturating_add(lit_len) > expected_len {
            return false;
        }
        dst.extend_from_slice(&src[ip..src_end]);
        ip = src_end;
        if ip == src.len() {
            break;
        }
        if ip + 2 > src.len() {
            return false;
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > dst.len() {
            return false;
        }
        let mut match_len = ((token & 0x0f) as usize) + MIN_MATCH;
        if (token & 0x0f) == 15 {
            loop {
                if ip >= src.len() {
                    return false;
                }
                let extra = src[ip] as usize;
                ip += 1;
                let Some(next) = match_len.checked_add(extra) else {
                    return false;
                };
                match_len = next;
                if extra != 255 {
                    break;
                }
            }
        }
        if dst.len().saturating_add(match_len) > expected_len {
            return false;
        }
        let start = dst.len() - offset;
        if offset >= match_len {
            dst.extend_from_within(start..start + match_len);
        } else if offset == 1 {
            let fill = dst[start];
            dst.resize(dst.len() + match_len, fill);
        } else {
            let mut rem = match_len;
            while rem > 0 {
                let chunk = rem.min(dst.len() - start);
                dst.extend_from_within(start..start + chunk);
                rem -= chunk;
            }
        }
    }
    dst.len() == expected_len && ip == src.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{sync::Arc, vec};

    fn prng(seed: u64, len: usize) -> Vec<u8> {
        let mut s = seed;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            out.push((s >> 24) as u8);
        }
        out
    }

    fn synthetic_bytecode(len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut id = 0u32;
        while out.len() + 32 <= len {
            out.push(0x01);
            out.extend_from_slice(&(id & 0x07).to_le_bytes());
            out.extend_from_slice(&[
                0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x03, 0x00, 0x00, 0x00,
                0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x04,
            ]);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&[0x15, 0x00]);
            id = id.wrapping_add(1);
        }
        while out.len() < len {
            out.push(0x00);
        }
        out
    }

    #[test]
    fn lz4_block_round_trips_edge_patterns_and_rejects_corruption() {
        let mut table4 = [[0u16; 2]; HASH4_SIZE];
        let mut table8 = [0u16; HASH8_SIZE];
        let mut comp = Vec::new();
        let cases: Vec<Vec<u8>> = vec![
            vec![0u8; 16],
            vec![0u8; PAGE_SIZE],
            vec![0x5a; PAGE_SIZE - 1],
            (0..PAGE_SIZE).map(|i| (i % 2) as u8).collect(),
            (0..PAGE_SIZE).map(|i| (i % 3) as u8).collect(),
            (0..PAGE_SIZE).map(|i| (i % 5) as u8).collect(),
            synthetic_bytecode(270),
            synthetic_bytecode(1024),
            synthetic_bytecode(PAGE_SIZE),
            {
                let mut v = prng(1, 1200);
                v.extend_from_slice(&vec![0xaa; 4000]);
                v.extend_from_slice(&prng(2, 1200));
                v
            },
        ];
        for raw in cases {
            assert!(
                lz4_compress_block(&raw, &mut table4, &mut table8, &mut comp),
                "len {} should compress",
                raw.len()
            );
            assert!(comp.len() < raw.len());
            let mut decoded = Vec::with_capacity(raw.len());
            assert!(lz4_decompress_block(&comp, raw.len(), &mut decoded));
            assert_eq!(decoded, raw);
            // Truncation and wrong expected length must fail cleanly.
            assert!(!lz4_decompress_block(
                &comp[..comp.len() - 1],
                raw.len(),
                &mut decoded
            ));
            assert!(!lz4_decompress_block(&comp, raw.len() - 1, &mut decoded));
        }
        // Zero offset and trailing garbage fail cleanly without panicking.
        let mut dst = Vec::new();
        assert!(!lz4_decompress_block(&[0x00, 0x00, 0x00], 16, &mut dst));
        assert!(!lz4_decompress_block(&[0xf0, 0xff], 16, &mut dst));
    }

    #[test]
    fn paged_code_threshold_incompressible_fallback_and_mixed_pages() {
        assert!(PagedCode::try_compress(&synthetic_bytecode(PAGED_CODE_THRESHOLD - 1)).is_none());
        assert!(PagedCode::try_compress(&prng(0xdead_beef, PAGED_CODE_THRESHOLD * 2)).is_none());

        // Mix compressible pages with one incompressible random page in the middle.
        let mut mixed = synthetic_bytecode(PAGE_SIZE * 4);
        mixed.extend_from_slice(&prng(0xc0ff_ee, PAGE_SIZE));
        mixed.extend_from_slice(&synthetic_bytecode(PAGE_SIZE * 4 + 37));
        let paged = PagedCode::try_compress(&mixed).expect("mixed pool compresses");
        assert_eq!(paged.len(), mixed.len());
        assert_eq!(paged.cached_pages(), 0);
        assert!(!paged.is_materialized());
        assert!(paged.eq_slice(&mixed));
        assert_eq!(paged.to_vec(), mixed);
        assert_eq!(paged.cached_pages(), 0);

        // Slice directly from the incompressible raw-stored page without touching the cache.
        let raw_slice = paged.get(PAGE_SIZE * 4 + 11, 200).unwrap();
        assert_eq!(&*raw_slice, &mixed[PAGE_SIZE * 4 + 11..PAGE_SIZE * 4 + 211]);
        assert_eq!(paged.cached_pages(), 0);

        // Cross boundaries into and out of the raw-stored page.
        for &(off, len) in &[
            (0, 0),
            (0, 1),
            (PAGE_SIZE - 7, 15),
            (PAGE_SIZE * 4 - 19, 40),
            (PAGE_SIZE * 5 - 19, 40),
            (PAGE_SIZE * 3 + 100, PAGE_SIZE * 3 + 25),
            (mixed.len() - 37, 37),
            (mixed.len(), 0),
        ] {
            let got = paged.get(off, len).unwrap();
            assert_eq!(&*got, &mixed[off..off + len], "range {off}..+{len}");
        }
        assert!(paged.get(mixed.len(), 1).is_none());
        assert!(paged.get(usize::MAX, 1).is_none());
    }

    #[test]
    fn bounded_lru_cache_eviction_and_concurrent_reads() {
        let raw = synthetic_bytecode(PAGE_SIZE * 64 + 123);
        let paged = Arc::new(PagedCode::try_compress(&raw).expect("64+ pages compress"));
        assert!(paged.compressed_bytes() * 3 < raw.len());

        // Touch all 65 pages sequentially: cache stays strictly bounded at CACHE_SLOTS.
        for page in 0..=64 {
            let off = page * PAGE_SIZE;
            let len = (raw.len() - off).min(64);
            let slice = paged.get(off, len).unwrap();
            assert_eq!(&*slice, &raw[off..off + len]);
            assert!(paged.cached_pages() <= CACHE_SLOTS);
        }
        assert_eq!(paged.cached_pages(), CACHE_SLOTS);
        assert!(!paged.is_materialized());

        // Hold a slice across eviction of its page: Arc<[u8]> keeps it valid and exact.
        let held = paged.get(0, 128).unwrap();
        for page in 1..=CACHE_SLOTS + 4 {
            let _ = paged.get(page * PAGE_SIZE, 32).unwrap();
        }
        assert_eq!(&*held, &raw[0..128]);
        assert_eq!(paged.cached_pages(), CACHE_SLOTS);

        // Concurrent readers across 8 threads exercise cache hits, misses, eviction, and spans.
        std::thread::scope(|scope| {
            for tid in 0..8usize {
                let paged = Arc::clone(&paged);
                let raw = &raw;
                scope.spawn(move || {
                    for step in 0..128usize {
                        let page = (tid * 13 + step * 7) % 64;
                        let off = page * PAGE_SIZE + (step * 31) % (PAGE_SIZE - 16);
                        let len = if step % 9 == 0 {
                            (raw.len() - off).min(PAGE_SIZE + 97)
                        } else {
                            (raw.len() - off).min(97)
                        };
                        let got = paged.get(off, len).unwrap();
                        assert_eq!(&*got, &raw[off..off + len]);
                    }
                });
            }
        });
        assert!(paged.cached_pages() <= CACHE_SLOTS);
        assert!(!paged.is_materialized());
    }
}
