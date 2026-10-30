// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The catalogue of what the engine looks for, on every wire.

use crate::dante;
use crate::serial;
use crate::state::{
    ActiveCirclerTarget, BusSubscriptionTarget, DiscoveryState, MdnsTargetService, PassiveSnifferTarget,
    PortProbeTarget, SupervisedPluginTarget, WhatLookingFor,
};

impl DiscoveryState {
    pub fn get_what_looking_for(&self) -> WhatLookingFor {
        let mut subnets = Vec::new();
        for ip_str in &self.host_ips {
            let parts: Vec<&str> = ip_str.split('.').collect();
            if parts.len() == 4 {
                subnets.push(format!("{}.{}.{}.0/24", parts[0], parts[1], parts[2]));
            }
        }
        subnets.sort();
        subnets.dedup();
        if subnets.is_empty() {
            subnets.push("Dynamic local interface subnets (/24)".to_string());
        }

        WhatLookingFor {
            active_circler: ActiveCirclerTarget {
                interval_secs: self.circling_interval_secs,
                monitored_subnets: subnets,
                candidate_sources: vec![
                    "ARP Cache (/proc/net/arp)".to_string(),
                    "Multi-threaded /24 Subnet Sweeper".to_string(),
                    "Known Devices Inventory Cache".to_string(),
                ],
                probed_ports: vec![
                    PortProbeTarget {
                        port: 5025,
                        protocol: "SCPI / Raw Socket".to_string(),
                        probe_method: "*IDN?\\n query".to_string(),
                        description: "Standard SCPI instruments (Scopes, Generators, DMMs, Power Supplies)".to_string(),
                    },
                    PortProbeTarget {
                        port: 111,
                        protocol: "VXI-11 / Sun-RPC".to_string(),
                        probe_method: "TCP Port Mapper connect".to_string(),
                        description: "Network instrument controller / VXI-11 instrument interface".to_string(),
                    },
                    PortProbeTarget {
                        port: 80,
                        protocol: "HTTP / LXI".to_string(),
                        probe_method: "GET / HTTP/1.0 web title scrape".to_string(),
                        description: "LXI web server identification (Agilent/Keysight, Tektronix)".to_string(),
                    },
                ],
                instrument_families: vec![
                    "Oscilloscopes (DSO, MSO, TBS, SDS, TDS)".to_string(),
                    "Function / Arbitrary Waveform Generators (33220A, 33250A, 33500, AFG, DG)".to_string(),
                    "Digital Multimeters (34401A, 34461A, Keithley 2000, DMM)".to_string(),
                    "Bench Power Supplies (E3631A, DP800, SPD, PSU)".to_string(),
                    "LXI / GPIB Gateways (E5810, LAN-GPIB)".to_string(),
                ],
            },
            passive_sniffers: vec![
                PassiveSnifferTarget {
                    protocol: "ptp".to_string(),
                    name: "PTP (IEEE 1588 / AES67 / SMPTE 2059 / Milan)".to_string(),
                    ports: vec![319, 320],
                    multicast_groups: vec![
                        "224.0.1.129 (Primary IEEE 1588 / AES67)".to_string(),
                        "224.0.0.107 (802.1AS / Milan gPTP)".to_string(),
                        "224.0.1.130-132 (PTP v1 Alt Groups)".to_string(),
                    ],
                    description: "Sniffing master clock identities, domain numbers, announce & sync packets".to_string(),
                },
                PassiveSnifferTarget {
                    protocol: "sap".to_string(),
                    name: "SAP (Session Announcement Protocol / AES67 / Ravenna)".to_string(),
                    ports: vec![9875],
                    multicast_groups: vec![
                        "224.2.127.254 (SAP Global Group)".to_string(),
                        "239.255.255.255 (SAP Local / Org Group)".to_string(),
                    ],
                    description: "Parsing SDP session announcements, multicast RTP stream origins".to_string(),
                },
                PassiveSnifferTarget {
                    protocol: "mdns".to_string(),
                    name: "mDNS / DNS-SD (RFC 6762 / 6763 Zero-Configuration)".to_string(),
                    ports: vec![5353],
                    multicast_groups: vec!["224.0.0.251 (mDNS Multicast)".to_string()],
                    description: "Continuous passive listening for audio, media, printer & protocol service announcements".to_string(),
                },
                PassiveSnifferTarget {
                    protocol: serial::SERVICE.to_string(),
                    name: "Serial / USB (this machine's own bus, via sysfs)".to_string(),
                    ports: vec![],
                    multicast_groups: vec![],
                    description: "Every USB device and every real serial port (ttyUSB, ttyACM, onboard UARTs) read from /sys every few seconds — hotplug and unplug, never opening a port".to_string(),
                },
            ],
            mdns_registered_services: vec![
                MdnsTargetService {
                    service_type: "_airplay._tcp".to_string(),
                    plugin_token: "appletv".to_string(),
                    description: "Apple AirPlay Audio/Video receivers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_raop._tcp".to_string(),
                    plugin_token: "appletv".to_string(),
                    description: "Remote Audio Output Protocol (AirPlay Audio)".to_string(),
                },
                MdnsTargetService {
                    service_type: "_googlecast._tcp".to_string(),
                    plugin_token: "chromecast".to_string(),
                    description: "Google Cast receivers & speakers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_netaudio-arc._sub._audinate._udp".to_string(),
                    plugin_token: "dante".to_string(),
                    description: "Audinate Dante NetAudio channels & ARC".to_string(),
                },
                MdnsTargetService {
                    service_type: "_audinate._udp".to_string(),
                    plugin_token: "dante".to_string(),
                    description: "Audinate Dante primary discovery".to_string(),
                },
                MdnsTargetService {
                    service_type: "_ravenna._tcp".to_string(),
                    plugin_token: "ravenna".to_string(),
                    description: "ALC NetworX Ravenna broadcast audio nodes".to_string(),
                },
                MdnsTargetService {
                    service_type: "_nmos-node._tcp".to_string(),
                    plugin_token: "nmos".to_string(),
                    description: "AMWA IS-04 NMOS Network Nodes".to_string(),
                },
                MdnsTargetService {
                    service_type: "_nmos-register._tcp".to_string(),
                    plugin_token: "nmos".to_string(),
                    description: "AMWA IS-04 NMOS Registration Registries".to_string(),
                },
                MdnsTargetService {
                    service_type: "_oca._tcp".to_string(),
                    plugin_token: "aes70".to_string(),
                    description: "AES70 Open Control Architecture devices".to_string(),
                },
                MdnsTargetService {
                    service_type: "_ipp._tcp".to_string(),
                    plugin_token: "printers".to_string(),
                    description: "Internet Printing Protocol (IPP) Network Printers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_printer._tcp".to_string(),
                    plugin_token: "printers".to_string(),
                    description: "Line Printer Remote / Network Printers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_apple-midi._udp".to_string(),
                    plugin_token: "midi".to_string(),
                    description: "Apple RTP-MIDI Network MIDI sessions".to_string(),
                },
                MdnsTargetService {
                    service_type: "_ndi._tcp".to_string(),
                    plugin_token: "ndi".to_string(),
                    description: "NewTek Network Device Interface Video/Audio sources".to_string(),
                },
            ],
            supervised_plugins: vec![
                SupervisedPluginTarget {
                    service_name: "ptp".to_string(),
                    container_name: "Plugin-PTP".to_string(),
                    trigger: "PTP UDP 319/320 clock traffic on LAN".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "sap".to_string(),
                    container_name: "Plugin-SAP".to_string(),
                    trigger: "SAP UDP 9875 session announcement seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "dante".to_string(),
                    container_name: "Plugin-DANTE".to_string(),
                    trigger: "mDNS _netaudio-arc / _audinate seen; kept serving while the Dante controller reports live devices on the bus".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "ravenna".to_string(),
                    container_name: "Plugin-RAVENNA".to_string(),
                    trigger: "mDNS _ravenna seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "nmos".to_string(),
                    container_name: "Plugin-NMOS".to_string(),
                    trigger: "mDNS _nmos-node / _nmos-register seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "aes70".to_string(),
                    container_name: "Plugin-AES70".to_string(),
                    trigger: "mDNS _oca seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "appletv".to_string(),
                    container_name: "Plugin-APPLETV".to_string(),
                    trigger: "mDNS _airplay / _raop seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "chromecast".to_string(),
                    container_name: "Plugin-CHROMECAST".to_string(),
                    trigger: "mDNS _googlecast seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "printers".to_string(),
                    container_name: "Plugin-PRINTERS".to_string(),
                    trigger: "mDNS _ipp / _printer seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "midi".to_string(),
                    container_name: "Plugin-MIDI".to_string(),
                    trigger: "mDNS _apple-midi seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "osc".to_string(),
                    container_name: "Plugin-OSC".to_string(),
                    trigger: "Always on: a UDP listener cannot hear the packet that would raise it (APK_ALWAYS_ON_PLUGINS)".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "playstation".to_string(),
                    container_name: "Plugin-PLAYSTATION".to_string(),
                    trigger: "mDNS / UDP discovery of PlayStation console".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "milan".to_string(),
                    container_name: "Plugin-MILAN".to_string(),
                    trigger: "Always on: AVDECC is Layer 2, so only apk-milan itself can hear the entity that would raise it (APK_ALWAYS_ON_PLUGINS)".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: serial::SERVICE.to_string(),
                    container_name: "Plugin-SERIAL_COM".to_string(),
                    trigger: "A real serial port present on this machine (USB adapter, CDC-ACM or onboard UART); executed when the last one is unplugged".to_string(),
                },
            ],
            bus_subscriptions: vec![
                BusSubscriptionTarget {
                    topic: dante::SNAPSHOT_FILTER.to_string(),
                    retained: true,
                    source: "Dante controller (apkaudio-dante, Plugin-DANTE)".to_string(),
                    description: "One JSON Device per Dante device the controller has interrogated: identity, channel counts, sample rate, clock role, subscriptions, flows. Zero-length = retired; online:false = it left. Its flows (reported, plus receive flows inferred from subscriptions) are republished by the engine at APK.audio/Discovery/dante/_flow/{device}/{tx|rx}-{id} and summarised at APK.audio/Discovery/dante/_flows".to_string(),
                },
                BusSubscriptionTarget {
                    topic: dante::ROUTING_TOPIC.to_string(),
                    retained: true,
                    source: "Dante controller (apkaudio-dante, Plugin-DANTE)".to_string(),
                    description: "The whole Dante routing matrix: every rx channel and the tx channel@device it subscribes to, with status".to_string(),
                },
                BusSubscriptionTarget {
                    topic: dante::EVENT_TOPIC.to_string(),
                    retained: false,
                    source: "Dante controller (apkaudio-dante, Plugin-DANTE)".to_string(),
                    description: "One event per controller hook (device appeared/left/renamed, subscription changed, command completed, control error)".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::midi_bus::SUBSCRIPTIONS[0].to_string(),
                    retained: true,
                    source: "MIDI bridge (apk-midi, Plugin-MIDI)".to_string(),
                    description: "One retained name/type/presence_topic per ALSA sequencer port the bridge attached, at {Input|Output}/Dev{n}; an empty name retracts the port".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::midi_bus::SUBSCRIPTIONS[1].to_string(),
                    retained: true,
                    source: "MIDI bridge (apk-midi, Plugin-MIDI)".to_string(),
                    description: "One presence document per MIDI port name (lastOnline / lastOffline / lastDiscovered); outlives the port, so a departed port is still listed".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::ravenna_bus::SUBSCRIPTIONS[0].to_string(),
                    retained: false,
                    source: "RAVENNA browser (apk-ravenna, Plugin-RAVENNA)".to_string(),
                    description: "One field per topic per stream at {host}/{stream}/{key} (format, destination, rtp_port, ptime_ms, clock_domain, refclk, …), from each stream's SDP; unretained and restated every 30s, so a stream unsaid for 90s is gone".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::ravenna_bus::SUBSCRIPTIONS[1].to_string(),
                    retained: true,
                    source: "RAVENNA browser (apk-ravenna, Plugin-RAVENNA)".to_string(),
                    description: "One presence document per RAVENNA device (lastOnline / lastOffline / lastDiscovered)".to_string(),
                },
            ],
        }
    }
}
