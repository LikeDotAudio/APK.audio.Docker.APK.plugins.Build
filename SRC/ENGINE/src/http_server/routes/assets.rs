// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The files the status page loads beside itself, compiled in like the page.
//!
//! The page is ONE source with two doors — this server, and the OS window
//! that .apk.scripts/sync_discovery_page.py writes from it — so it links its
//! kit rather than inlining it: the brand and state tokens and THE ONE TABLE
//! (byte copies held by vendor_contract_web.py / vendor_shared_web.py) and
//! the Wi-Fi heatmap (a byte copy of the OS module, held by the sync script).
//! Relative links, so they resolve here at `/` and through `/discovery/`.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

const JS: &str = "application/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";

pub(in crate::http_server) const ASSETS: &[(&str, &str, &str)] = &[
    // The heatmap is four files (ROAD-3761), in the order the page links them.
    ("/cad-wifi-heatmap-bluetooth.js", JS, include_str!("../../cad-wifi-heatmap-bluetooth.js")),
    ("/cad-wifi-heatmap-geojson.js", JS, include_str!("../../cad-wifi-heatmap-geojson.js")),
    ("/cad-wifi-heatmap-rf.js", JS, include_str!("../../cad-wifi-heatmap-rf.js")),
    ("/cad-wifi-heatmap.js", JS, include_str!("../../cad-wifi-heatmap.js")),
    ("/vendor/apk-table/apk-table.js", JS, include_str!("../../vendor/apk-table/apk-table.js")),
    ("/vendor/apk-decorate/apk-decorate.js", JS, include_str!("../../vendor/apk-decorate/apk-decorate.js")),
    ("/vendor/apk-icon-size/apk-icon-size.js", JS, include_str!("../../vendor/apk-icon-size/apk-icon-size.js")),
    ("/vendor/apk-table/apk-table.css", CSS, include_str!("../../vendor/apk-table/apk-table.css")),
    ("/vendor/apk-contracts/apk-tokens.css", CSS, include_str!("../../vendor/apk-contracts/apk-tokens.css")),
    // The page's own stylesheet and script, cut out of status.html (ROAD-3748),
    // in the order the page links them.
    ("/status.css", CSS, include_str!("../../status.css")),
    ("/status/panels.css", CSS, include_str!("../../status/panels.css")),
    ("/status/state.js", JS, include_str!("../../status/state.js")),
    ("/status/fetch.js", JS, include_str!("../../status/fetch.js")),
    ("/status/roster.js", JS, include_str!("../../status/roster.js")),
    ("/status/instruments.js", JS, include_str!("../../status/instruments.js")),
    ("/status/plugins.js", JS, include_str!("../../status/plugins.js")),
    ("/status/sort.js", JS, include_str!("../../status/sort.js")),
    ("/status/wires.js", JS, include_str!("../../status/wires.js")),
    ("/status/hardware.js", JS, include_str!("../../status/hardware.js")),
    ("/status/icons.js", JS, include_str!("../../status/icons.js")),
    ("/status/tiles.js", JS, include_str!("../../status/tiles.js")),
    ("/status/boot.js", JS, include_str!("../../status/boot.js")),
];

pub(in crate::http_server) fn find(path: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    ASSETS.iter().find(|(p, _, _)| *p == path)
}

pub(in crate::http_server) fn serve(req: &Request, _ctx: &Ctx) -> Response {
    match find(&req.path) {
        Some((_, kind, body)) => Response::asset(kind, body),
        None => Response::not_found(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every file the page links at ./ is one this server answers.
    #[test]
    fn every_linked_file_is_served() {
        let page = include_str!("../../status.html");
        for (path, _, body) in ASSETS {
            assert!(!body.is_empty(), "{path} is empty");
            assert!(page.contains(&format!("\".{path}\"")), "status.html does not link .{path}");
        }
    }
}
