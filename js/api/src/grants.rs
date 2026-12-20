//! Stateless native grants travel with the bytecode covered by the app digest (LLP 1209.001 D2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatelessGrants {
    pub clock: bool,
    pub crypto_random: bool,
}

impl StatelessGrants {
    pub const CLOCK: Self = Self {
        clock: true,
        crypto_random: false,
    };
    pub const CRYPTO_RANDOM: Self = Self {
        clock: false,
        crypto_random: true,
    };
    pub const BOTH: Self = Self {
        clock: true,
        crypto_random: true,
    };

    // Only granted apps carry the versioned section. A reader expecting plain
    // IBC rejects it at the end of the last Ibex section.
    const TAG: &[u8] = b"XG01";

    pub fn append_to(self, bytes: &mut Vec<u8>) {
        let flags = u8::from(self.clock) | (u8::from(self.crypto_random) << 1);
        if flags != 0 {
            bytes.extend_from_slice(Self::TAG);
            bytes.push(flags);
        }
    }

    /// The flags and the net.fetch grant lines of a trailer: an optional `XG01` flag byte,
    /// then an optional `XF01` section holding a little-endian length and the lines. A carrier
    /// that knows only `XG01` refuses a trailer with fetch grants instead of dropping them,
    /// and this one refuses a later `XF` version the same way.
    pub fn decode(section: &[u8]) -> Option<(Self, Vec<String>)> {
        let (grants, rest) = match section.strip_prefix(Self::TAG) {
            Some([flags, rest @ ..]) => (
                match flags {
                    1 => Self::CLOCK,
                    2 => Self::CRYPTO_RANDOM,
                    3 => Self::BOTH,
                    _ => return None,
                },
                rest,
            ),
            Some([]) => return None,
            None => (Self::default(), section),
        };
        if rest.is_empty() {
            return Some((grants, Vec::new()));
        }
        let rest = rest.strip_prefix(FETCH_TAG)?;
        let (len, text) = rest.split_first_chunk::<4>()?;
        let text = core::str::from_utf8(text).ok()?;
        if text.len() != u32::from_le_bytes(*len) as usize || text.is_empty() {
            return None;
        }
        Some((grants, text.split('\n').map(String::from).collect()))
    }
}

const FETCH_TAG: &[u8] = b"XF01";

/// Append the app's `net.fetch` grant lines after any flag section.
pub fn append_fetch_grants(lines: &[String], bytes: &mut Vec<u8>) {
    if lines.is_empty() {
        return;
    }
    let text = lines.join("\n");
    bytes.extend_from_slice(FETCH_TAG);
    bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines round-trip after the flags; a carrier must refuse what it cannot read.
    #[test]
    fn fetch_grants_follow_the_flags_and_unknown_versions_are_refused() {
        let lines = vec![
            "net.fetch https://a.test".to_owned(),
            "net.fetch https://b.test".to_owned(),
        ];
        let mut bytes = Vec::new();
        StatelessGrants::CLOCK.append_to(&mut bytes);
        append_fetch_grants(&lines, &mut bytes);
        assert_eq!(
            StatelessGrants::decode(&bytes),
            Some((StatelessGrants::CLOCK, lines.clone()))
        );
        let mut alone = Vec::new();
        append_fetch_grants(&lines, &mut alone);
        assert_eq!(
            StatelessGrants::decode(&alone),
            Some((StatelessGrants::default(), lines))
        );
        let mut later = alone.clone();
        later[3] = b'2';
        assert_eq!(StatelessGrants::decode(&later), None);
        assert_eq!(StatelessGrants::decode(&alone[..alone.len() - 1]), None);
    }
}
