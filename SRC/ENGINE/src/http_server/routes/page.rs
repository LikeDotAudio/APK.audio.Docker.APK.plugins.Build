// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The dashboard page, compiled in, and its template smoke test.
//!
//! THE PAGE IS ASSEMBLED ONCE (ROAD-3748). `status.html` is the shell; each
//! `<!-- include status/<part>.html -->` line in it is replaced by that part,
//! compiled in below, so the page served is the one page it always was. Its
//! stylesheet and scripts are files it links (assets.rs serves them).
//! `.apk.scripts/sync_discovery_page.py` assembles the OS copy the same way.

use std::sync::LazyLock;

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

/// The markup parts the shell includes, by the name its include lines give.
const PARTS: &[(&str, &str)] = &[
    ("status/tabs-roster.html", include_str!("../../status/tabs-roster.html")),
    ("status/tabs-engine.html", include_str!("../../status/tabs-engine.html")),
    ("status/tabs-wire.html", include_str!("../../status/tabs-wire.html")),
    ("status/tabs-ports.html", include_str!("../../status/tabs-ports.html")),
    ("status/tabs-hardware.html", include_str!("../../status/tabs-hardware.html")),
    ("status/tabs-dante.html", include_str!("../../status/tabs-dante.html")),
];

/// `shell` with every `<!-- include NAME -->` line replaced by the part of that
/// name, whole line for whole file. An unknown name leaves its line as it is,
/// which the test below reads as a failure.
fn assemble(shell: &str, parts: &[(&str, &str)]) -> String {
    let mut page = String::with_capacity(shell.len() + parts.iter().map(|(_, body)| body.len()).sum::<usize>());
    for line in shell.split_inclusive('\n') {
        let name = line.trim().strip_prefix("<!-- include ").and_then(|rest| rest.strip_suffix(" -->"));
        match name.and_then(|name| parts.iter().find(|(n, _)| *n == name)) {
            Some((_, body)) => page.push_str(body),
            None => page.push_str(line),
        }
    }
    page
}

pub(in crate::http_server) static STATUS_HTML: LazyLock<String> =
    LazyLock::new(|| assemble(include_str!("../../status.html"), PARTS));

