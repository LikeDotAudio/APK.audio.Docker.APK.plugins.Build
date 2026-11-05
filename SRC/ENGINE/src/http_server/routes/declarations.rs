// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The DECLARED section's routes: read the Rosetta Stone override, and write
//! it — Declare…, OK got it, Withdraw. See `crate::declarations`.
//!
//! Parameters ride in the QUERY STRING: this server does one read per request
//! (`Request::read`), and a browser may send a POST body in a second segment.

use std::sync::Mutex;

use serde_json::json;

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;
use crate::declarations::{self, write::{apply, write_whole, Edit, Refusal}};

/// One writer at a time: two clicks never interleave a read and a rewrite.
static WRITING: Mutex<()> = Mutex::new(());

/// `key` from the query, percent-decoded as UTF-8 (a person's name or note
/// may hold any character), `+` as a space.
fn arg(req: &Request, key: &str) -> String {
    for pair in req.query.split('&') {
        let Some((k, v)) = pair.split_once('=') else { continue };
        if k != key {
            continue;
        }
        let bytes = v.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'%' if i + 2 < bytes.len() => {
                    match std::str::from_utf8(&bytes[i + 1..i + 3]).ok()
                        .and_then(|h| u8::from_str_radix(h, 16).ok())
                    {
                        Some(b) => { out.push(b); i += 3; }
                        None => { out.push(b'%'); i += 1; }
                    }
                }
                b'+' => { out.push(b' '); i += 1; }
                b => { out.push(b); i += 1; }
            }
        }
        return String::from_utf8_lossy(&out).into_owned();
    }
    String::new()
}

fn refused(r: &Refusal) -> Response {
    let code = if r.code == "bad_input" { 400 } else { 500 };
    let reason = if code == 400 { "Bad Request" } else { "Internal Server Error" };
    Response::json(code, reason, json!({ "ok": false, "problem": r.card() }).to_string())
}

/// `GET /api/declarations`: the DECLARED section (live state per declaration)
/// and the catalogue a model is picked from.
pub(in crate::http_server) fn view(_req: &Request, ctx: &Ctx) -> Response {
    let roster = {
        let st = ctx.state.lock().unwrap();
        st.status_snapshot_json()["roster"].take()
    };
    let src = declarations::source();
    let mut v = declarations::view(&src, &roster);
    v["models"] = json!(declarations::models());
    Response::ok_json(v.to_string())
}

fn edit(edit: Edit) -> Response {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let src = declarations::source();
    let Some(path) = src.path.clone() else {
        return refused(&Refusal {
            code: "config_invalid",
            detail: "This engine sees only the compiled-in declared.json, so there is no file to write. \
                     Run it with the checkout's INSTRUMENTS/_komand mounted and APK_DECLARATIONS set \
                     (DISCOVERY.Engine/Docker/docker-compose.yml does), or edit the file by hand.".into(),
        });
    };
    match apply(&src.text, &edit, &crate::state::iso_now()).and_then(|(text, written)| {
        write_whole(&path, &text).map(|_| written)
    }) {
        Ok(written) => {
            println!("📜 [DECLARED] {edit:?} → {}", path.display());
            Response::ok_json(json!({
                "ok": true,
                "file": path.display().to_string(),
                "written": written,
                "commit": declarations::checkout_hint(&path),
            }).to_string())
        }
        Err(r) => refused(&r),
    }
}

/// `POST /api/declarations?locator=&model=&tag=&note=&by=` — Declare….
pub(in crate::http_server) fn declare(req: &Request, _ctx: &Ctx) -> Response {
    edit(Edit::Declare {
        locator: arg(req, "locator"), model: arg(req, "model"), tag: arg(req, "tag"),
        note: arg(req, "note"), by: arg(req, "by"),
    })
}

/// `POST /api/declarations/confirm?locator=&by=` — OK, got it.
pub(in crate::http_server) fn confirm(req: &Request, _ctx: &Ctx) -> Response {
    edit(Edit::Confirm { locator: arg(req, "locator"), by: arg(req, "by") })
}

/// `POST /api/declarations/withdraw?locator=&by=`.
pub(in crate::http_server) fn withdraw(req: &Request, _ctx: &Ctx) -> Response {
    edit(Edit::Withdraw { locator: arg(req, "locator"), by: arg(req, "by") })
}
