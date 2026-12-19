//! Projection and diagnostics of a declared HTTP source.
use crate::json::Number;
use crate::parse::{Error as ParseError, Items, Members, Parser, Visit};
use crate::Shape;
use exact_plan::{FetchesRow, Plan, TypesId, Value};
use serde_json::Value as Json;

pub enum Error {
    Shape(String),
    Data(String, String),
    Unavailable(String),
}

struct Skip;

impl Visit for Skip {
    type Out = ();
    fn null(self) {}
    fn bool(self, _: bool) {}
    fn number(self, _: Number) {}
    fn string(self, _: &str) {}
    fn array(self, items: &mut Items<'_, '_>) -> Result<(), ParseError> {
        while items.next(Skip)?.is_some() {}
        Ok(())
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<(), ParseError> {
        while members.key()?.is_some() {
            members.value(Skip)?;
        }
        Ok(())
    }
}

struct ReasonField;

impl Visit for ReasonField {
    type Out = Option<String>;
    fn null(self) -> Option<String> {
        None
    }
    fn bool(self, _: bool) -> Option<String> {
        None
    }
    fn number(self, _: Number) -> Option<String> {
        None
    }
    fn string(self, value: &str) -> Option<String> {
        Some(value.to_owned())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Option<String>, ParseError> {
        while items.next(Skip)?.is_some() {}
        Ok(None)
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Option<String>, ParseError> {
        while members.key()?.is_some() {
            members.value(Skip)?;
        }
        Ok(None)
    }
}

struct TopReason;

impl Visit for TopReason {
    type Out = String;
    fn null(self) -> String {
        String::new()
    }
    fn bool(self, _: bool) -> String {
        String::new()
    }
    fn number(self, _: Number) -> String {
        String::new()
    }
    fn string(self, _: &str) -> String {
        String::new()
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<String, ParseError> {
        while items.next(Skip)?.is_some() {}
        Ok(String::new())
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<String, ParseError> {
        let mut reason = None;
        while let Some(key) = members.key()? {
            if key == "reason" {
                reason = members.value(ReasonField)?;
            } else {
                members.value(Skip)?;
            }
        }
        Ok(reason.unwrap_or_default())
    }
}

/// A failed HTTP status keeps its diagnostic even when the body is malformed.
pub fn http_reason(body: &[u8]) -> String {
    let mut parser = Parser::new(body);
    let Ok(reason) = parser.value(TopReason) else {
        return String::new();
    };
    if parser.end().is_ok() {
        reason
    } else {
        String::new()
    }
}

pub fn project(plan: &Plan, row: &FetchesRow, ty: TypesId, body: &[u8]) -> Result<Value, Error> {
    let source = plan.str(plan.sources[row.source.0 as usize].name);
    let json: Json = serde_json::from_slice(body).map_err(|e| {
        Error::Data(
            format!("{source}: the reply is not JSON: {e}"),
            String::new(),
        )
    })?;
    if plan.str(row.body) == "graphql" {
        if let Some((message, code)) = graphql_error(&json) {
            return Err(Error::Data(format!("{source}: {message}"), code));
        }
    }
    let pointer = plan.str(row.pointer);
    let shaped = |why: String| Error::Shape(format!("{source}: {why}"));
    let at = self::pointer(&json, pointer)
        .ok_or_else(|| shaped(format!("the reply has nothing at `{pointer}`")))?;
    let shape = Shape::from_plan(plan, ty).map_err(Error::Unavailable)?;
    let value = crate::project_json(at, &shape).map_err(&shaped)?;
    if !value.conforms(plan, ty) {
        return Err(shaped(exact_plan::mismatch(plan, &value, ty)));
    }
    Ok(value)
}

/// The value at RFC 6901 JSON Pointer `pointer` in `json`.
pub fn pointer<'a>(json: &'a Json, pointer: &str) -> Option<&'a Json> {
    if pointer.is_empty() {
        return Some(json);
    }
    let mut at = json;
    for token in pointer.strip_prefix('/')?.split('/') {
        let unescaped;
        let key = if token.as_bytes().contains(&b'~') {
            unescaped = unescape_pointer_token(token);
            unescaped.as_str()
        } else {
            token
        };
        at = match at {
            Json::Object(map) => map.get(key)?,
            Json::Array(items) => items.get(array_index(key)?)?,
            _ => return None,
        };
    }
    Some(at)
}

fn unescape_pointer_token(token: &str) -> String {
    let bytes = token.as_bytes();
    let mut out = String::with_capacity(token.len());
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'~' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'1' => {
                    out.push_str(&token[start..i]);
                    out.push('/');
                    i += 2;
                    start = i;
                    continue;
                }
                b'0' => {
                    out.push_str(&token[start..i]);
                    out.push('~');
                    i += 2;
                    start = i;
                    continue;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push_str(&token[start..]);
    out
}

/// An RFC 6901 array-index token (§4): `0`, or ASCII decimal digits without a leading zero;
/// no sign. Every JSON Pointer reader of a declared source reads an index with it.
pub fn array_index(token: &str) -> Option<usize> {
    let digits = !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit());
    (digits && (token == "0" || !token.starts_with('0')))
        .then(|| token.parse().ok())
        .flatten()
}

/// A GraphQL reply's first error (GraphQL §7.1.2), as `(message, code)`:
/// its `message`, and its `extensions.code` when that is a string.
pub fn graphql_error(json: &Json) -> Option<(String, String)> {
    let first = json.get("errors")?.as_array()?.first()?;
    let message = (first.get("message").and_then(Json::as_str))
        .unwrap_or("the GraphQL operation failed")
        .to_string();
    let code = (first.pointer("/extensions/code").and_then(Json::as_str))
        .unwrap_or("")
        .to_string();
    Some((message, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signed, empty, padded or non-ASCII token is no array index, and stays a legal
    /// member name.
    #[test]
    fn an_array_index_is_unsigned_ascii_digits_without_a_leading_zero() {
        let list: Json = serde_json::from_str(r#"["zero","one"]"#).unwrap();
        let object: Json = serde_json::from_str(r#"{"+1":"one","01":"two"}"#).unwrap();
        assert_eq!(pointer(&list, "/1"), Some(&Json::from("one")));
        assert_eq!(pointer(&list, "/0"), Some(&Json::from("zero")));
        for token in ["+1", "-1", "01", "１", "", " 1"] {
            assert_eq!(pointer(&list, &format!("/{token}")), None, "{token:?}");
            assert_eq!(array_index(token), None, "{token:?}");
        }
        assert_eq!(pointer(&object, "/+1"), Some(&Json::from("one")));
        assert_eq!(pointer(&object, "/01"), Some(&Json::from("two")));
    }

    #[test]
    fn http_reason_streaming_matches_dom_across_edge_cases() {
        let cases: &[(&[u8], &str)] = &[
            (br#"{"reason":"rate limited"}"#, "rate limited"),
            (
                br#"  { "code": 429, "reason": "line\n\"quoted\" \u00e9" }  "#,
                "line\n\"quoted\" \u{00e9}",
            ),
            (
                br#"{"nested":{"reason":"ignore"},"other":[1,{"reason":"no"}]}"#,
                "",
            ),
            (br#"{"reason":"first","reason":"second"}"#, "second"),
            (br#"{"reason":"first","reason":42}"#, ""),
            (br#"{"reason":null}"#, ""),
            (br#"[{"reason":"in array"}]"#, ""),
            (br#"{"reason":"trailing"} extra"#, ""),
            (br#"{"reason":"unclosed""#, ""),
            (b"", ""),
        ];
        for &(body, expected) in cases {
            assert_eq!(
                http_reason(body),
                expected,
                "body={:?}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[test]
    fn pointer_unescaping_and_fast_path_match_rfc6901() {
        let mut inner = serde_json::Map::new();
        inner.insert("~1".into(), Json::from("tilde-one"));
        inner.insert("/0".into(), Json::from("slash-zero"));
        inner.insert(["~", "/"].concat(), Json::from("tilde-slash"));
        let doc = serde_json::json!({ "a": { "b": [Json::Object(inner)] } });
        assert_eq!(pointer(&doc, ""), Some(&doc));
        assert_eq!(pointer(&doc, "a/b"), None);
        assert_eq!(pointer(&doc, "/a/b/0/~01"), Some(&Json::from("tilde-one")));
        assert_eq!(pointer(&doc, "/a/b/0/~10"), Some(&Json::from("slash-zero")));
        assert_eq!(
            pointer(&doc, "/a/b/0/~~1"),
            Some(&Json::from("tilde-slash"))
        );
        assert_eq!(
            pointer(&doc, "/a/b/0/~0~1"),
            Some(&Json::from("tilde-slash"))
        );
    }
}
