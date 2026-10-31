// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! HOW EACH PLUGIN IS RAISED, AS THE PLUGIN DECLARES IT (contracts/
//! DISCOVERY-LIFECYCLE.md, stage 2 "Excitement"; ROAD-3437 step 3A).
//!
//! Two sources, the second overriding the first:
//!
//! 1. THE COMPOSE LABELS, at start. Every plugin service carries
//!    `audio.apk.raise` (on-sighting | always-on | compose) and
//!    `audio.apk.serves` (comma list of protocol tokens), equal to its own
//!    config.ini `[token]` `raise`/`serves` (the `raise-labels` lane holds them
//!    together). The label gives the cold-start set — before any plugin has run
//!    — and the service → container mapping (`container_name`).
//! 2. THE PLUGIN'S OWN WORD, once it has run: the top-level `raise`/`serves` of
//!    its retained `APK.audio/System/Protocols/<token>/incoming/api`
//!    (`agent_bus::declares_of`). It names the config the plugin actually runs
//!    on, so it wins over the label.
//!
//! THE KEY IS THE COMPOSE SERVICE NAME (`milan`, `ptp`, …): it is what
//! `docker compose up -d <service>` takes, what `/api/status` rows are named
//! and what the engine excites. A plugin's bus token may differ (PLUGIN.MILAN
//! runs as `avb`); its `serves` names the token, so an api document or an
//! excite by token finds the service through `serves` (`Launcher::resolve`).
//!
//! The modes: `always-on` is raised by the tick from engine start and is never
//! orphaned or idle-reaped; `on-sighting` is raised by `excite` and unspun when
//! no live thing of its protocol remains; `compose` is not supervised at all.

use std::collections::BTreeMap;
use std::sync::RwLock;

use super::compose_labels::ServiceLabels;
use super::registry::Launcher;

pub(super) const RAISE_LABEL: &str = "audio.apk.raise";
pub(super) const SERVES_LABEL: &str = "audio.apk.serves";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Raise {
    OnSighting,
    AlwaysOn,
    Compose,
}

impl Raise {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "on-sighting" => Some(Self::OnSighting),
            "always-on" => Some(Self::AlwaysOn),
            "compose" => Some(Self::Compose),
            _ => None,
        }
    }
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::OnSighting => "on-sighting",
            Self::AlwaysOn => "always-on",
            Self::Compose => "compose",
        }
    }
    /// Does the engine raise and retire it? `compose` it leaves alone.
    pub(crate) fn supervised(self) -> bool {
        self != Self::Compose
    }
}

/// One plugin service's declaration.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Declaration {
    pub(super) service: String,
    pub(super) container_name: String,
    pub(super) raise: Raise,
    pub(super) serves: Vec<String>,
    /// Where `raise`/`serves` came from: "label", or "api" once overridden.
    pub(super) source: &'static str,
}

/// `a, B ,,c` → `["a","b","c"]`.
pub(super) fn token_list(s: &str) -> Vec<String> {
    s.split(',').map(|t| t.trim().to_ascii_lowercase()).filter(|t| !t.is_empty()).collect()
}

/// The declarations among `services`: each with a valid `audio.apk.raise` and
/// a `container_name`. `serves` defaults to the service name.
pub(super) fn from_labels(services: Vec<ServiceLabels>) -> BTreeMap<String, Declaration> {
    let mut out = BTreeMap::new();
    for s in services {
        let Some(raw) = s.labels.get(RAISE_LABEL) else { continue };
        let Some(raise) = Raise::parse(raw) else {
            eprintln!("⚠️  [LAUNCHER] service '{}': {RAISE_LABEL}={raw:?} is not on-sighting|always-on|compose — ignored", s.service);
            continue;
        };
        let Some(container_name) = s.container_name.clone() else {
            eprintln!("⚠️  [LAUNCHER] service '{}' declares {RAISE_LABEL} but no container_name — ignored", s.service);
            continue;
        };
        let mut serves = s.labels.get(SERVES_LABEL).map(|v| token_list(v)).unwrap_or_default();
        if serves.is_empty() {
            serves.push(s.service.to_ascii_lowercase());
        }
        out.insert(s.service.clone(), Declaration { service: s.service, container_name, raise, serves, source: "label" });
    }
    out
}

