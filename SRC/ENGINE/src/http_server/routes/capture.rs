// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Capture points, discovered from the bus (capture.rs): the view, and a
//! check of one point from the engine.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

/// CAPTURE POINTS, DISCOVERED FROM THE BUS (capture.rs). Every
/// category, device and point is whatever the plugins' topic trees say
/// right now; `?category=protocol/type` narrows it. `GET /api/capture-points`.
pub(in crate::http_server) fn view(req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        let mut v = st.capture_view();
        if let Some(cat) = req.query_value("category").filter(|c| !c.is_empty()) {
            let key = |p: &str, t: &str| if t.is_empty() { p.to_string() } else { format!("{p}/{t}") };
            v.points.retain(|p| key(&p.protocol, &p.r#type) == cat);
            v.devices.retain(|d| key(&d.protocol, &d.r#type) == cat);
        }
        serde_json::json!({
            "by": "apk-discovery-engine",
            "generated_at": crate::state::now_secs(),
            "topics": v.topics,
            "categories": v.categories,
            "devices": v.devices,
            "points": v.points,
        })
        .to_string()
    };
    Response::ok_json(json_data)
}

/// CHECK ONE POINT NOW: probe its address from the engine and keep the
/// answer until the bus says something newer. Body or query: `id`.
/// `POST /api/capture-points/verify`.
pub(in crate::http_server) fn verify(req: &Request, ctx: &Ctx) -> Response {
    let state = &ctx.state;
    let id = req.param("id");
    let point = state.lock().unwrap().capture_view().points.into_iter().find(|p| p.id == id);
    let (code, text, resp) = match point {
        None => (404, "Not Found", serde_json::json!({"error": "no such capture point", "id": id})),
        Some(p) => match p.address.clone() {
            None => (409, "Conflict", serde_json::json!({"error": "this point has no address to check", "id": id, "point": p})),
            Some(ip) => {
                let alive = super::probe(&ip, &p.protocol);
                let now = crate::state::now_secs();
                let how = format!("{ip} {} a check from the engine", if alive { "answered" } else { "did not answer" });
                state.lock().unwrap().capture_checks.insert(id.clone(), (alive, now, how));
                let point = state.lock().unwrap().capture_view().points.into_iter().find(|q| q.id == id);
                (200, "OK", serde_json::json!({"id": id, "alive": alive, "point": point}))
            }
        },
    };
    Response::json(code, text, resp.to_string())
}
