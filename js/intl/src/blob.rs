//! Compact deduplicated `.postcard` `BufferProvider` for `exact-js-intl-catalogue`
//! and `exact-js-intl-collator` (LLP 1198 D4).
//!
//! Runtime code links ZERO `icu_*_data` crates; every formatter loads from one
//! immutable `.postcard` asset (`icu.postcard`, or `icu-collator.postcard` for
//! opt-in collation) through `icu_provider::BufferProvider` + `BufferFormat::Postcard1`.

use icu_locale_fallback::LocaleFallbacker;
use icu_provider::buf::{BufferFormat, BufferMarker};
use icu_provider::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAGIC: &[u8; 8] = b"EXICU02\0";

#[derive(Serialize)]
struct BlobWire {
    payloads: Vec<Vec<u8>>,
    markers: Vec<MarkerWire>,
}

#[derive(Serialize)]
struct MarkerWire {
    hash: [u8; 4],
    checksum: Option<u64>,
    is_singleton: bool,
    /// Sorted by `(locale, attributes)` for deterministic output.
    entries: Vec<(String, String, u32)>,
}

#[derive(Deserialize)]
struct BlobWireRef<'a> {
    #[serde(borrow)]
    payloads: Vec<&'a [u8]>,
    #[serde(borrow)]
    markers: Vec<MarkerWireRef<'a>>,
}

#[derive(Deserialize)]
struct MarkerWireRef<'a> {
    hash: [u8; 4],
    checksum: Option<u64>,
    is_singleton: bool,
    #[serde(borrow)]
    entries: Vec<(&'a str, &'a str, u32)>,
}

/// Deterministic builder for `icu.postcard` and `icu-collator.postcard` assets.
#[derive(Default)]
pub struct BlobBuilder {
    payloads: Vec<Vec<u8>>,
    payload_index: HashMap<Vec<u8>, u32>,
    markers: BTreeMap<[u8; 4], MarkerAccum>,
}

struct MarkerAccum {
    checksum: Option<u64>,
    is_singleton: bool,
    entries: BTreeMap<(String, String), u32>,
}

impl BlobBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_marker(&mut self, marker: DataMarkerInfo) {
        let hash = marker.id.hashed().to_bytes();
        self.markers.entry(hash).or_insert_with(|| MarkerAccum {
            checksum: None,
            is_singleton: marker.is_singleton,
            entries: BTreeMap::new(),
        });
    }

    pub fn insert_entry(
        &mut self,
        marker: DataMarkerInfo,
        checksum: Option<u64>,
        locale: &str,
        attributes: &str,
        postcard_bytes: Vec<u8>,
    ) {
        let idx = if let Some(&existing) = self.payload_index.get(&postcard_bytes) {
            existing
        } else {
            let next = self.payloads.len() as u32;
            self.payload_index.insert(postcard_bytes.clone(), next);
            self.payloads.push(postcard_bytes);
            next
        };
        let hash = marker.id.hashed().to_bytes();
        let accum = self.markers.entry(hash).or_insert_with(|| MarkerAccum {
            checksum,
            is_singleton: marker.is_singleton,
            entries: BTreeMap::new(),
        });
        if accum.checksum.is_none() {
            accum.checksum = checksum;
        }
        accum
            .entries
            .insert((locale.to_string(), attributes.to_string()), idx);
    }

    pub fn finish(self) -> Result<Vec<u8>, String> {
        let markers = self
            .markers
            .into_iter()
            .map(|(hash, accum)| MarkerWire {
                hash,
                checksum: accum.checksum,
                is_singleton: accum.is_singleton,
                entries: accum
                    .entries
                    .into_iter()
                    .map(|((loc, attr), idx)| (loc, attr, idx))
                    .collect(),
            })
            .collect();
        let wire = BlobWire {
            payloads: self.payloads,
            markers,
        };
        let body = postcard::to_allocvec(&wire).map_err(|e| format!("encode icu blob: {e}"))?;
        let mut out = Vec::with_capacity(MAGIC.len() + body.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&body);
        Ok(out)
    }
}

