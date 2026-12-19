//! The TypeScript seam's reply (LLP 1056 D1): what `canvasSeam(draw).draw`
//! in `canvas/recorder.js` returns, `{"lists":[base64…],"frame":bool,
//! "error":null|string,"notes":[string…]}`, read without a JSON library so
//! the web's wasm and native hosts share it.

/// A draw's reply from a TypeScript module.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeamReply {
    /// The recorded lists, decoded.
    pub lists: Vec<Vec<u8>>,
    /// Whether it asked for another frame.
    pub frame: bool,
    /// What it threw.
    pub error: Option<String>,
    /// Development notes.
    pub notes: Vec<String>,
}

struct Cursor<'a> {
    s: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn ws(&mut self) {
        while self.at < self.s.len() && self.s[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }
    fn eat(&mut self, b: u8) -> Result<(), String> {
        self.ws();
        if self.s.get(self.at) == Some(&b) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!(
                "seam reply: expected `{}` at {}",
                b as char, self.at
            ))
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.at).copied()
    }
    fn word(&mut self, w: &str) -> bool {
        self.ws();
        if self.s[self.at..].starts_with(w.as_bytes()) {
            self.at += w.len();
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        let mut plain_start = self.at;
        loop {
            let Some(&c) = self.s.get(self.at) else {
                return Err("seam reply: unterminated string".into());
            };
            match c {
                b'"' => {
                    let chunk = &self.s[plain_start..self.at];
                    self.at += 1;
                    if out.is_empty() {
                        return Ok(std::str::from_utf8(chunk)
                            .map(str::to_owned)
                            .unwrap_or_else(|_| String::from_utf8_lossy(chunk).into_owned()));
                    }
                    push_utf8_lossy(&mut out, chunk);
                    return Ok(out);
                }
                b'\\' => {
                    push_utf8_lossy(&mut out, &self.s[plain_start..self.at]);
                    self.at += 1;
                    let e = *self.s.get(self.at).ok_or("seam reply: bad escape")?;
                    self.at += 1;
                    match e {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            let hex = std::str::from_utf8(
                                self.s
                                    .get(self.at..self.at + 4)
                                    .ok_or("seam reply: bad \\u")?,
                            )
                            .map_err(|e| e.to_string())?;
                            let mut code =
                                u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                            self.at += 4;
                            // A high surrogate pairs only with a low one; any other
                            // escape after it is read on its own (RFC 8259 §7).
                            let low = (0xD800..0xDC00)
                                .contains(&code)
                                .then(|| self.s[self.at..].strip_prefix(b"\\u"))
                                .flatten()
                                .and_then(|r| r.get(..4))
                                .and_then(|h| std::str::from_utf8(h).ok())
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .filter(|low| (0xDC00..0xE000).contains(low));
                            if let Some(low) = low {
                                code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                self.at += 6;
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        other => out.push(other as char),
                    }
                    plain_start = self.at;
                }
                _ => {
                    self.at += 1;
                }
            }
        }
    }

    fn string_borrowed_or_owned(&mut self) -> Result<std::borrow::Cow<'a, str>, String> {
        self.eat(b'"')?;
        let start = self.at;
        while let Some(&c) = self.s.get(self.at) {
            if c == b'"' {
                let raw = &self.s[start..self.at];
                self.at += 1;
                return Ok(match std::str::from_utf8(raw) {
                    Ok(s) => std::borrow::Cow::Borrowed(s),
                    Err(_) => std::borrow::Cow::Owned(String::from_utf8_lossy(raw).into_owned()),
                });
            }
            if c == b'\\' {
                self.at = start - 1;
                return self.string().map(std::borrow::Cow::Owned);
            }
            self.at += 1;
        }
        Err("seam reply: unterminated string".into())
    }

    fn base64_lists(&mut self) -> Result<Vec<Vec<u8>>, String> {
        self.eat(b'[')?;
        let mut out = Vec::new();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(out);
        }
        loop {
            let encoded = self.string_borrowed_or_owned()?;
            out.push(base64_decode(&encoded)?);
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(out);
                }
                _ => return Err("seam reply: bad array".into()),
            }
        }
    }
    fn strings(&mut self) -> Result<Vec<String>, String> {
        self.eat(b'[')?;
        let mut out = Vec::new();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(out);
        }
        loop {
            out.push(self.string()?);
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(out);
                }
                _ => return Err("seam reply: bad array".into()),
            }
        }
    }
}

fn push_utf8_lossy(out: &mut String, bytes: &[u8]) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        out.push_str(s);
    } else {
        out.push_str(&String::from_utf8_lossy(bytes));
    }
}

