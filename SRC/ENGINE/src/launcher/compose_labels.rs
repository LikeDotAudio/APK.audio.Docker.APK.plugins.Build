// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! THE COMPOSE FILES, READ FOR THEIR LABELS. The launch table is what the
//! plugin stacks declare (ROAD-3437 step 3A): each service that carries
//! `audio.apk.raise` is a plugin the engine knows how to raise. This reads the
//! engine's compose file and every file it `include:`s, and returns each
//! service's name, `container_name` and labels — nothing else.
//!
//! NOT A YAML PARSER, ON PURPOSE: the engine has no YAML crate and its image
//! builds `--locked`. Compose files here are block-style (two-space indents,
//! `labels:` as a map or a `- key=value` list), and this reads exactly that.
//! A file it cannot read contributes nothing and says so; the `raise-labels`
//! lane (.apk.scripts/check_raise_labels.py) reads the same files with a real
//! YAML parser and holds them to each plugin's config.ini.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// One service as its compose file states it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct ServiceLabels {
    pub(super) service: String,
    pub(super) container_name: Option<String>,
    pub(super) labels: BTreeMap<String, String>,
}

/// What one compose file says: the files it includes and its services.
#[derive(Debug, Default, PartialEq)]
pub(super) struct ComposeFile {
    pub(super) includes: Vec<String>,
    pub(super) services: Vec<ServiceLabels>,
}

/// `foo # comment` → `foo`; a `#` inside quotes is kept.
fn strip_comment(line: &str) -> &str {
    let (mut single, mut double, mut prev_space) = (false, false, true);
    for (i, c) in line.char_indices() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '#' if !single && !double && prev_space => return &line[..i],
            _ => {}
        }
        prev_space = c.is_whitespace();
    }
    line
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let quoted = s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')));
    if quoted { s[1..s.len() - 1].to_string() } else { s.to_string() }
}

/// `key: value` → (key, value), the key unquoted, the value raw.
fn key_value(s: &str) -> Option<(String, &str)> {
    let (k, v) = s.split_once(':')?;
    Some((unquote(k), v.trim()))
}

#[derive(PartialEq)]
enum Section {
    Include,
    Services,
    Other,
}

/// Read one compose file's text.
pub(super) fn parse(text: &str) -> ComposeFile {
    let mut out = ComposeFile::default();
    let mut section = Section::Other;
    let mut svc_indent: Option<usize> = None;
    let mut prop_indent: Option<usize> = None;
    let mut in_labels = false;

    for raw in text.lines() {
        let line = strip_comment(raw).trim_end();
        let body = line.trim_start();
        if body.is_empty() {
            continue;
        }
        let indent = line.len() - body.len();

        if indent == 0 {
            let key = key_value(body).map(|(k, _)| k).unwrap_or_default();
            section = match key.as_str() {
                "include" => Section::Include,
                "services" => Section::Services,
                _ => Section::Other,
            };
            svc_indent = None;
            prop_indent = None;
            in_labels = false;
            continue;
        }

        match section {
            Section::Include => {
                let item = body.strip_prefix("- ").unwrap_or(body).trim();
                match key_value(item) {
                    Some((k, v)) if k == "path" && !v.is_empty() => out.includes.push(unquote(v)),
                    Some(_) => {}
                    None if body.starts_with("- ") => out.includes.push(unquote(item)),
                    None => {}
                }
            }
            Section::Services => {
                let si = *svc_indent.get_or_insert(indent);
                if indent < si {
                    continue;
                }
                if indent == si {
                    if let Some((name, rest)) = key_value(body) {
                        if rest.is_empty() {
                            out.services.push(ServiceLabels { service: name, ..Default::default() });
                        }
                    }
                    prop_indent = None;
                    in_labels = false;
                    continue;
                }
                let Some(svc) = out.services.last_mut() else { continue };
                let pi = *prop_indent.get_or_insert(indent);
                if indent == pi {
                    in_labels = false;
                    if let Some((k, v)) = key_value(body) {
                        match k.as_str() {
                            "container_name" => svc.container_name = Some(unquote(v)),
                            "labels" if v.is_empty() => in_labels = true,
                            _ => {}
                        }
                    }
                } else if in_labels && indent > pi {
                    if let Some(item) = body.strip_prefix("- ") {
                        let item = unquote(item);
                        if let Some((k, v)) = item.split_once('=') {
                            svc.labels.insert(k.trim().to_string(), v.trim().to_string());
                        }
                    } else if let Some((k, v)) = key_value(body) {
                        svc.labels.insert(k, unquote(v));
                    }
                }
            }
            Section::Other => {}
        }
    }
    out
}

