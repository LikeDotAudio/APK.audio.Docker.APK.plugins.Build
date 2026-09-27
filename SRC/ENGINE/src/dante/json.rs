// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Tolerant field readers: a field, or the empty answer.

use serde_json::Value;

pub(in crate::dante) fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

pub(in crate::dante) fn opt_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

pub(in crate::dante) fn opt_num<T: TryFrom<u64>>(v: &Value, key: &str) -> Option<T> {
    v.get(key).and_then(Value::as_u64).and_then(|n| T::try_from(n).ok())
}