const B64_INVALID: u8 = 0xff;
const B64_TABLE: [u8; 256] = {
    let mut t = [B64_INVALID; 256];
    let mut i = 0u8;
    while i < 26 {
        t[(b'A' + i) as usize] = i;
        t[(b'a' + i) as usize] = i + 26;
        i += 1;
    }
    let mut d = 0u8;
    while d < 10 {
        t[(b'0' + d) as usize] = d + 52;
        d += 1;
    }
    t[b'+' as usize] = 62;
    t[b'/' as usize] = 63;
    t
};

/// Decode standard base64 (with or without padding).
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let raw = text.as_bytes();
    let trimmed = raw
        .strip_suffix(b"==")
        .or_else(|| raw.strip_suffix(b"="))
        .unwrap_or(raw);
    if !trimmed.contains(&b'=') {
        let mut out = Vec::with_capacity(trimmed.len() * 3 / 4);
        let mut chunks = trimmed.chunks_exact(4);
        for chunk in &mut chunks {
            let a = B64_TABLE[chunk[0] as usize];
            let b = B64_TABLE[chunk[1] as usize];
            let c = B64_TABLE[chunk[2] as usize];
            let d = B64_TABLE[chunk[3] as usize];
            if (a | b | c | d) == B64_INVALID {
                for &byte in chunk {
                    if B64_TABLE[byte as usize] == B64_INVALID {
                        return Err(format!("base64: `{}`", byte as char));
                    }
                }
            }
            let n = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | (d as u32);
            out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut n = 0u32;
            for (i, &byte) in rem.iter().enumerate() {
                let v = B64_TABLE[byte as usize];
                if v == B64_INVALID {
                    return Err(format!("base64: `{}`", byte as char));
                }
                n |= (v as u32) << (18 - 6 * i);
            }
            out.push((n >> 16) as u8);
            if rem.len() > 2 {
                out.push((n >> 8) as u8);
            }
        }
        return Ok(out);
    }
    // Fallback when `=` appears before the end.
    let mut out = Vec::with_capacity(raw.len() * 3 / 4);
    let mut buf = [0u32; 4];
    let mut len = 0usize;
    for &byte in raw {
        if byte == b'=' {
            continue;
        }
        let v = B64_TABLE[byte as usize];
        if v == B64_INVALID {
            return Err(format!("base64: `{}`", byte as char));
        }
        buf[len] = v as u32;
        len += 1;
        if len == 4 {
            let n = (buf[0] << 18) | (buf[1] << 12) | (buf[2] << 6) | buf[3];
            out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            len = 0;
        }
    }
    if len > 0 {
        let mut n = 0u32;
        for (i, &v) in buf[..len].iter().enumerate() {
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if len > 2 {
            out.push((n >> 8) as u8);
        }
    }
    Ok(out)
}

/// Read a seam reply.
pub fn reply(json: &str) -> Result<SeamReply, String> {
    let mut c = Cursor {
        s: json.as_bytes(),
        at: 0,
    };
    let mut out = SeamReply::default();
    c.eat(b'{')?;
    if c.peek() == Some(b'}') {
        return Ok(out);
    }
    loop {
        let key = c.string_borrowed_or_owned()?;
        c.eat(b':')?;
        match key.as_ref() {
            "lists" => out.lists = c.base64_lists()?,
            "notes" => out.notes = c.strings()?,
            "frame" => out.frame = c.word("true") || !c.word("false"),
            "error" => {
                out.error = if c.word("null") {
                    None
                } else {
                    Some(c.string()?)
                }
            }
            other => return Err(format!("seam reply: unknown field `{other}`")),
        }
        match c.peek() {
            Some(b',') => c.at += 1,
            Some(b'}') => return Ok(out),
            _ => return Err("seam reply: bad object".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_reads_back() {
        let r = reply(
            r#"{"lists":["RUMyRAEAAAA="],"frame":true,"error":"TypeError: \"x\" é é","notes":[]}"#,
        )
        .unwrap();
        assert_eq!(r.lists, vec![b"EC2D\x01\0\0\0".to_vec()]);
        assert!(r.frame);
        assert_eq!(r.error.as_deref(), Some("TypeError: \"x\" é é"));
        assert_eq!(
            reply(r#"{"lists":[],"frame":false,"error":null,"notes":["n"]}"#)
                .unwrap()
                .notes,
            ["n"]
        );
        assert_eq!(base64_decode("YWI").unwrap(), b"ab");
    }

    #[test]
    fn a_lone_high_surrogate_is_not_paired_with_the_escape_after_it() {
        let error = |s: &str| {
            reply(&format!(
                r#"{{"lists":[],"frame":false,"error":"{s}","notes":[]}}"#
            ))
            .unwrap()
            .error
            .unwrap()
        };
        assert_eq!(error(r"😀"), "\u{1f600}");
        assert_eq!(error(r"\ud83d\ud83d"), "\u{fffd}\u{fffd}");
        assert_eq!(error(r"\ud83d\u0001 tail"), "\u{fffd}\u{1} tail");
        assert_eq!(error(r"\ud83dA"), "\u{fffd}A");
    }
}
