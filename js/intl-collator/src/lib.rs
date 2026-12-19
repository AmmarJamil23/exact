//! Opt-in `Intl.Collator` / `localeCompare` catalogue reading `icu-collator.postcard`
//! through `exact-js-intl-catalogue`'s `PostcardBlobProvider` (LLP 1198 D4; P9 pay-for-what-you-use).
//!
//! Separated from `exact-js-intl-catalogue` so apps that do not reach `Intl.Collator` or
//! `localeCompare` pay 0 B for UCA collation code and weights.
#![forbid(unsafe_code)]

use exact_js_intl_catalogue::{PostcardBlobProvider, MAX_FORMATTER_CACHE_ENTRIES};
use icu_collator::options::{CollatorOptions as IcuOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorPreferences};
use icu_locale_core::Locale;
use std::cmp::Ordering;
use writeable::Writeable;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CollatorSensitivity {
    Base,
    Accent,
    Case,
    Variant,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CollatorOptions {
    pub sensitivity: CollatorSensitivity,
    pub numeric: bool,
}

impl Default for CollatorOptions {
    fn default() -> Self {
        Self {
            sensitivity: CollatorSensitivity::Variant,
            numeric: false,
        }
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
fn hash_key(locale: &str, options: &CollatorOptions) -> u64 {
    let mut h = FNV_OFFSET;
    for &b in locale.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h ^= 0xff;
    h = h.wrapping_mul(FNV_PRIME);
    h ^= u64::from(options.sensitivity as u8);
    h = h.wrapping_mul(FNV_PRIME);
    h ^= u64::from(options.numeric);
    h.wrapping_mul(FNV_PRIME)
}

struct StackLocale {
    buf: [u8; 64],
    len: usize,
    overflow: Option<String>,
}

impl StackLocale {
    #[inline]
    fn from_locale(locale: &Locale) -> Self {
        let mut out = Self {
            buf: [0; 64],
            len: 0,
            overflow: None,
        };
        let _ = locale.write_to(&mut out);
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

    #[inline]
    fn into_string(self) -> String {
        if let Some(owned) = self.overflow {
            owned
        } else {
            String::from(std::str::from_utf8(&self.buf[..self.len]).unwrap_or(""))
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

/// Cached `Intl.Collator` catalogue backed by `icu-collator.postcard`.
pub struct CollatorCatalogue {
    provider: PostcardBlobProvider,
    hashes: Vec<u64>,
    entries: Vec<((String, CollatorOptions), Collator)>,
    oldest: usize,
    formatter_builds: u64,
}

impl CollatorCatalogue {
    pub fn from_postcard(bytes: &[u8]) -> Result<Self, String> {
        let provider = PostcardBlobProvider::from_bytes(bytes)?;
        Ok(Self {
            provider,
            hashes: Vec::new(),
            entries: Vec::new(),
            oldest: 0,
            formatter_builds: 0,
        })
    }

    /// Counted W10 metric: total `Collator` constructions performed on cache misses.
    pub fn formatter_builds(&self) -> u64 {
        self.formatter_builds
    }

    /// Current number of cached collators (strictly bounded by [`MAX_FORMATTER_CACHE_ENTRIES`]).
    pub fn cache_len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    fn find(&self, hash: u64, locale: &str, options: &CollatorOptions) -> Option<usize> {
        for (idx, &h) in self.hashes.iter().enumerate() {
            if h == hash {
                let (cached_loc, cached_opts) = &self.entries[idx].0;
                if cached_loc == locale && cached_opts == options {
                    return Some(idx);
                }
            }
        }
        None
    }

    fn insert(&mut self, hash: u64, key: (String, CollatorOptions), coll: Collator) -> usize {
        if self.entries.len() == MAX_FORMATTER_CACHE_ENTRIES {
            let idx = self.oldest;
            self.oldest = (idx + 1) % MAX_FORMATTER_CACHE_ENTRIES;
            self.hashes[idx] = hash;
            self.entries[idx] = (key, coll);
            return idx;
        }
        let idx = self.entries.len();
        self.hashes.push(hash);
        self.entries.push((key, coll));
        idx
    }

    pub fn compare(
        &mut self,
        locale_tag: &str,
        options: &CollatorOptions,
        a: &str,
        b: &str,
    ) -> Result<Ordering, String> {
        let raw_hash = hash_key(locale_tag, options);
        if let Some(idx) = self.find(raw_hash, locale_tag, options) {
            return Ok(self.entries[idx].1.as_borrowed().compare(a, b));
        }
        let mut locale: Locale = locale_tag
            .parse()
            .map_err(|e| format!("invalid BCP 47 locale `{locale_tag}`: {e}"))?;
        // Canonicalize cache key: drop private-use (`-x-...`), transformed, and other
        // non-collation extensions so distinct `-x-*` tags collapse to one entry.
        locale.extensions.private.clear();
        locale.extensions.transform.clear();
        locale.extensions.other.clear();
        let canonical = StackLocale::from_locale(&locale);
        let canon_str = canonical.as_str();
        let hash = hash_key(canon_str, options);
        if let Some(idx) = self.find(hash, canon_str, options) {
            return Ok(self.entries[idx].1.as_borrowed().compare(a, b));
        }
        let mut prefs = CollatorPreferences::from(&locale);
        if options.numeric {
            prefs.numeric_ordering = Some(CollationNumericOrdering::True);
        }
        let mut opts = IcuOptions::default();
        opts.strength = Some(match options.sensitivity {
            CollatorSensitivity::Base => Strength::Primary,
            CollatorSensitivity::Accent => Strength::Secondary,
            CollatorSensitivity::Case => Strength::Tertiary,
            CollatorSensitivity::Variant => Strength::Quaternary,
        });
        let coll = Collator::try_new_with_buffer_provider(&self.provider, prefs, opts)
            .map_err(|e| format!("Collator({locale_tag}): {e}"))?;
        let idx = self.insert(hash, (canonical.into_string(), options.clone()), coll);
        self.formatter_builds += 1;
        Ok(self.entries[idx].1.as_borrowed().compare(a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_invalid_collator_blob_is_refused() {
        assert!(CollatorCatalogue::from_postcard(b"NOT_ICU").is_err());
    }
}