/// `/`, `/status`, `/index.html`: the page, or the status snapshot when the
/// caller asked for JSON.
pub(in crate::http_server) fn index(req: &Request, ctx: &Ctx) -> Response {
    if req.wants_json {
        let json_data = {
            let st = ctx.state.lock().unwrap();
            st.status_snapshot_json().to_string()
        };
        Response::ok_json(json_data)
    } else {
        Response::html(200, "OK", STATUS_HTML.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page as a browser holds it: the assembled markup, then every file
    /// it links under `./status` (the stylesheet and the page script).
    fn whole_page() -> String {
        let mut page = STATUS_HTML.clone();
        for (path, _, body) in super::super::assets::ASSETS {
            if path.starts_with("/status") {
                page.push_str(body);
            }
        }
        page
    }

    #[test]
    fn every_include_line_is_a_part_and_every_part_is_included() {
        assert!(!STATUS_HTML.contains("<!-- include "), "an include line names no part");
        let shell = include_str!("../../status.html");
        for (name, body) in PARTS {
            assert!(!body.is_empty(), "{name} is empty");
            assert!(shell.contains(&format!("<!-- include {name} -->")), "status.html never includes {name}");
        }
    }

    #[test]
    fn test_html_template_contains_key_elements() {
        let page = whole_page();
        let page = page.as_str();
        assert!(page.contains("APK.audio"));
        assert!(page.contains("Discovery Engine Status"));
        assert!(page.contains("Discovered Devices (Found)"));
        assert!(page.contains("What It Is Looking For"));
        assert!(page.contains("Supervised Plugins"));
        // THREE LISTENER TABS, NOT ONE. They were a single "Wire Listeners
        // (mDNS / PTP / SAP)" tab whose name had to list its own contents;
        // each wire is its own question and now its own tab, with its own
        // count rather than their sum.
        assert!(page.contains("mDNS Services"));
        assert!(page.contains("PTP Clocks"));
        assert!(page.contains("SAP Sessions"));
        assert!(page.contains("count-badge-mdns"));
        assert!(page.contains("count-badge-ptp"));
        assert!(page.contains("count-badge-sap"));
        assert!(page.contains("Sweep Network Now"));
        assert!(page.contains("Graveyard (Died)"));
        // Each discovery tab has its graveyard section and matching body id
        for tab_body in [
            "graveyard-body-devices",
            "graveyard-body-visa",
            "graveyard-body-ips",
            "graveyard-body-macs",
            "graveyard-body-vendors",
            "graveyard-body-plugins",
            "graveyard-body-mdns",
            "graveyard-body-ptp",
            "graveyard-body-sap",
            "graveyard-body-ravenna",
            "graveyard-body-ping",
            "graveyard-body-serial",
            "graveyard-body-midi",
            "graveyard-body-nic",
            "graveyard-body-wifi",
            "graveyard-body-bluetooth",
            "graveyard-body-maps",
            "graveyard-body-dante",
        ] {
            assert!(
                page.contains(tab_body),
                "status.html is missing discovery tab graveyard {tab_body}"
            );
        }
        // Wi-Fi & Bluetooth Maps have their own menu item and CAD RF placement section.
        assert!(page.contains("Wi-Fi &amp; Bluetooth Maps"));
        assert!(page.contains("count-badge-maps"));
        assert!(page.contains("wifi-cad-heatmap-section"));
        // The instruments have a tab of their own, and the roster feeds it.
        assert!(page.contains("Discovered VISA"));
        assert!(page.contains("visa-table-body"));

        // ⚠️ DEFINED IS NOT WIRED. renderVisa() existed, was correct, and was
        //    never called from updateUI — so the VISA tab kept its empty-state
        //    markup while the badge beside it said 2. A renderer nothing calls
        //    is a blank tab that reads as "nothing found", which is the most
        //    expensive kind of wrong on a discovery page. Each of these must
        //    appear BOTH as a definition below and as a call here.
        for called in [
            "renderVisa();",
            "renderDevices();",
            "renderDeaths(data.deaths);",
            "applyAllSorts();",
        ] {
            assert!(
                page.contains(called),
                "status.html never calls {called} — that renderer is dead code and its tab is blank"
            );
        }
        // ⚠️ DEFINITIONS, NOT MENTIONS. This line was `contains("livenessCell")`
        //    and it passed while the function had been DELETED, because the
        //    three call sites still spell the name. A page whose renderers are
        //    gone throws on the first poll and draws nothing, which is exactly
        //    the failure a smoke test over a compiled-in template exists to
        //    catch. Every renderer the page calls is named here as `function
        //    <name>(`, so losing one is a failing test rather than a blank tab.
        for defined in [
            "function livenessCell(",
            "function renderPlugins(",
            "function renderDevices(",
            "function renderDeaths(",
            "function renderDeathRow(",
            "function renderSniffers(",
            "function renderMdnsTargets(",
            "function renderEvents(",
            "function updateUI(",
            "function fetchStatus(",
            "function switchTab(",
            "function escapeAttr(",
            "function escapeHtmlSafe(",
            "function renderVisa(",
            "function applySort(",
            "function renderDante(",
        ] {
            assert!(
                page.contains(defined),
                "status.html is missing the definition of {defined}"
            );
        }
        // The graveyard's button and the route it presses, held together: the
        // page is a string constant here, so a rename on one side is only
        // caught by naming both.
        // Dante has its tab, its badge and the route it could be read from.
        assert!(page.contains("count-badge-dante"));
        assert!(page.contains("dante-routing-body"));
        assert!(page.contains("dante-flows-body"));
        assert!(page.contains("function renderDanteFlows("));
        assert!(page.contains("resurrect-btn"));
        assert!(page.contains("/api/resurrect"));
    }
}
