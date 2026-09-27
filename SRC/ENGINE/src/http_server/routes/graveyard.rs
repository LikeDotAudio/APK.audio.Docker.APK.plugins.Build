// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Resurrecting graveyard rows, one or all, probing outside the lock.

use std::sync::Arc;

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

/// 💀 → 🫀 RESURRECT ONE GRAVEYARD ROW. The id travels in the body, or
/// as ?id= for a caller with no body to give. THE PROBE DECIDES: this
/// route asks state.resurrect(), which re-runs the liveness probe that
/// condemned the row and puts nothing back unless the host answers — so
/// the button cannot write fiction into the live maps. The answer says
/// which happened, and the page prints it beside the row.
/// `POST /api/resurrect`.
pub(in crate::http_server) fn resurrect(req: &Request, ctx: &Ctx) -> Response {
    let state = &ctx.state;
    let id = req.param("id");

    if id.is_empty() {
        let resp = serde_json::json!({
            "resurrected": false,
            "note": "No id was given, so nothing was probed.",
        });
        return Response::json(400, "Bad Request", resp.to_string());
    }

    // TARGET (locked, instant) → PROBE (unlocked, seconds) → APPLY
    // (locked, instant). The probe used to happen with the mutex held,
    // which stalled the sweep, the patrol and every other reader for as
    // long as one dead host took to not answer.
    let target = {
        let st = state.lock().unwrap();
        st.graveyard_probe_targets()
            .into_iter()
            .find(|(row_id, _, _)| row_id == &id)
    };
    let alive = match &target {
        Some((_, ip, protocol)) => super::probe(ip, protocol),
        None => false,
    };
    let outcome = {
        let mut st = state.lock().unwrap();
        st.resurrect_with(&id, alive)
    };
    // THE SWEEP IS KICKED OUTSIDE THE LOCK: it is what repopulates an
    // actively-probed device, and holding the state mutex while asking
    // for one is how a sweep thread and this handler deadlock.
    if outcome.sweep {
        let _ = ctx.trigger_tx.send(());
    }
    let code = if outcome.known { 200 } else { 404 };
    let text = if outcome.known { "OK" } else { "Not Found" };
    let body = serde_json::to_string(&outcome)
        .unwrap_or_else(|_| "{\"resurrected\": false}".to_string());
    Response::json(code, text, body)
}

/// 🫀 RESURRECT EVERY ROW AT ONCE. The graveyard fills with a dozen
/// chromecasts the moment a switch reboots, and pressing twelve buttons
/// to ask twelve questions is the page making a person do its work.
/// SAME RULE AS ONE ROW: each is PROBED, and only the ones that answer
/// come back. This is not "undo the graveyard", it is "ask all of them
/// again", and the summary says how many of each it was.
/// `POST /api/resurrect-all`.
pub(in crate::http_server) fn resurrect_all(_req: &Request, ctx: &Ctx) -> Response {
    let state = &ctx.state;
    let targets = {
        let st = state.lock().unwrap();
        st.graveyard_probe_targets()
    };
    // Probed OUTSIDE the lock and a few at a time: a graveyard of
    // twenty dead hosts is twenty timeouts, which serially is most of a
    // minute of the page waiting on a button.
    let verdicts = probe_many(&targets, 6);

    let mut resurrected = Vec::new();
    let mut still_dead = 0usize;
    let mut sweep_needed = false;
    {
        let mut st = state.lock().unwrap();
        for (id, alive) in verdicts {
            let outcome = st.resurrect_with(&id, alive);
            if outcome.resurrected {
                sweep_needed |= outcome.sweep;
                resurrected.push(outcome.label);
            } else if outcome.known {
                still_dead += 1;
            }
        }
    }
    if sweep_needed {
        let _ = ctx.trigger_tx.send(());
    }

    let note = if resurrected.is_empty() {
        format!(
            "Probed {} row(s); none answered, so the graveyard is unchanged.",
            still_dead
        )
    } else {
        format!(
            "{} came back: {}. {} still did not answer.",
            resurrected.len(),
            resurrected.join(", "),
            still_dead
        )
    };
    let resp = serde_json::json!({
        "resurrected": resurrected.len(),
        "still_dead": still_dead,
        "labels": resurrected,
        "note": note,
    });
    Response::ok_json(resp.to_string())
}

/// Probe a batch concurrently, `width` at a time, and return (id, alive).
///
/// BOUNDED, for the reason the GPIB bus walk is: a probe is a connection to
/// somebody else's equipment, and "all of them at once" is a different thing
/// from "quickly". Six is enough to hide the timeouts behind each other.
fn probe_many(targets: &[(String, String, String)], width: usize) -> Vec<(String, bool)> {
    use std::sync::Mutex as StdMutex;
    let next = Arc::new(StdMutex::new(0usize));
    let out = Arc::new(StdMutex::new(Vec::new()));
    let targets = Arc::new(targets.to_vec());
    let mut workers = Vec::new();
    for _ in 0..width.max(1) {
        let next = Arc::clone(&next);
        let out = Arc::clone(&out);
        let targets = Arc::clone(&targets);
        workers.push(std::thread::spawn(move || loop {
            let index = {
                let mut n = next.lock().unwrap_or_else(|e| e.into_inner());
                if *n >= targets.len() {
                    return;
                }
                let taken = *n;
                *n += 1;
                taken
            };
            let (id, ip, protocol) = &targets[index];
            let alive = super::probe(ip, protocol);
            out.lock().unwrap_or_else(|e| e.into_inner()).push((id.clone(), alive));
        }));
    }
    for worker in workers {
        let _ = worker.join();
    }
    let mut verdicts = Arc::try_unwrap(out)
        .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()))
        .unwrap_or_default();
    verdicts.sort();
    verdicts
}

#[cfg(test)]
mod tests {
    use crate::state::DiscoveryState;

    /// A probe decides a resurrection, so an id nobody has died under cannot
    /// come back — and says so rather than reporting a silent success.
    #[test]
    fn test_resurrect_unknown_id_is_refused() {
        let mut state = DiscoveryState::new(
            8100,
            "127.0.0.1".to_string(),
            1883,
            30,
            120,
            120,
            String::new(),
        );
        let outcome = state.resurrect("nothing-has-ever-been-called-this");
        assert!(!outcome.resurrected);
        assert!(!outcome.known);
        assert!(outcome.note.contains("graveyard"));
    }
}
