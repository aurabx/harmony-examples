use serde::Deserialize;
/// Configuration types for `test.toml` pipeline test definitions.
///
/// Each pipeline directory that has a `test.toml` is runnable by `htest`.
/// Pipelines without one but with a `hooks/run.sh` are also supported (hook-only mode).
use std::collections::HashMap;

/// Top-level test configuration loaded from `<pipeline>/test.toml`.
#[derive(Debug, Deserialize)]
pub struct TestConfig {
    /// Human-readable title for this test suite.
    pub title: Option<String>,

    /// Optional skip marker. When present, the pipeline is reported as skipped
    /// and no services, Harmony, or hooks are spawned. Skipping is not a
    /// failure. This replaces "no test.toml" as the way to declare that an
    /// example cannot be tested.
    pub skip: Option<SkipConfig>,

    /// Prerequisites checked before anything starts. Each one is a command
    /// that must exit 0, such as `python3 -c "import pydicom"`. `htest check`
    /// reports them, and `htest run` refuses to run when any fails.
    #[serde(default)]
    pub requires: Vec<Requirement>,

    /// Harmony process configuration.
    pub harmony: HarmonyConfig,

    /// External services to start before Harmony (backends, Docker containers).
    #[serde(default)]
    pub service: Vec<ServiceConfig>,

    /// HTTP test cases to execute after Harmony is ready.
    #[serde(default)]
    pub test: Vec<TestCase>,

    /// Optional shell hooks for setup/teardown and imperative tests (DICOM, etc.).
    pub hooks: Option<HooksConfig>,
}

/// Marks a pipeline as intentionally not runnable under htest.
///
/// The `reason` is shown by `htest list` and `htest run` so a reader always
/// knows *why* an example is skipped. An empty reason is rejected at parse
/// time: a skip without justification hides the reason the example exists.
#[derive(Debug, Deserialize)]
#[serde(try_from = "SkipConfigRaw")]
pub struct SkipConfig {
    pub reason: String,
}

#[derive(Debug, Deserialize)]
struct SkipConfigRaw {
    reason: Option<String>,
}

impl TryFrom<SkipConfigRaw> for SkipConfig {
    type Error = String;

    fn try_from(raw: SkipConfigRaw) -> Result<Self, Self::Error> {
        // Serde does not distinguish [skip] with no reason from [skip] with
        // reason = "" once deserialized, so accept both shapes and reject
        // both here. The error names the offending field so a user editing
        // test.toml sees exactly what to fix.
        let reason = raw.reason.unwrap_or_default();
        if reason.trim().is_empty() {
            return Err(
                "[skip] block requires a non-empty `reason` explaining why the example is skipped"
                    .to_string(),
            );
        }
        Ok(SkipConfig { reason })
    }
}

/// One `[[requires]]` entry: a command that must exit 0 for the pipeline to
/// be runnable.
///
/// The command runs without a shell, from the pipeline folder. An empty
/// `command` is rejected at parse time, because it could never pass or fail
/// meaningfully.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "RequirementRaw")]
pub struct Requirement {
    /// argv[0], argv[1], ...
    pub command: Vec<String>,
    /// Shown when the command fails, such as how to install the tool.
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequirementRaw {
    command: Vec<String>,
    message: Option<String>,
}

impl TryFrom<RequirementRaw> for Requirement {
    type Error = String;

    fn try_from(raw: RequirementRaw) -> Result<Self, Self::Error> {
        let has_program = matches!(raw.command.first(), Some(program) if !program.trim().is_empty());
        if !has_program {
            return Err("[[requires]] needs a non-empty `command`, such as [\"python3\", \"-c\", \"import pydicom\"]".to_string());
        }
        Ok(Requirement {
            command: raw.command,
            message: raw.message.unwrap_or_default(),
        })
    }
}

/// Configuration for the Harmony process itself.
#[derive(Debug, Deserialize)]
pub struct HarmonyConfig {
    /// Path to the Harmony config file, relative to the pipeline directory.
    /// Defaults to `config.toml`.
    #[serde(default = "default_config_toml")]
    pub config: String,