// ── THE ALWAYS-ON SET, FOR READERS WITHOUT THE LAUNCHER ─────────────────────
// `state/lifecycle/bury.rs` asks `crate::launcher::always_on_services()` with
// no launcher in hand (an always-on plugin is never orphaned). The production
// launcher (`Launcher::with_grave`) publishes its set here at start and on
// every api override; test launchers never publish, so tests read the
// fixture's set. Remove this the day `bury` is handed the set by its caller.
static PUBLISHED: RwLock<Option<Vec<String>>> = RwLock::new(None);

/// The service names kept raised by the tick.
pub(crate) fn always_on_services() -> Vec<String> {
    if let Some(v) = PUBLISHED.read().unwrap().clone() {
        return v;
    }
    #[cfg(test)]
    {
        super::test_support::fixture_always_on()
    }
    #[cfg(not(test))]
    {
        Vec::new()
    }
}

impl Launcher {
    /// The service an excite / kick / death names: the service itself, else the
    /// supervised service whose `serves` holds that token.
    pub(super) fn resolve(&self, name: &str) -> Option<String> {
        if self.plugins.contains_key(name) {
            return Some(name.to_string());
        }
        let lower = name.to_ascii_lowercase();
        self.declared
            .values()
            .find(|d| self.plugins.contains_key(&d.service) && d.serves.iter().any(|s| *s == lower))
            .map(|d| d.service.clone())
    }

    /// How `service` is raised; a target registered by hand is on-sighting.
    pub(super) fn raise_of(&self, service: &str) -> Raise {
        self.declared.get(service).map(|d| d.raise).unwrap_or(Raise::OnSighting)
    }

    /// The supervised services the tick keeps raised.
    pub fn always_on(&self) -> Vec<String> {
        self.declared
            .values()
            .filter(|d| d.raise == Raise::AlwaysOn && self.plugins.contains_key(&d.service))
            .map(|d| d.service.clone())
            .collect()
    }

    pub(super) fn publish_always_on(&self) {
        if self.publishes {
            *PUBLISHED.write().unwrap() = Some(self.always_on());
        }
    }