#[derive(Clone, Copy)]
struct EntrySpan {
    loc_off: u32,
    loc_len: u16,
    attr_off: u32,
    attr_len: u16,
    payload_idx: u32,
}

struct MarkerIndex {
    checksum: Option<u64>,
    is_singleton: bool,
    /// Sorted by `(locale, attributes)` for zero-alloc binary search and prefix lookup.
    entries: Box<[EntrySpan]>,
}

struct RawBlobProvider {
    payload_arena: DataPayload<BufferMarker>,
    payload_spans: Box<[(u32, u32)]>,
    strings: Box<str>,
    markers: HashMap<[u8; 4], MarkerIndex>,
}

struct StackLocale {
    buf: [u8; 64],
    len: usize,
    overflow: Option<String>,
}

impl StackLocale {
    #[inline]
    fn from_writeable(value: &impl writeable::Writeable) -> Self {
        let mut out = Self {
            buf: [0; 64],
            len: 0,
            overflow: None,
        };
        let _ = value.write_to(&mut out);
        out
    }

    #[inline]
    fn as_str(&self) -> &str {
        if let Some(ref owned) = self.overflow {
            owned.as_str()
        } else {
            std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
        }
    }
}

impl std::fmt::Write for StackLocale {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        if let Some(ref mut owned) = self.overflow {
            owned.push_str(s);
            return Ok(());
        }
        let bytes = s.as_bytes();
        let next = self.len + bytes.len();
        if next <= self.buf.len() {
            self.buf[self.len..next].copy_from_slice(bytes);
            self.len = next;
        } else {
            let mut owned = String::with_capacity(next);
            owned.push_str(std::str::from_utf8(&self.buf[..self.len]).unwrap_or(""));
            owned.push_str(s);
            self.overflow = Some(owned);
        }
        Ok(())
    }
}

fn intern_arena<'a>(
    strings: &mut String,
    intern: &mut HashMap<&'a str, (u32, u16)>,
    s: &'a str,
) -> Result<(u32, u16), String> {
    if let Some(&span) = intern.get(s) {
        return Ok(span);
    }
    let off = u32::try_from(strings.len())
        .map_err(|_| "icu.postcard string arena exceeds u32 offset".to_string())?;
    let len = u16::try_from(s.len())
        .map_err(|_| "icu.postcard string entry exceeds u16 length".to_string())?;
    strings.push_str(s);
    let span = (off, len);
    intern.insert(s, span);
    Ok(span)
}

impl RawBlobProvider {
    #[inline]
    fn text(&self, off: u32, len: u16) -> &str {
        let start = off as usize;
        &self.strings[start..start + len as usize]
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < MAGIC.len() || &bytes[..MAGIC.len()] != MAGIC {
            return Err("invalid icu.postcard magic header".into());
        }
        let wire: BlobWireRef<'_> = postcard::from_bytes(&bytes[MAGIC.len()..])
            .map_err(|e| format!("decode icu.postcard: {e}"))?;
        let mut strings = String::with_capacity(256);
        let mut intern: HashMap<&str, (u32, u16)> = HashMap::with_capacity(64);
        let mut markers = HashMap::with_capacity(wire.markers.len());
        for m in wire.markers {
            let mut entries = Vec::with_capacity(m.entries.len());
            let mut sorted = true;
            let mut prev: Option<(&str, &str)> = None;
            for (loc, attr, idx) in m.entries {
                if let Some(p) = prev {
                    if (loc, attr) < p {
                        sorted = false;
                    }
                }
                prev = Some((loc, attr));
                let (loc_off, loc_len) = intern_arena(&mut strings, &mut intern, loc)?;
                let (attr_off, attr_len) = intern_arena(&mut strings, &mut intern, attr)?;
                entries.push(EntrySpan {
                    loc_off,
                    loc_len,
                    attr_off,
                    attr_len,
                    payload_idx: idx,
                });
            }
            if !sorted {
                entries.sort_unstable_by(|a, b| {
                    let al = &strings[a.loc_off as usize..a.loc_off as usize + a.loc_len as usize];
                    let aa =
                        &strings[a.attr_off as usize..a.attr_off as usize + a.attr_len as usize];
                    let bl = &strings[b.loc_off as usize..b.loc_off as usize + b.loc_len as usize];
                    let ba =
                        &strings[b.attr_off as usize..b.attr_off as usize + b.attr_len as usize];
                    (al, aa).cmp(&(bl, ba))
                });
            }
            markers.insert(
                m.hash,
                MarkerIndex {
                    checksum: m.checksum,
                    is_singleton: m.is_singleton,
                    entries: entries.into_boxed_slice(),
                },
            );
        }
        let total_payload_bytes: usize = wire.payloads.iter().map(|s| s.len()).sum();
        let mut arena_bytes = Vec::with_capacity(total_payload_bytes);
        let mut payload_spans = Vec::with_capacity(wire.payloads.len());
        for slice in wire.payloads {
            let start = u32::try_from(arena_bytes.len())
                .map_err(|_| "icu.postcard payload arena exceeds u32 offset".to_string())?;
            let len = u32::try_from(slice.len())
                .map_err(|_| "icu.postcard payload exceeds u32 length".to_string())?;
            arena_bytes.extend_from_slice(slice);
            payload_spans.push((start, len));
        }
        let payload_arena = DataPayload::from_owned_buffer(arena_bytes.into_boxed_slice());
        Ok(Self {
            payload_arena,
            payload_spans: payload_spans.into_boxed_slice(),
            strings: strings.into_boxed_str(),
            markers,
        })
    }

