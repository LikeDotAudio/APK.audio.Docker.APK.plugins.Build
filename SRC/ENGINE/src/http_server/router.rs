// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! (method, path) → handler: one line per route, the CORS preflight and the
//! 404. Reads one request, writes the one response its handler returns.

use std::net::TcpStream;
use std::time::Duration;

use super::context::Ctx;
use super::request::Request;
use super::response::Response;
use super::routes::{assets, capture, declarations, graveyard, kick, page, sweep, views, visa};

pub(super) fn handle(mut stream: TcpStream, ctx: Ctx) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Some(req) = Request::read(&mut stream) else { return };
    route(&req, &ctx).write_to(&mut stream);
}

fn route(req: &Request, ctx: &Ctx) -> Response {
    if req.method == "OPTIONS" {
        return Response::no_content();
    }

    let handler: fn(&Request, &Ctx) -> Response = match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/status") | ("GET", "/index.html") => page::index,
        ("GET", path) if assets::find(path).is_some() => assets::serve,
        ("GET", "/api/status") => views::status,
        ("GET", "/api/devices") => views::devices,
        ("GET", "/api/looking-for") => views::looking_for,
        ("GET", "/api/roster") | ("GET", "/api/bench") => views::roster,
        ("GET", "/api/setup") => views::setup,
        ("GET", "/api/dante") => views::dante,
        ("GET", "/api/dante/flows") => views::dante_flows,
        ("GET", "/api/deaths") | ("GET", "/api/graveyard") => views::deaths,
        ("GET", "/api/events") => views::events,
        ("POST", "/api/resurrect") => graveyard::resurrect,
        ("POST", "/api/resurrect-all") => graveyard::resurrect_all,
        ("POST", "/api/kick") => kick::kick,
        ("POST", "/api/visa/refresh") => visa::refresh,
        ("POST", "/api/visa/ear-proof") => visa::ear_proof,
        // THE ROSETTA STONE OVERRIDE: declared.json, read and written.
        ("GET", "/api/declarations") => declarations::view,
        ("POST", "/api/declarations") => declarations::declare,
        ("POST", "/api/declarations/confirm") => declarations::confirm,
        ("POST", "/api/declarations/withdraw") => declarations::withdraw,
        ("GET", "/api/capture-points") => capture::view,
        ("POST", "/api/capture-points/verify") => capture::verify,
        ("GET", "/api/discovery/sweep") => sweep::status,
        ("POST", "/api/discovery/sweep") => sweep::now,
        ("POST", "/api/scan") | ("POST", "/api/sweep") => sweep::revoke_and_sweep,
        _ => return Response::not_found(),
    };
    handler(req, ctx)
}
