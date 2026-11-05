// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One response: a status line, the CORS headers and a body, written once and
//! the connection closed. Handlers build a `Response`; the router writes it.

use std::borrow::Cow;
use std::io::Write;
use std::net::TcpStream;

const JSON: &str = "application/json; charset=utf-8";
const HTML: &str = "text/html; charset=utf-8";

pub(super) struct Response {
    code: u16,
    reason: &'static str,
    content_type: &'static str,
    body: Cow<'static, str>,
}

impl Response {
    pub(super) fn json(code: u16, reason: &'static str, body: impl Into<Cow<'static, str>>) -> Self {
        Response { code, reason, content_type: JSON, body: body.into() }
    }

    /// 200 OK with a JSON body — what nearly every route answers.
    pub(super) fn ok_json(body: impl Into<Cow<'static, str>>) -> Self {
        Self::json(200, "OK", body)
    }

    pub(super) fn html(code: u16, reason: &'static str, body: impl Into<Cow<'static, str>>) -> Self {
        Response { code, reason, content_type: HTML, body: body.into() }
    }

    /// A file compiled into the binary, served with its own type.
    pub(super) fn asset(content_type: &'static str, body: &'static str) -> Self {
        Response { code: 200, reason: "OK", content_type, body: Cow::Borrowed(body) }
    }

    /// The CORS preflight answer.
    pub(super) fn no_content() -> Self {
        Response { code: 204, reason: "No Content", content_type: "text/plain", body: Cow::Borrowed("") }
    }

    /// The fallback for any (method, path) no route claims.
    pub(super) fn not_found() -> Self {
        Self::json(404, "Not Found", "{\"error\": \"Not Found\", \"code\": 404}")
    }

    pub(super) fn write_to(&self, stream: &mut TcpStream) {
        send_response(stream, self.code, self.reason, self.content_type, &self.body);
    }
}

fn send_response(
    stream: &mut TcpStream,
    status_code: u16,
    status_text: &str,
    content_type: &str,
    body: &str,
) {
    let content_len = body.len();
    let resp = format!(
        "HTTP/1.1 {status_code} {status_text}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {content_len}\r\n\
         Connection: close\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Accept\r\n\
         \r\n\
         {body}"
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}