    #[inline]
    fn slice_payload(&self, idx: u32) -> Option<DataPayload<BufferMarker>> {
        let &(start, len) = self.payload_spans.get(idx as usize)?;
        let end = start as usize + len as usize;
        Some(
            self.payload_arena
                .map_project_cloned(|bytes, _| &bytes[start as usize..end]),
        )
    }

    fn lookup(
        &self,
        m: &MarkerIndex,
        loc: &str,
        attr: &str,
        prefix_match: bool,
    ) -> Option<DataPayload<BufferMarker>> {
        if let Ok(pos) = m.entries.binary_search_by(|e| {
            (
                self.text(e.loc_off, e.loc_len),
                self.text(e.attr_off, e.attr_len),
            )
                .cmp(&(loc, attr))
        }) {
            return self.slice_payload(m.entries[pos].payload_idx);
        }
        if prefix_match {
            let pos = m.entries.partition_point(|e| {
                (
                    self.text(e.loc_off, e.loc_len),
                    self.text(e.attr_off, e.attr_len),
                ) < (loc, attr)
            });
            if let Some(e) = m.entries.get(pos) {
                if self.text(e.loc_off, e.loc_len) == loc
                    && self.text(e.attr_off, e.attr_len).starts_with(attr)
                {
                    return self.slice_payload(e.payload_idx);
                }
            }
        }
        None
    }

    #[inline]
    fn response(
        payload: DataPayload<BufferMarker>,
        checksum: Option<u64>,
        locale: Option<DataLocale>,
    ) -> DataResponse<BufferMarker> {
        let mut metadata = DataResponseMetadata::default();
        metadata.buffer_format = Some(BufferFormat::Postcard1);
        metadata.checksum = checksum;
        metadata.locale = locale;
        DataResponse { payload, metadata }
    }
}

impl DynamicDataProvider<BufferMarker> for RawBlobProvider {
    fn load_data(
        &self,
        marker: DataMarkerInfo,
        req: DataRequest,
    ) -> Result<DataResponse<BufferMarker>, DataError> {
        let Some(m) = self.markers.get(&marker.id.hashed().to_bytes()) else {
            return Err(DataErrorKind::MarkerNotFound.with_req(marker, req));
        };
        let payload = if m.is_singleton {
            m.entries
                .first()
                .and_then(|e| self.slice_payload(e.payload_idx))
        } else {
            let loc = StackLocale::from_writeable(req.id.locale);
            let attr = req.id.marker_attributes.as_str();
            self.lookup(m, loc.as_str(), attr, req.metadata.attributes_prefix_match)
        };
        let Some(payload) = payload else {
            return Err(DataErrorKind::IdentifierNotFound.with_req(marker, req));
        };
        Ok(Self::response(payload, m.checksum, None))
    }
}