    /// Readiness probe — how to know Harmony is accepting traffic.
    pub readiness: ReadinessProbe,
}

fn default_config_toml() -> String {
    "config.toml".to_string()
}

/// A readiness probe definition — used for both Harmony and services.
#[derive(Debug, Deserialize)]
pub struct ReadinessProbe {
    /// Poll an HTTP endpoint until it responds (any non-connection-error status).
    pub http: Option<String>,

    /// Poll an HTTP endpoint until it responds with one of these status codes.
    /// If absent, any response (including 4xx) counts as ready.
    pub http_status: Option<Vec<u16>>,

    /// Poll a TCP port until it accepts a connection.
    pub tcp: Option<String>,

    /// Shell-out to a command; readiness when it exits 0.
    /// e.g. `["echoscu", "-aec", "HARMONY_SCP", "127.0.0.1", "11112"]`
    pub command: Option<Vec<String>>,

    /// Maximum seconds to wait. Defaults to 30.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_timeout() -> u64 {
    30
}

/// A background service to start before running tests.
///
/// Exactly one service kind must be set: `command`, `docker_image`, `mock`,
/// or `harmony_config`. The choice is enforced at parse time via
/// `ServiceConfigRaw::try_into` — any other combination is a config error, not
/// a runtime surprise.
#[derive(Debug, Deserialize)]
#[serde(try_from = "ServiceConfigRaw")]
pub struct ServiceConfig {
    /// Identifier used in log output.
    pub name: String,

    /// Launch a local process. Elements are argv[0], argv[1], ...
    pub command: Option<Vec<String>>,

    /// Working directory for the process, relative to the pipeline dir.
    pub workdir: Option<String>,

    /// Environment variables for the process.
    pub env: HashMap<String, String>,

    /// Pull and run a Docker image.
    pub docker_image: Option<String>,

    /// Name for the Docker container (used for cleanup). Required when docker_image is set.
    pub docker_name: Option<String>,

    /// Port mappings for Docker in "host:container" format.
    pub docker_ports: Vec<String>,

    /// Environment variables for the Docker container.
    pub docker_env: HashMap<String, String>,

    /// Volume mounts for Docker in "host:container" or "host:container:ro" format.
    /// Relative host paths are resolved against the pipeline directory at
    /// container start time; absolute paths pass through unchanged.
    pub docker_volumes: Vec<String>,

    /// Extra flags passed to `docker run` between the generated flags and the
    /// image reference. Each entry is one argv element; no shell interpretation.
    pub docker_args: Vec<String>,

    /// Start an embedded mock server by name.
    /// Supported: "jmix", "dicomweb", "webhook", "mcp-echo", "file-server"
    pub mock: Option<String>,

    /// Port for the embedded mock server.
    pub mock_port: Option<u16>,

    /// Path to a Harmony config file (relative to the pipeline directory).
    /// The service is started from the same Harmony binary the main process uses.
    pub harmony_config: Option<String>,

    /// Readiness probe for this service.
    pub readiness: Option<ReadinessProbe>,
}

/// Wire-shape mirror of `ServiceConfig` used only for deserialization.
///
/// Serde deserializes into this raw struct and then `TryFrom` validates that
/// exactly one service kind is set. Keeping the wire shape here means the
/// public `ServiceConfig` cannot represent an invalid combination.
#[derive(Debug, Deserialize)]
struct ServiceConfigRaw {
    name: String,
    command: Option<Vec<String>>,
    workdir: Option<String>,
    #[serde(default)]
    env: HashMap<String, String>,
    docker_image: Option<String>,
    docker_name: Option<String>,
    #[serde(default)]
    docker_ports: Vec<String>,
    #[serde(default)]
    docker_env: HashMap<String, String>,
    #[serde(default)]
    docker_volumes: Vec<String>,
    #[serde(default)]
    docker_args: Vec<String>,
    mock: Option<String>,
    mock_port: Option<u16>,
    harmony_config: Option<String>,
    readiness: Option<ReadinessProbe>,
}

impl TryFrom<ServiceConfigRaw> for ServiceConfig {
    type Error = String;

