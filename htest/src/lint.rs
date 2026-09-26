/// Static lint over the harmony-examples pipeline set.
///
/// Reads `pipelines.json` and every `pipelines/<id>/test.toml`, collects each
/// example's host-facing port bindings, and reports:
///
///   * `DuplicatePort` — same host port bound by two different examples. Fails
///     the lint (caller returns non-zero exit).
///   * `PortOutsideBlock` — an example has a `port_block` in `pipelines.json`
///     but binds a host port outside it. Warning; does not fail the lint.
///   * `NoPortBlock` — an example has no `port_block` entry at all. Warning;
///     does not fail the lint.
///
/// The lint does not run any pipeline. It reads config only. It also does not
/// read individual Harmony config files today — Harmony's own listener ports
/// are inferred through the `test.toml` readiness probes (which target them),
/// not by parsing `harmony-config.toml`. This is a known limitation; a probe
/// that targets 127.0.0.1:<port> is treated as evidence the example binds
/// that port on the host.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::config::{ReadinessProbe, TestConfig};

/// Optional port-block metadata for an example in `pipelines.json`.
///
/// Absent → the example has no declared block (produces a `NoPortBlock`
/// warning). Present → every host port the example binds must fall inside
/// `[start, end]` inclusive; anything outside becomes `PortOutsideBlock`.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
pub struct PortBlock {
    pub start: u16,
    pub end: u16,
}

impl PortBlock {
    pub fn contains(&self, port: u16) -> bool {
        port >= self.start && port <= self.end
    }
}

/// Lint input for one example.
///
/// Kept small on purpose: the lint only needs the id, the parsed test config
/// (already validated by htest's own deserialiser), and the optional block.
pub struct ExampleInput {
    pub id: String,
    pub config: TestConfig,
    pub port_block: Option<PortBlock>,
}

/// One lint finding. `example_id` is the canonical id for stable output.
#[derive(Debug, PartialEq, Eq)]
pub enum Finding {
    /// The same host port is bound by two different examples. Sorted alphabetically.
    DuplicatePort {
        port: u16,
        example_a: String,
        example_b: String,
    },
    /// The example declares a port_block but binds a port outside it.
    PortOutsideBlock {
        example_id: String,
        port: u16,
        block: PortBlock,
    },
    /// The example has no port_block metadata in pipelines.json.
    NoPortBlock { example_id: String },
}

impl Finding {
    /// Ordering key so batch output is deterministic.
    fn sort_key(&self) -> (u8, String, u16) {
        // Errors (kind 0) sort before warnings (kind 1, 2), then by id, then by port.
        match self {
            Finding::DuplicatePort { port, example_a, .. } => (0, example_a.clone(), *port),
            Finding::PortOutsideBlock { example_id, port, .. } => {
                (1, example_id.clone(), *port)
            }
            Finding::NoPortBlock { example_id } => (2, example_id.clone(), 0),
        }
    }

    /// True when this finding should fail the lint (exit code 1).
    pub fn is_error(&self) -> bool {
        matches!(self, Finding::DuplicatePort { .. })
    }
}

/// Parse a Docker port mapping and return the host-side port.
///
/// Supported forms:
///   * "8080"                    → 8080  (Docker assigns container side)
///   * "8080:80"                 → 8080
///   * "127.0.0.1:8080:80"       → 8080  (host IP prefix)
///   * "8080-8090:80-90"         → 8080  (first of range)
///
/// Anything unparseable returns None; the caller keeps going.
fn parse_docker_host_port(spec: &str) -> Option<u16> {
    // Trim protocol suffix ("/tcp", "/udp") if present.
    let core = spec.split('/').next()?;
    let parts: Vec<&str> = core.split(':').collect();
    let host_part = match parts.len() {
        1 => parts[0],           // "8080"
        2 => parts[0],           // "8080:80"
        3 => parts[1],           // "127.0.0.1:8080:80"
        _ => return None,
    };
    // If it's a range like "8080-8090", take the first end.
    let first = host_part.split('-').next()?;
    first.parse().ok()
}

/// Extract a port from a readiness probe address.
///
/// Same logic as `runner::extract_port` but duplicated so the lint module has
/// no dependency on the runner. HTTP inferred defaults (80/443) are ignored
/// here — the lint only cares about explicitly bound host ports.
fn probe_host_port(probe: &ReadinessProbe) -> Option<u16> {
    if let Some(url) = &probe.http {
        return url_explicit_port(url);
    }
    if let Some(addr) = &probe.tcp {
        let s = if let Some(rest) = addr.strip_prefix(':') {
            return rest.parse().ok();
        } else {
            addr.as_str()
        };
        // Strip any "host:" prefix and take the port.
        return s.rsplit_once(':').and_then(|(_, p)| p.parse().ok());
    }
    None
}