/// `icu4x` `BufferProvider` backed by a `.postcard` blob with CLDR locale fallback.
pub struct PostcardBlobProvider {
    raw: RawBlobProvider,
    fallbacker: Option<LocaleFallbacker>,
}

impl PostcardBlobProvider {
    /// Load a `.postcard` blob and initialize its embedded `LocaleFallbacker` if present.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let raw = RawBlobProvider::from_bytes(bytes)?;
        let fallbacker = LocaleFallbacker::try_new_with_buffer_provider(&raw).ok();
        Ok(Self { raw, fallbacker })
    }

    /// Number of markers indexed in this blob.
    pub fn marker_count(&self) -> usize {
        self.raw.markers.len()
    }

    /// Number of unique deduplicated postcard payloads in this blob.
    pub fn unique_payload_count(&self) -> usize {
        self.raw.payload_spans.len()
    }

    /// Return `(marker_hash_hex, entry_count, unique_payload_bytes)` sorted descending by bytes.
    pub fn marker_byte_breakdown(&self) -> Vec<(String, usize, usize)> {
        let mut out = Vec::with_capacity(self.raw.markers.len());
        for (hash, m) in &self.raw.markers {
            let mut seen = HashSet::new();
            let mut bytes = 0usize;
            for e in &m.entries {
                if seen.insert(e.payload_idx) {
                    if let Some(&(_, len)) = self.raw.payload_spans.get(e.payload_idx as usize) {
                        bytes += len as usize;
                    }
                }
            }
            out.push((
                format!(
                    "{:02x}{:02x}{:02x}{:02x}",
                    hash[0], hash[1], hash[2], hash[3]
                ),
                m.entries.len(),
                bytes,
            ));
        }
        out.sort_by(|a, b| b.2.cmp(&a.2));
        out
    }
}

impl DynamicDataProvider<BufferMarker> for PostcardBlobProvider {
    fn load_data(
        &self,
        marker: DataMarkerInfo,
        req: DataRequest,
    ) -> Result<DataResponse<BufferMarker>, DataError> {
        let Some(m) = self.raw.markers.get(&marker.id.hashed().to_bytes()) else {
            return Err(DataErrorKind::MarkerNotFound.with_req(marker, req));
        };
        if m.is_singleton {
            let Some(payload) = m
                .entries
                .first()
                .and_then(|e| self.raw.slice_payload(e.payload_idx))
            else {
                return Err(DataErrorKind::IdentifierNotFound.with_req(marker, req));
            };
            return Ok(RawBlobProvider::response(payload, m.checksum, None));
        }

        let attr = req.id.marker_attributes.as_str();
        let prefix = req.metadata.attributes_prefix_match;
        let loc_buf = StackLocale::from_writeable(req.id.locale);
        if let Some(payload) = self.raw.lookup(m, loc_buf.as_str(), attr, prefix) {
            return Ok(RawBlobProvider::response(payload, m.checksum, None));
        }

        if let Some(fb) = &self.fallbacker {
            let cfg_fb = fb.for_config(marker.fallback_config);
            let mut iter = cfg_fb.fallback_for(req.id.locale.clone());
            loop {
                let candidate = StackLocale::from_writeable(iter.get());
                if let Some(payload) = self.raw.lookup(m, candidate.as_str(), attr, prefix) {
                    return Ok(RawBlobProvider::response(
                        payload,
                        m.checksum,
                        Some(iter.take()),
                    ));
                }
                if iter.get().is_unknown() {
                    break;
                }
                iter.step();
            }
        }

        // Last resort: check `"und"` root entry directly when fallbacker is absent.
        if let Some(payload) = self.raw.lookup(m, "und", attr, prefix) {
            return Ok(RawBlobProvider::response(payload, m.checksum, None));
        }

        Err(DataErrorKind::IdentifierNotFound.with_req(marker, req))
    }
}
