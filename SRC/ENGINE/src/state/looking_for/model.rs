// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The types of the "what the engine looks for" catalogue.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortProbeTarget {
    pub port: u16,
    pub protocol: String,
    pub probe_method: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveCirclerTarget {
    pub interval_secs: u64,
    pub monitored_subnets: Vec<String>,
    pub candidate_sources: Vec<String>,
    pub probed_ports: Vec<PortProbeTarget>,
    pub instrument_families: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PassiveSnifferTarget {
    pub protocol: String,
    pub name: String,
    pub ports: Vec<u16>,
    pub multicast_groups: Vec<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdnsTargetService {
    pub service_type: String,
    pub plugin_token: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupervisedPluginTarget {
    pub service_name: String,
    pub container_name: String,
    pub trigger: String,
}

/// A topic the engine SUBSCRIBES to — the fifth "wire", where a plugin that
/// talks to devices tells the engine what it found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BusSubscriptionTarget {
    pub topic: String,
    pub retained: bool,
    /// Who publishes it.
    pub source: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatLookingFor {
    pub active_circler: ActiveCirclerTarget,
    pub passive_sniffers: Vec<PassiveSnifferTarget>,
    pub mdns_registered_services: Vec<MdnsTargetService>,
    pub supervised_plugins: Vec<SupervisedPluginTarget>,
    /// What the engine reads back off the bus. Today: the Dante controller.
    pub bus_subscriptions: Vec<BusSubscriptionTarget>,
}