    fn try_from(raw: ServiceConfigRaw) -> Result<Self, Self::Error> {
        let kinds = [
            ("command", raw.command.is_some()),
            ("docker_image", raw.docker_image.is_some()),
            ("mock", raw.mock.is_some()),
            ("harmony_config", raw.harmony_config.is_some()),
        ];
        let set: Vec<&str> = kinds.iter().filter_map(|(k, on)| on.then_some(*k)).collect();

        // docker_args and docker_volumes are only meaningful for a docker
        // service. Reject them at parse time on any other kind (or none) so a
        // misplaced field is a config error, not a silent no-op.
        if raw.docker_image.is_none() {
            let mut docker_only: Vec<&str> = Vec::new();
            if !raw.docker_args.is_empty() {
                docker_only.push("docker_args");
            }
            if !raw.docker_volumes.is_empty() {
                docker_only.push("docker_volumes");
            }
            if !docker_only.is_empty() {
                return Err(format!(
                    "service '{}' sets {} without docker_image; these fields require a docker service",
                    raw.name,
                    docker_only.join(", ")
                ));
            }
        }

        match set.len() {
            0 => Err(format!(
                "service '{}' must specify exactly one of: command, docker_image, mock, harmony_config",
                raw.name
            )),
            1 => Ok(ServiceConfig {
                name: raw.name,
                command: raw.command,
                workdir: raw.workdir,
                env: raw.env,
                docker_image: raw.docker_image,
                docker_name: raw.docker_name,
                docker_ports: raw.docker_ports,
                docker_env: raw.docker_env,
                docker_volumes: raw.docker_volumes,
                docker_args: raw.docker_args,
                mock: raw.mock,
                mock_port: raw.mock_port,
                harmony_config: raw.harmony_config,
                readiness: raw.readiness,
            }),
            _ => Err(format!(
                "service '{}' sets more than one service kind ({}); pick exactly one of: command, docker_image, mock, harmony_config",
                raw.name,
                set.join(", ")
            )),
        }
    }
}

/// A single HTTP test case.
///
/// The `try_from` shim validates fields whose correctness depends on the
/// containing test (regex compilation errors are reported against
/// `expect.body_matches` with the test name in the message).
#[derive(Debug, Deserialize)]
#[serde(try_from = "TestCaseRaw")]
pub struct TestCase {
    /// Human-readable test name shown in output.
    pub name: String,

    /// HTTP request to send.
    pub request: RequestConfig,

    /// Expected outcomes. All specified conditions must pass.
    pub expect: ExpectConfig,
}

/// Wire-shape mirror of `TestCase` used only for deserialization.
#[derive(Debug, Deserialize)]
struct TestCaseRaw {
    name: String,
    request: RequestConfig,
    expect: ExpectConfig,
}

impl TryFrom<TestCaseRaw> for TestCase {
    type Error = String;

    fn try_from(raw: TestCaseRaw) -> Result<Self, Self::Error> {
        // Compile-check any body_matches regex at parse time so a broken
        // pattern is reported once against the test that owns it, not per
        // request. The compiled value is discarded; http.rs recompiles on
        // demand — a validated pattern is guaranteed to compile again.
        if let Some(pattern) = raw.expect.body_matches.as_deref() {
            regex::Regex::new(pattern).map_err(|e| {
                format!(
                    "test '{}': invalid body_matches regex {:?}: {}",
                    raw.name, pattern, e
                )
            })?;
        }
        Ok(TestCase {
            name: raw.name,
            request: raw.request,
            expect: raw.expect,
        })
    }
}

/// HTTP request configuration for a test case.
#[derive(Debug, Deserialize)]
pub struct RequestConfig {
    /// Target URL.
    pub url: String,

