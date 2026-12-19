//! Projection and diagnostics of a declared HTTP source.
use crate::Shape;
use exact_plan::{FetchesRow, Plan, TypesId, Value};
use serde_json::Value as Json;

pub enum Error {
    Shape(String),
    Data(String, String),
    Unavailable(String),
}

/// A failed HTTP status keeps its diagnostic even when the body is malformed.
pub fn http_reason(body: &[u8]) -> String {
    if let Ok(Json::Object(mut fields)) = serde_json::from_slice(body) {
        if let Some(Json::String(reason)) = fields.remove("reason") {
            return reason;
        }
    }
    String::new()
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
        let token = token.replace("~1", "/").replace("~0", "~");
        at = match at {
            Json::Object(map) => map.get(&token)?,
            Json::Array(items) => items.get(array_index(&token)?)?,
            _ => return None,
        };
    }
    Some(at)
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
}