    /// A plugin's retained api document said how it is raised and what it
    /// serves: that overrides its label. `token` is the plugin's bus token; it
    /// finds the service by name or through the label's `serves`. An absent or
    /// invalid `raise` keeps the label's; an empty `serves` keeps the label's.
    /// A service that becomes supervised is registered; one that becomes
    /// `compose` is dropped from supervision, its container left as it is.
    /// Returns whether anything changed. A token no compose service declares
    /// is ignored: without a container name there is nothing to raise.
    pub fn declare_from_api(&mut self, token: &str, raise: Option<&str>, serves: &[String]) -> bool {
        let lower = token.to_ascii_lowercase();
        let Some(service) = self
            .declared
            .values()
            .find(|d| d.service.eq_ignore_ascii_case(token) || d.serves.iter().any(|s| *s == lower))
            .map(|d| d.service.clone())
        else {
            return false;
        };
        let decl = self.declared.get_mut(&service).expect("found above");
        let new_raise = raise.and_then(Raise::parse).unwrap_or(decl.raise);
        let new_serves: Vec<String> = serves.iter().map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
        let new_serves = if new_serves.is_empty() { decl.serves.clone() } else { new_serves };
        if new_raise == decl.raise && new_serves == decl.serves {
            return false;
        }
        println!(
            "📋 [LAUNCHER] '{service}' declares itself on the bus ({token}/incoming/api): raise {} → {}, serves [{}] → [{}]",
            decl.raise.as_str(),
            new_raise.as_str(),
            decl.serves.join(","),
            new_serves.join(",")
        );
        decl.raise = new_raise;
        decl.serves = new_serves;
        decl.source = "api";
        let container = decl.container_name.clone();
        match (new_raise.supervised(), self.plugins.contains_key(&service)) {
            (true, false) => self.register(&service, &container),
            (false, true) => {
                self.plugins.remove(&service);
            }
            _ => {}
        }
        self.publish_always_on();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::compose_labels::ServiceLabels;
    use super::super::test_support::{fake_launcher, FIXTURE};
    use super::*;

    fn svc(name: &str, container: Option<&str>, labels: &[(&str, &str)]) -> ServiceLabels {
        ServiceLabels {
            service: name.into(),
            container_name: container.map(String::from),
            labels: labels.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    #[test]
    fn labels_become_declarations_and_bad_ones_are_dropped() {
        let d = from_labels(vec![
            svc("milan", Some("Plugin-MILAN"), &[(RAISE_LABEL, "always-on"), (SERVES_LABEL, "AVB, milan ,")]),
            svc("dante", Some("Plugin-DANTE"), &[(RAISE_LABEL, "on-sighting")]),
            svc("bogus", Some("Plugin-BOGUS"), &[(RAISE_LABEL, "sometimes")]),
            svc("nameless", None, &[(RAISE_LABEL, "compose")]),
            svc("unlabelled", Some("Plugin-X"), &[("audio.apk.purpose", "x")]),
        ]);
        assert_eq!(d.keys().collect::<Vec<_>>(), vec!["dante", "milan"]);
        assert_eq!(d["milan"].raise, Raise::AlwaysOn);
        assert_eq!(d["milan"].serves, vec!["avb", "milan"]);
        assert_eq!(d["dante"].serves, vec!["dante"], "serves defaults to the service");
        assert_eq!(d["dante"].source, "label");
    }

    #[test]
    fn the_fixture_registers_exactly_the_supervised_services() {
        let (launcher, _docker) = fake_launcher(300, 60);
        for (service, container, raise, _) in FIXTURE {
            let r = Raise::parse(raise).unwrap();
            assert_eq!(launcher.plugins.contains_key(*service), r.supervised(), "{service}");
            if r.supervised() {
                assert_eq!(launcher.plugins[*service].container_name, *container);
            }
        }
        let mut always = launcher.always_on();
        always.sort();
        assert_eq!(always, vec!["milan", "osc", "ptp", "sap"]);
        let mut fixture = always_on_services();
        fixture.sort();
        assert_eq!(fixture, always, "tests read the fixture's set, never a stale published one");
    }

    #[test]
    fn a_token_that_differs_from_the_service_resolves_through_serves() {
        let (launcher, _docker) = fake_launcher(300, 60);
        assert_eq!(launcher.resolve("milan").as_deref(), Some("milan"));
        assert_eq!(launcher.resolve("avb").as_deref(), Some("milan"));
        assert_eq!(launcher.resolve("dnssd"), None, "compose: not supervised");
        assert_eq!(launcher.resolve("nothing"), None);
    }

    #[test]
    fn the_api_document_overrides_the_label() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        // MILAN's token is avb: found through its serves.
        assert!(launcher.declare_from_api("avb", Some("on-sighting"), &["avb".into()]));
        assert_eq!(launcher.raise_of("milan"), Raise::OnSighting);
        assert!(!launcher.always_on().contains(&"milan".to_string()));
        assert_eq!(launcher.declared["milan"].source, "api");
        // Saying the same again changes nothing.
        assert!(!launcher.declare_from_api("avb", Some("on-sighting"), &[]));
        // An invalid or absent raise keeps what was there; serves still moves.
        assert!(launcher.declare_from_api("dante", Some("whenever"), &["dante".into(), "aes67".into()]));
        assert_eq!(launcher.raise_of("dante"), Raise::OnSighting);
        assert_eq!(launcher.resolve("aes67").as_deref(), Some("dante"));
        // compose → supervised: registered with the label's container.
        assert!(!launcher.plugins.contains_key("dnssd"));
        assert!(launcher.declare_from_api("dnssd", Some("on-sighting"), &[]));
        assert_eq!(launcher.plugins["dnssd"].container_name, "Plugin-DNSSD");
        // supervised → compose: dropped, container untouched.
        launcher.on_traffic_seen("printers", "IPP printer seen");
        assert!(launcher.declare_from_api("printers", Some("compose"), &[]));
        assert!(!launcher.plugins.contains_key("printers"));
        assert!(launcher.on_traffic_seen("printers", "more IPP").is_none());
        assert!(docker.stopped().is_empty() && docker.executed().is_empty());
        // A token no compose service declares is ignored.
        assert!(!launcher.declare_from_api("trunk", Some("always-on"), &[]));
        assert!(!launcher.plugins.contains_key("trunk"));
    }
}
