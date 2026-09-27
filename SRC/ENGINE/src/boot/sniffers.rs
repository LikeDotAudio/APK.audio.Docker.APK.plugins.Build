// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 2–4. The three wire sniffers (PTP, SAP, mDNS), each with a bridge thread
//! that wraps what it hears into a `DiscoveryMsg`.

use crate::{mdns, ptp, sap, DiscoveryMsg};
use std::sync::mpsc::{channel, Receiver, Sender};

/// One named thread: every message on `sub_rx`, wrapped, onto `tx`.
fn bridge<T: Send + 'static>(
    name: &str,
    expect: &str,
    sub_rx: Receiver<T>,
    tx: Sender<DiscoveryMsg>,
    wrap: fn(T) -> DiscoveryMsg,
) {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            while let Ok(msg) = sub_rx.recv() {
                let _ = tx.send(wrap(msg));
            }
        })
        .expect(expect);
}

pub(crate) fn start(tx: &Sender<DiscoveryMsg>) {
    // 2. Start PTP sniffer
    let ptp_tx = tx.clone();
    let (ptp_sub_tx, ptp_sub_rx) = channel();
    ptp::start_sniffing(ptp_sub_tx);
    bridge("ptp-bridge", "spawn ptp bridge", ptp_sub_rx, ptp_tx, DiscoveryMsg::Ptp);

    // 3. Start SAP sniffer
    let sap_tx = tx.clone();
    let (sap_sub_tx, sap_sub_rx) = channel();
    sap::start_sniffing(sap_sub_tx);
    bridge("sap-bridge", "spawn sap bridge", sap_sub_rx, sap_tx, DiscoveryMsg::Sap);

    // 4. Start mDNS sniffer
    let mdns_tx = tx.clone();
    let (mdns_sub_tx, mdns_sub_rx) = channel();
    mdns::start_sniffing(mdns_sub_tx);
    bridge("mdns-bridge", "spawn mdns bridge", mdns_sub_rx, mdns_tx, DiscoveryMsg::Mdns);
}
