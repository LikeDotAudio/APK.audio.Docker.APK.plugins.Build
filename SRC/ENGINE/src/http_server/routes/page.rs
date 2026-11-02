// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The dashboard page, compiled in, and its template smoke test.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

pub(in crate::http_server) const STATUS_HTML: &str = include_str!("../../status.html");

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
        Response::html(200, "OK", STATUS_HTML)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_html_template_contains_key_elements() {
        assert!(STATUS_HTML.contains("APK.audio"));
        assert!(STATUS_HTML.contains("Discovery Engine Status"));
        assert!(STATUS_HTML.contains("Discovered Devices (Found)"));
        assert!(STATUS_HTML.contains("What It Is Looking For"));
        assert!(STATUS_HTML.contains("Supervised Plugins"));
        // THREE LISTENER TABS, NOT ONE. They were a single "Wire Listeners
        // (mDNS / PTP / SAP)" tab whose name had to list its own contents;
        // each wire is its own question and now its own tab, with its own
        // count rather than their sum.
        assert!(STATUS_HTML.contains("mDNS Services"));
        assert!(STATUS_HTML.contains("PTP Clocks"));
        assert!(STATUS_HTML.contains("SAP Sessions"));
        assert!(STATUS_HTML.contains("count-badge-mdns"));
        assert!(STATUS_HTML.contains("count-badge-ptp"));
        assert!(STATUS_HTML.contains("count-badge-sap"));
        assert!(STATUS_HTML.contains("Sweep Network Now"));
        assert!(STATUS_HTML.contains("Graveyard (Died)"));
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
                STATUS_HTML.contains(tab_body),
                "status.html is missing discovery tab graveyard {tab_body}"
            );
        }
        // Wi-Fi & Bluetooth Maps have their own menu item and CAD RF placement section.
        assert!(STATUS_HTML.contains("Wi-Fi &amp; Bluetooth Maps"));
        assert!(STATUS_HTML.contains("count-badge-maps"));
        assert!(STATUS_HTML.contains("wifi-cad-heatmap-section"));
        // The instruments have a tab of their own, and the roster feeds it.
        assert!(STATUS_HTML.contains("Discovered VISA"));
        assert!(STATUS_HTML.contains("visa-table-body"));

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
                STATUS_HTML.contains(called),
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
                STATUS_HTML.contains(defined),
                "status.html is missing the definition of {defined}"
            );
        }
        // The graveyard's button and the route it presses, held together: the
        // page is a string constant here, so a rename on one side is only
        // caught by naming both.
        // Dante has its tab, its badge and the route it could be read from.
        assert!(STATUS_HTML.contains("count-badge-dante"));
        assert!(STATUS_HTML.contains("dante-routing-body"));
        assert!(STATUS_HTML.contains("dante-flows-body"));
        assert!(STATUS_HTML.contains("function renderDanteFlows("));
        assert!(STATUS_HTML.contains("resurrect-btn"));
        assert!(STATUS_HTML.contains("/api/resurrect"));
    }
}