fn url_explicit_port(url: &str) -> Option<u16> {
    let after_scheme = url.splitn(3, '/').nth(2)?;
    let host_port = after_scheme.split('/').next()?;
    host_port.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// Collect every host-facing port this example binds, according to test.toml.
///
/// Sources:
///   * `harmony.readiness` — port dialed for main Harmony readiness. A probe
///     is evidence Harmony binds that port on the host.
///   * `service.readiness` — same, for each service.
///   * `service.docker_ports` — the host side of every mapping.
///   * `service.mock_port` — the port an embedded mock binds.
///
/// Not read: `harmony_config.toml` listener declarations. See module docs.
pub fn collect_ports(config: &TestConfig) -> Vec<u16> {
    let mut ports: Vec<u16> = Vec::new();

    if let Some(p) = probe_host_port(&config.harmony.readiness) {
        ports.push(p);
    }

    for svc in &config.service {
        if let Some(ref probe) = svc.readiness {
            if let Some(p) = probe_host_port(probe) {
                ports.push(p);
            }
        }
        for mapping in &svc.docker_ports {
            if let Some(p) = parse_docker_host_port(mapping) {
                ports.push(p);
            }
        }
        if let Some(p) = svc.mock_port {
            ports.push(p);
        }
    }

    ports.sort_unstable();
    ports.dedup();
    ports
}

/// Run the lint over parsed inputs.
///
/// Pure: no I/O. All input is already loaded.
///
/// Output ordering is deterministic — findings are sorted by kind, then by
/// the primary example id, so CI diffs are stable.
pub fn run_lint(examples: &[ExampleInput]) -> Vec<Finding> {
    let mut findings: Vec<Finding> = Vec::new();

    // Per-example: block presence and outside-block checks.
    for ex in examples {
        let ports = collect_ports(&ex.config);
        match ex.port_block {
            None => {
                findings.push(Finding::NoPortBlock {
                    example_id: ex.id.clone(),
                });
            }
            Some(block) => {
                for &port in &ports {
                    if !block.contains(port) {
                        findings.push(Finding::PortOutsideBlock {
                            example_id: ex.id.clone(),
                            port,
                            block,
                        });
                    }
                }
            }
        }
    }

    // Cross-example: duplicate host ports.
    // Map port -> sorted list of example ids that bind it.
    let mut by_port: BTreeMap<u16, Vec<String>> = BTreeMap::new();
    for ex in examples {
        for port in collect_ports(&ex.config) {
            by_port.entry(port).or_default().push(ex.id.clone());
        }
    }
    for (port, ids) in by_port {
        if ids.len() < 2 {
            continue;
        }
        let mut sorted = ids;
        sorted.sort();
        // Emit one finding per unordered pair so the report is exhaustive.
        for i in 0..sorted.len() {
            for j in (i + 1)..sorted.len() {
                findings.push(Finding::DuplicatePort {
                    port,
                    example_a: sorted[i].clone(),
                    example_b: sorted[j].clone(),
                });
            }
        }
    }

    findings.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    findings
}

/// Load one example's inputs from disk.
///
/// Returns `None` when the pipeline has no `test.toml` — such pipelines are
/// out of scope for the lint (they have no bindings to check).
pub fn load_example(
    id: &str,
    pipeline_dir: &Path,
    port_block: Option<PortBlock>,
) -> anyhow::Result<Option<ExampleInput>> {
    let test_toml = pipeline_dir.join("test.toml");
    if !test_toml.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&test_toml).map_err(|e| {
        anyhow::anyhow!("read {}: {}", test_toml.display(), e)
    })?;
    let config: TestConfig = toml::from_str(&raw).map_err(|e| {
        anyhow::anyhow!("parse {}: {}", test_toml.display(), e)
    })?;
    Ok(Some(ExampleInput {
        id: id.to_string(),
        config,
        port_block,
    }))
}

/// Read `pipelines.json` and return `{id -> (directory, port_block)}`.
///
/// Only the fields the lint needs are parsed; every other key is ignored so
/// the wider catalog schema can evolve without touching the lint.
pub fn read_registry(pipelines_json: &Path) -> anyhow::Result<BTreeMap<String, RegistryEntry>> {
    #[derive(Deserialize)]
    struct RawEntry {
        directory: Option<String>,
        #[serde(default)]
        port_block: Option<PortBlock>,
    }

    let raw = std::fs::read_to_string(pipelines_json).map_err(|e| {
        anyhow::anyhow!("read {}: {}", pipelines_json.display(), e)
    })?;
    let map: BTreeMap<String, RawEntry> = serde_json::from_str(&raw).map_err(|e| {
        anyhow::anyhow!("parse {}: {}", pipelines_json.display(), e)
    })?;
    Ok(map
        .into_iter()
        .map(|(id, e)| {
            (
                id.clone(),
                RegistryEntry {
                    directory: e.directory.unwrap_or(id),
                    port_block: e.port_block,
                },
            )
        })
        .collect())
}