/// Every service in `root` and in every file it includes, depth first, each
/// file read once. A missing or unreadable file is said and skipped.
pub(super) fn read_tree(root: &Path) -> Vec<ServiceLabels> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    walk(root, &mut seen, &mut out, 0);
    out
}

fn walk(path: &Path, seen: &mut BTreeSet<PathBuf>, out: &mut Vec<ServiceLabels>, depth: usize) {
    let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if depth > 4 || !seen.insert(key) {
        return;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("⚠️  [LAUNCHER] cannot read compose file {}: {e}", path.display());
            return;
        }
    };
    let file = parse(&text);
    out.extend(file.services);
    let dir = path.parent().unwrap_or(Path::new("."));
    for inc in file.includes {
        walk(&dir.join(inc), seen, out, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUGIN: &str = r#"# PLUGIN.MILAN — a header comment
name: apk-audio
x-apk-plugin: true
include:
  - path: "../../../DISCOVERY.Engine/Docker/plugin-volumes.yml"

services:
  milan:
    extends:
      file: "../../../DISCOVERY.Engine/Docker/plugin-base.yml"
      service: plugin-host
    container_name: Plugin-MILAN
    # a comment inside the service
    labels:
      audio.apk.purpose: "AVB # not a comment"
      audio.apk.raise: "always-on"   # a trailing comment
      audio.apk.serves: avb
    command: ["apk-milan"]
    profiles: [l2]
  sidecar:
    container_name: 'Plugin-SIDE'
    labels:
      - "audio.apk.raise=compose"
      - audio.apk.serves=side
    environment:
      FOO: bar
"#;

    #[test]
    fn a_plugin_file_yields_its_services_container_names_and_labels() {
        let f = parse(PLUGIN);
        assert_eq!(f.includes, vec!["../../../DISCOVERY.Engine/Docker/plugin-volumes.yml"]);
        assert_eq!(f.services.len(), 2);
        let m = &f.services[0];
        assert_eq!(m.service, "milan");
        assert_eq!(m.container_name.as_deref(), Some("Plugin-MILAN"));
        assert_eq!(m.labels["audio.apk.raise"], "always-on");
        assert_eq!(m.labels["audio.apk.serves"], "avb");
        assert_eq!(m.labels["audio.apk.purpose"], "AVB # not a comment");
        assert!(!m.labels.contains_key("file"), "extends: is not labels:");
        let s = &f.services[1];
        assert_eq!(s.container_name.as_deref(), Some("Plugin-SIDE"));
        assert_eq!(s.labels["audio.apk.raise"], "compose", "the list form is read too");
        assert_eq!(s.labels["audio.apk.serves"], "side");
        assert!(!s.labels.contains_key("FOO"), "environment: is not labels:");
    }

    #[test]
    fn includes_are_followed_relative_to_the_including_file_and_read_once() {
        let dir = std::env::temp_dir().join(format!("apk-compose-labels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("eng/Docker")).unwrap();
        std::fs::create_dir_all(dir.join("PLUGIN.MILAN/Docker")).unwrap();
        std::fs::write(
            dir.join("eng/Docker/docker-compose.yml"),
            "include:\n  - path: \"../../PLUGIN.MILAN/Docker/docker-compose.yml\"\n  - path: \"../../PLUGIN.MILAN/Docker/docker-compose.yml\"\n  - path: missing.yml\nservices:\n  engine:\n    container_name: APK-Discovery-Engine\n",
        )
        .unwrap();
        std::fs::write(dir.join("PLUGIN.MILAN/Docker/docker-compose.yml"), PLUGIN).unwrap();
        let all = read_tree(&dir.join("eng/Docker/docker-compose.yml"));
        let names: Vec<_> = all.iter().map(|s| s.service.as_str()).collect();
        assert_eq!(names, vec!["engine", "milan", "sidecar"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_root_reads_as_nothing() {
        assert!(read_tree(Path::new("/nonexistent/docker-compose.yml")).is_empty());
    }
}
