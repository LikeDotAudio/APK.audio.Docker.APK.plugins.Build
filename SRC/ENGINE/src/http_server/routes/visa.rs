// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Refreshing one VISA instrument: by an `*IDN?` probe from here, or by
//! asking the VISA agent on the bus.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

/// The bus, for the one thing this server says on it: the VISA agent's
/// one-instrument refresh (see `/api/visa/refresh`). Set once by `main`; a server without it
/// answers that request 503 rather than pretending it was passed on.
static BUS: std::sync::OnceLock<rumqttc::Client> = std::sync::OnceLock::new();

pub fn set_bus(client: rumqttc::Client) {
    let _ = BUS.set(client);
}

/// The VISA agent's one-instrument refresh; the payload is the resource.
/// NOT `…/Device/Rescan`: that is a clean-slate pass, and every instrument
/// the agent had published read Offline until it ended — over a minute of
/// four meters showing Offline per click.
static VISA_REFRESH_TOPIC: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| crate::bus_topics::protocol_path("visa", &["Device", "Refresh"]));

/// ── REFRESH ONE INSTRUMENT, NOW. The Discovered VISA tab's per-row button.
///
/// An instrument this engine probes itself (LAN, GPIB behind a gateway)
/// is asked `*IDN?` here and now — the same call, under the same per-host
/// lock, a pass would make — and only an answer that passes
/// `identity_matches` refreshes the row. A different instrument or no
/// answer is REPORTED, not acted on: the pass owns reconciling a record,
/// and one missed answer on a busy GPIB bus is not an absence.
///
/// A serial instrument is the VISA agent's: this engine never opens its
/// port (see state/wires/visa_serial.rs), so the request goes to the agent on the bus
/// and the row updates when the agent restates it — that one row, not a
/// rescan: a rescan demotes every instrument until the pass ends.
/// `POST /api/visa/refresh`.
pub(in crate::http_server) fn refresh(req: &Request, ctx: &Ctx) -> Response {
    let state = &ctx.state;
    let id = req.param("id");
    let (probed, serial) = {
        let st = state.lock().unwrap();
        (
            st.devices.get(&id).cloned(),
            st.serial_instruments.values().find(|d| d.id == id).cloned(),
        )
    };
    let (code, reason, resp) = match (probed, serial) {
        (Some(dev), _) => {
            let info = crate::scanner::probe_resource_identity(&dev.ip, dev.port, &dev.resource);
            let arp = crate::net_utils::read_arp_macs();
            let mac_now = arp.get(&dev.ip).map(String::as_str);
            match info {
                Some(info) if crate::scanner::identity_matches(&dev, &info, mac_now) => {
                    let now = crate::state::now_secs();
                    let mut st = state.lock().unwrap();
                    if let Some(d) = st.devices.get_mut(&id) {
                        d.is_online = true;
                        d.status = "identified".to_string();
                        d.last_seen = now;
                        d.identified_at = now;
                        if let Some(mac) = mac_now {
                            d.mac = mac.to_string();
                        }
                    }
                    (200, "OK", serde_json::json!({
                        "refreshed": true, "result": "itself", "raw_idn": info.raw_idn,
                        "note": format!("{} {} answered as itself", info.make, info.model),
                    }))
                }
                Some(info) => (200, "OK", serde_json::json!({
                    "refreshed": false, "result": "other", "raw_idn": info.raw_idn,
                    "note": format!("{} {} answered at {} instead — the next pass reconciles it",
                                    info.make, info.model, dev.resource),
                })),
                None => (200, "OK", serde_json::json!({
                    "refreshed": false, "result": "silent",
                    "note": format!("no *IDN? answer from {} — left as it was; the next pass decides",
                                    dev.resource),
                })),
            }
        }
        (None, Some(dev)) => match BUS.get() {
            Some(bus) => match bus.try_publish(VISA_REFRESH_TOPIC.as_str(), rumqttc::QoS::AtLeastOnce, false, dev.resource.clone()) {
                Ok(()) => (202, "Accepted", serde_json::json!({
                    "refreshed": false, "result": "requested",
                    "note": format!("asked the VISA agent to ask {} again — the row updates when it answers",
                                    dev.resource),
                })),
                Err(e) => (503, "Service Unavailable", serde_json::json!({
                    "refreshed": false, "result": "bus", "note": format!("could not publish the rescan: {e}"),
                })),
            },
            None => (503, "Service Unavailable", serde_json::json!({
                "refreshed": false, "result": "bus", "note": "this engine has no bus connection to ask the VISA agent on",
            })),
        },
        (None, None) => (404, "Not Found", serde_json::json!({
            "refreshed": false, "result": "unknown", "note": format!("no instrument with id '{id}'"),
        })),
    };
    Response::json(code, reason, resp.to_string())
}