    /// HTTP method. Defaults to GET.
    #[serde(default = "default_method")]
    pub method: String,

    /// Request headers.
    #[serde(default)]
    pub headers: HashMap<String, String>,

    /// Request body as a string. Sent as-is.
    pub body: Option<String>,

    /// Basic auth credentials in "user:pass" format.
    pub basic_auth: Option<String>,
}

fn default_method() -> String {
    "GET".to_string()
}

/// Expected outcomes for a test case.
#[derive(Debug, Deserialize)]
pub struct ExpectConfig {
    /// Accepted HTTP status code(s). A single value or a list.
    #[serde(default)]
    pub status: StatusExpect,

    /// String that must be present in the response body.
    pub body_contains: Option<String>,

    /// String that must NOT be present in the response body.
    pub body_not_contains: Option<String>,

    /// Response body must be valid JSON.
    #[serde(default)]
    pub body_is_json: bool,

    /// JSON pointer (RFC 6901) path that must exist in the response body.
    /// e.g. "/result/transformedData/user/fullName"
    pub json_pointer: Option<String>,

    /// Response header that must be present.
    pub header_present: Option<String>,

    /// Regex the response body must match anywhere.
    ///
    /// Validated for compilation at parse time (see `TestCase` try_from) so
    /// broken patterns fail loading rather than every request.
    pub body_matches: Option<String>,

    /// Response headers whose values must each contain the given substring.
    ///
    /// The check is case-sensitive on the value, uses the first value when
    /// a header has multiple values, and treats a missing header as failure.
    #[serde(default)]
    pub header_contains: HashMap<String, String>,
}

/// Accepts either a single status code or a list.
#[derive(Debug, Deserialize, Default)]
#[serde(untagged)]
pub enum StatusExpect {
    #[default]
    Any,
    One(u16),
    Many(Vec<u16>),
}

impl StatusExpect {
    pub fn accepts(&self, code: u16) -> bool {
        match self {
            StatusExpect::Any => true,
            StatusExpect::One(expected) => code == *expected,
            StatusExpect::Many(codes) => codes.contains(&code),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            StatusExpect::Any => "any".to_string(),
            StatusExpect::One(c) => c.to_string(),
            StatusExpect::Many(cs) => cs
                .iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(" or "),
        }
    }
}

/// Shell hook paths, relative to the pipeline directory.
#[derive(Debug, Deserialize)]
pub struct HooksConfig {
    /// Script to run before any services start. Used to create fixtures, test data, etc.
    pub setup: Option<String>,

    /// Script to run after HTTP tests complete. Its exit code contributes to overall pass/fail.
    /// Used for DICOM protocol tests, log-line checks, etc.
    pub tests: Option<String>,

    /// Script to run during cleanup (after everything else). Optional.
    pub teardown: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Result<TestConfig, toml::de::Error> {
        toml::from_str::<TestConfig>(source)
    }

    #[test]
    fn parses_harmony_config_service() {
        let src = r#"
[harmony]
config = "config-a/harmony-config.toml"

[harmony.readiness]
tcp = "127.0.0.1:11114"

[[service]]
name = "harmony-b"
harmony_config = "config-b/harmony-config.toml"

[service.readiness]
tcp = "127.0.0.1:18080"
"#;
        let cfg = parse(src).expect("parse should succeed");
        assert_eq!(cfg.service.len(), 1);
        let svc = &cfg.service[0];
        assert_eq!(svc.name, "harmony-b");
        assert_eq!(svc.harmony_config.as_deref(), Some("config-b/harmony-config.toml"));
        assert!(svc.command.is_none());
        assert!(svc.docker_image.is_none());
        assert!(svc.mock.is_none());
    }