/// One example's line in `pipelines.json`, reduced to what the lint needs.
pub struct RegistryEntry {
    pub directory: String,
    pub port_block: Option<PortBlock>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_cfg(src: &str) -> TestConfig {
        toml::from_str::<TestConfig>(src).expect("parse should succeed")
    }

    fn ex(id: &str, src: &str, block: Option<PortBlock>) -> ExampleInput {
        ExampleInput {
            id: id.to_string(),
            config: parse_cfg(src),
            port_block: block,
        }
    }

    #[test]
    fn parse_docker_host_port_covers_common_shapes() {
        assert_eq!(parse_docker_host_port("8080"), Some(8080));
        assert_eq!(parse_docker_host_port("8080:80"), Some(8080));
        assert_eq!(parse_docker_host_port("127.0.0.1:4242:4242"), Some(4242));
        assert_eq!(parse_docker_host_port("8080-8090:80-90"), Some(8080));
        assert_eq!(parse_docker_host_port("8080:80/tcp"), Some(8080));
        assert_eq!(parse_docker_host_port("nonsense"), None);
    }

    #[test]
    fn duplicate_port_flagged_across_two_examples() {
        let src_a = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let src_b = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let findings = run_lint(&[
            ex("bravo", src_b, Some(PortBlock { start: 8000, end: 8999 })),
            ex("alpha", src_a, Some(PortBlock { start: 8000, end: 8999 })),
        ]);
        let dupes: Vec<_> = findings.iter().filter(|f| f.is_error()).collect();
        assert_eq!(dupes.len(), 1);
        match dupes[0] {
            Finding::DuplicatePort { port, example_a, example_b } => {
                assert_eq!(*port, 8080);
                assert_eq!(example_a, "alpha");
                assert_eq!(example_b, "bravo");
            }
            _ => panic!("expected DuplicatePort"),
        }
    }

    #[test]
    fn port_outside_block_flagged() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:11114"

[[service]]
name = "mock"
mock = "webhook"
mock_port = 9999
"#;
        let findings = run_lint(&[ex(
            "wide-bindings",
            src,
            Some(PortBlock { start: 11100, end: 11199 }),
        )]);
        // Only 9999 is outside; 11114 fits.
        let outside: Vec<_> = findings
            .iter()
            .filter(|f| matches!(f, Finding::PortOutsideBlock { .. }))
            .collect();
        assert_eq!(outside.len(), 1);
        match outside[0] {
            Finding::PortOutsideBlock { example_id, port, block } => {
                assert_eq!(example_id, "wide-bindings");
                assert_eq!(*port, 9999);
                assert_eq!(block.start, 11100);
                assert_eq!(block.end, 11199);
            }
            _ => unreachable!(),
        }
        // No duplicates, and no NoPortBlock warning since the block is present.
        assert!(findings.iter().all(|f| !f.is_error()));
        assert!(findings
            .iter()
            .all(|f| !matches!(f, Finding::NoPortBlock { .. })));
    }

    #[test]
    fn no_port_block_warning_when_metadata_absent() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let findings = run_lint(&[ex("naked", src, None)]);
        assert_eq!(findings.len(), 1);
        match &findings[0] {
            Finding::NoPortBlock { example_id } => assert_eq!(example_id, "naked"),
            other => panic!("expected NoPortBlock, got {:?}", other),
        }
        assert!(!findings[0].is_error());
    }

    #[test]
    fn all_clean_when_ports_are_unique_and_inside_blocks() {
        let src_a = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let src_b = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:11112"
"#;
        let findings = run_lint(&[
            ex("alpha", src_a, Some(PortBlock { start: 8000, end: 8099 })),
            ex("bravo", src_b, Some(PortBlock { start: 11100, end: 11199 })),
        ]);
        assert!(findings.is_empty(), "expected clean lint, got {:?}", findings);
    }

    #[test]
    fn collects_docker_and_mock_ports() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "backend"
docker_image = "some/image"
docker_name = "c"
docker_ports = ["4242:4242", "127.0.0.1:8042:8042"]

[[service]]
name = "mock"
mock = "webhook"
mock_port = 9000
"#;
        let ports = collect_ports(&parse_cfg(src));
        assert_eq!(ports, vec![4242, 8042, 8080, 9000]);
    }
}
