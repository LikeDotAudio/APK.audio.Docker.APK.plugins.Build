// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One request, as this server sees it: a single read of at most 4096 bytes
//! turned into a method, a path, a query, the raw text and whether the caller
//! asked for JSON.

use std::io::Read;
use std::net::TcpStream;

pub(super) struct Request {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) query: String,
    /// The whole read, headers and body, as text.
    pub(super) raw: String,
    /// An `Accept: application/json` header, or `format=json` in the query.
    pub(super) wants_json: bool,
}

impl Request {
    /// One read, one request. None when the read fails, is empty, or has no
    /// request line with at least a method and a path — the caller closes
    /// without answering, as it always has.
    pub(super) fn read(stream: &mut TcpStream) -> Option<Request> {
        let mut buf = [0u8; 4096];
        let n = match stream.read(&mut buf) {
            Ok(n) if n > 0 => n,
            _ => return None,
        };

        let req_str = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_str.lines().next()?;

        let parts: Vec<&str> = first_line.split_whitespace().collect();
        if parts.len() < 2 {
            return None;
        }

        let method = parts[0];
        let full_path = parts[1];
        let path = full_path.split('?').next().unwrap_or("/");
        let query = full_path.split('?').nth(1).unwrap_or("");

        // Check Accept header
        let wants_json = req_str.lines().any(|l| {
            let l_lower = l.to_lowercase();
            l_lower.starts_with("accept:") && l_lower.contains("application/json")
        }) || query.contains("format=json");

        Some(Request {
            method: method.to_string(),
            path: path.to_string(),
            query: query.to_string(),
            raw: req_str.to_string(),
            wants_json,
        })
    }

    /// One key of the query string, percent-decoded.
    pub(super) fn query_value(&self, key: &str) -> Option<String> {
        query_value(&self.query, key)
    }

    /// A string field of the JSON body, or else the same key in the query;
    /// empty when neither has it. The one spelling of "id from the body, or
    /// `?id=` for a caller with no body to give".
    pub(super) fn param(&self, key: &str) -> String {
        request_body(&self.raw)
            .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
            .and_then(|v| v.get(key).and_then(|i| i.as_str()).map(str::to_string))
            .or_else(|| query_value(&self.query, key))
            .unwrap_or_default()
    }
}

/// The body of a request this server already has whole in `buf` — everything
/// after the blank line that ends the headers. None when there is no such line
/// or nothing follows it.
/// ONE READ IS ALL THIS SERVER DOES (see Request::read), so a body larger than
/// that read is truncated; the only bodies posted here are one short id.
fn request_body(req_str: &str) -> Option<String> {
    req_str
        .find("\r\n\r\n")
        .map(|i| i + 4)
        .or_else(|| req_str.find("\n\n").map(|i| i + 2))
        .map(|start| req_str[start..].trim_end_matches('\0').trim().to_string())
        .filter(|b| !b.is_empty())
}

/// `id=foo&x=1` → the value of one key, percent-decoded enough for the ids this
/// engine mints (they carry `:` and `.`, which a browser encodes).
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k != key {
            return None;
        }
        let mut out = String::with_capacity(v.len());
        let bytes = v.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'%' if i + 2 < bytes.len() => {
                    match u8::from_str_radix(&v[i + 1..i + 3], 16) {
                        Ok(byte) => {
                            out.push(byte as char);
                            i += 3;
                        }
                        Err(_) => {
                            out.push('%');
                            i += 1;
                        }
                    }
                }
                b'+' => {
                    out.push(' ');
                    i += 1;
                }
                other => {
                    out.push(other as char);
                    i += 1;
                }
            }
        }
        Some(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two parsers the resurrect route added. An id arrives from the wire
    /// and carries `:` and `.`, which a browser percent-encodes.
    #[test]
    fn test_request_body_and_query_value() {
        let req = "POST /api/resurrect HTTP/1.1\r\nHost: x\r\n\r\n{\"id\": \"nmos:10.0.0.1\"}";
        assert_eq!(
            request_body(req).as_deref(),
            Some("{\"id\": \"nmos:10.0.0.1\"}")
        );
        assert_eq!(request_body("GET / HTTP/1.1\r\nHost: x\r\n\r\n"), None);

        assert_eq!(
            query_value("id=nmos%3A10.0.0.1&x=1", "id").as_deref(),
            Some("nmos:10.0.0.1")
        );
        assert_eq!(query_value("id=a+b", "id").as_deref(), Some("a b"));
        assert_eq!(query_value("other=1", "id"), None);
    }
}