    #[test]
    fn rejects_harmony_config_combined_with_command() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "conflict"
harmony_config = "config-b/harmony-config.toml"
command = ["/bin/true"]
"#;
        let err = parse(src).expect_err("mutual exclusion must fail parsing");
        let msg = err.to_string();
        assert!(msg.contains("more than one service kind"), "unexpected error: {}", msg);
        assert!(msg.contains("harmony_config"), "error should name the offending fields: {}", msg);
        assert!(msg.contains("command"), "error should name the offending fields: {}", msg);
    }

    #[test]
    fn rejects_harmony_config_combined_with_docker_image() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "conflict"
harmony_config = "config-b/harmony-config.toml"
docker_image = "orthanc/orthanc"
docker_name = "orthanc"
"#;
        let err = parse(src).expect_err("mutual exclusion must fail parsing");
        assert!(err.to_string().contains("more than one service kind"));
    }

    #[test]
    fn rejects_harmony_config_combined_with_mock() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "conflict"
harmony_config = "config-b/harmony-config.toml"
mock = "webhook"
mock_port = 9999
"#;
        let err = parse(src).expect_err("mutual exclusion must fail parsing");
        assert!(err.to_string().contains("more than one service kind"));
    }

    #[test]
    fn parses_docker_service_with_volumes_and_args() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "orthanc"
docker_image = "orthanc/orthanc"
docker_name = "harmony-orthanc"
docker_ports = ["4242:4242", "8042:8042"]
docker_volumes = [
  "orthanc.json:/etc/orthanc/orthanc.json:ro",
  "/tmp/orthanc-db:/var/lib/orthanc/db",
]
docker_args = ["--memory", "512m"]
"#;
        let cfg = parse(src).expect("parse should succeed");
        let svc = &cfg.service[0];
        assert_eq!(svc.docker_volumes.len(), 2);
        assert_eq!(svc.docker_volumes[0], "orthanc.json:/etc/orthanc/orthanc.json:ro");
        assert_eq!(svc.docker_args, vec!["--memory".to_string(), "512m".to_string()]);
    }

    #[test]
    fn rejects_docker_volumes_without_docker_image() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "misplaced-volumes"
command = ["/bin/true"]
docker_volumes = ["/tmp/host:/container"]
"#;
        let err = parse(src).expect_err("docker_volumes without docker_image must fail");
        let msg = err.to_string();
        assert!(msg.contains("docker_volumes"), "unexpected error: {}", msg);
        assert!(msg.contains("without docker_image"), "unexpected error: {}", msg);
    }

    #[test]
    fn rejects_docker_args_without_docker_image() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "misplaced-args"
mock = "webhook"
mock_port = 9999
docker_args = ["--memory", "512m"]
"#;
        let err = parse(src).expect_err("docker_args without docker_image must fail");
        let msg = err.to_string();
        assert!(msg.contains("docker_args"), "unexpected error: {}", msg);
        assert!(msg.contains("without docker_image"), "unexpected error: {}", msg);
    }

    #[test]
    fn parses_body_matches_regex() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "regex-ok"
request = { url = "http://127.0.0.1:8080/x" }
expect = { body_matches = "foo(bar)?" }
"#;
        let cfg = parse(src).expect("parse should succeed");
        assert_eq!(cfg.test.len(), 1);
        assert_eq!(
            cfg.test[0].expect.body_matches.as_deref(),
            Some("foo(bar)?")
        );
    }

    #[test]
    fn rejects_invalid_body_matches_regex_with_test_name() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "regex-broken"
request = { url = "http://127.0.0.1:8080/x" }
expect = { body_matches = "[" }
"#;
        let err = parse(src).expect_err("invalid regex must fail parsing");
        let msg = err.to_string();
        assert!(msg.contains("regex-broken"), "error should name the test: {}", msg);
        assert!(msg.contains("body_matches"), "error should name the field: {}", msg);
    }

    #[test]
    fn parses_header_contains_map() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "hdr-contains"
