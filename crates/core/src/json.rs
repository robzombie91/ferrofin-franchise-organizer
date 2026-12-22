//! The two forms of JSON the C# plugin uses. Files: camelCase, GUIDs with dashes, nulls written. API: PascalCase, GUIDs
//! without dashes, nulls left out, and requests read in any letter case of the first letter.

use crate::{Error, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::cell::Cell;

thread_local! {
    static DASHED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn dashed() -> bool {
    DASHED.get()
}

/// A value as a file holds it.
pub fn stored(value: &impl Serialize) -> Value {
    DASHED.set(true);
    let json = serde_json::to_value(value);
    DASHED.set(false);
    json.unwrap_or_default()
}

/// A value of the camelCase model as the API answers it.
pub fn api(value: &impl Serialize) -> Value {
    fn pascal(v: Value) -> Value {
        match v {
            Value::Array(a) => a.into_iter().map(pascal).collect(),
            Value::Object(o) => o.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| if is_data(&k, &v) { (first(&k, char::to_ascii_uppercase), v) } else if k == "type" { (k, v) } else { (first(&k, char::to_ascii_uppercase), pascal(v)) }).collect(),
            other => other,
        }
    }
    pascal(serde_json::to_value(value).unwrap_or_default())
}

/// Reads the body of a request.
pub fn request<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let invalid = |e: serde_json::Error| Error::invalid(format!("The request could not be read: {e}"));
    let value: Value = serde_json::from_slice(body).map_err(invalid)?;
    serde_json::from_value(camel(value)).map_err(invalid)
}

pub fn camel(v: Value) -> Value {
    match v {
        Value::Array(a) => a.into_iter().map(camel).collect(),
        Value::Object(o) => {
            let rename = |(k, v): (String, Value)| {
                let k = first(&k, char::to_ascii_lowercase);
                let v = if is_data(&k, &v) { v } else { camel(v) };
                (k, v)
            };
            Value::Object(o.into_iter().map(rename).collect::<Map<_, _>>())
        }
        other => other,
    }
}

// Objects whose keys are data, not member names.
fn is_data(key: &str, value: &Value) -> bool {
    value.is_object() && matches!(key, "providerIds" | "layouts" | "entries" | "ids" | "seasonNames")
}

fn first(key: &str, change: fn(&char) -> char) -> String {
    let mut chars = key.chars();
    chars.next().map_or_else(String::new, |c| std::iter::once(change(&c)).chain(chars).collect())
}
