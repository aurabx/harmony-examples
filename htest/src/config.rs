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
#[derive(Debug, Deserialize)]
pub struct ServiceConfig {
    /// Identifier used in log output.
    pub name: String,

    /// Launch a local process. Elements are argv[0], argv[1], ...
    pub command: Option<Vec<String>>,

    /// Working directory for the process, relative to the pipeline dir.
    pub workdir: Option<String>,

    /// Environment variables for the process.
    #[serde(default)]
    pub env: HashMap<String, String>,

    /// Pull and run a Docker image.
    pub docker_image: Option<String>,

    /// Name for the Docker container (used for cleanup). Required when docker_image is set.
    pub docker_name: Option<String>,

    /// Port mappings for Docker in "host:container" format.
    #[serde(default)]
    pub docker_ports: Vec<String>,

    /// Environment variables for the Docker container.
    #[serde(default)]
    pub docker_env: HashMap<String, String>,

    /// Start an embedded mock server by name.
    /// Supported: "jmix", "dicomweb", "webhook", "mcp-echo", "file-server"
    pub mock: Option<String>,

    /// Port for the embedded mock server.
    pub mock_port: Option<u16>,

    /// Readiness probe for this service.
    pub readiness: Option<ReadinessProbe>,
}

/// A single HTTP test case.
#[derive(Debug, Deserialize)]
pub struct TestCase {
    /// Human-readable test name shown in output.
    pub name: String,

    /// HTTP request to send.
    pub request: RequestConfig,

    /// Expected outcomes. All specified conditions must pass.
    pub expect: ExpectConfig,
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