request = { url = "http://127.0.0.1:8080/x" }
expect = { header_contains = { "X-Foo" = "bar" } }
"#;
        let cfg = parse(src).expect("parse should succeed");
        let hc = &cfg.test[0].expect.header_contains;
        assert_eq!(hc.get("X-Foo").map(String::as_str), Some("bar"));
    }

    #[test]
    fn parses_skip_block_with_reason() {
        let src = r#"
[skip]
reason = "Illustrative example, not a supported pipeline"

[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let cfg = parse(src).expect("skip with reason should parse");
        let skip = cfg.skip.expect("skip block should be present");
        assert_eq!(skip.reason, "Illustrative example, not a supported pipeline");
    }

    #[test]
    fn rejects_skip_block_without_reason() {
        let src = r#"
[skip]

[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let err = parse(src).expect_err("skip without reason must fail parsing");
        let msg = err.to_string();
        assert!(
            msg.contains("non-empty `reason`"),
            "error should name the missing reason: {}",
            msg
        );
    }

    #[test]
    fn rejects_skip_block_with_empty_reason() {
        let src = r#"
[skip]
reason = ""

[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let err = parse(src).expect_err("skip with empty reason must fail parsing");
        let msg = err.to_string();
        assert!(
            msg.contains("non-empty `reason`"),
            "error should name the empty reason: {}",
            msg
        );
    }

    #[test]
    fn rejects_skip_block_with_whitespace_reason() {
        let src = r#"
[skip]
reason = "   "

[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let err = parse(src).expect_err("skip with whitespace-only reason must fail parsing");
        assert!(err.to_string().contains("non-empty `reason`"));
    }

    #[test]
    fn parses_without_skip_block() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let cfg = parse(src).expect("config without [skip] should parse");
        assert!(cfg.skip.is_none());
    }

    #[test]
    fn rejects_service_with_no_kind() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[service]]
name = "empty"
"#;
        let err = parse(src).expect_err("service with no kind must fail parsing");
        assert!(err.to_string().contains("must specify exactly one"));
    }

    const HARMONY: &str = r#"
[harmony]
[harmony.readiness]
tcp = "127.0.0.1:1"
"#;

    #[test]
    fn parses_requires_tables() {
        let src = format!(
            r#"
[[requires]]
command = ["python3", "-c", "import pydicom"]
message = "pydicom is not installed. Run: pip install pydicom"

[[requires]]
command = ["storescu", "--version"]
{}"#,
            HARMONY
        );
        let cfg = parse(&src).expect("requires should parse");
        assert_eq!(cfg.requires.len(), 2);
        assert_eq!(cfg.requires[0].command, vec!["python3", "-c", "import pydicom"]);
        assert_eq!(cfg.requires[0].message, "pydicom is not installed. Run: pip install pydicom");
        assert_eq!(cfg.requires[1].command, vec!["storescu", "--version"]);
        assert_eq!(cfg.requires[1].message, "");
    }

    #[test]
    fn requires_defaults_to_empty() {
        let cfg = parse(HARMONY).expect("config without requires should parse");
        assert!(cfg.requires.is_empty());
    }

    #[test]
    fn rejects_requires_with_empty_command() {
        for command in ["[]", r#"[""]"#] {
            let src = format!("[[requires]]\ncommand = {}\n{}", command, HARMONY);
            let err = parse(&src).expect_err("empty command must fail parsing");
            assert!(err.to_string().contains("non-empty `command`"), "got: {}", err);
        }
    }

    #[test]
    fn rejects_requires_with_unknown_field() {
        let src = format!("[[requires]]\ncommand = [\"true\"]\nmesage = \"typo\"\n{}", HARMONY);
        assert!(parse(&src).is_err());
    }
}
