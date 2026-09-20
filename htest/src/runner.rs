/// Core test orchestration: load config, start services, run tests, teardown.
use std::path::{Path, PathBuf};
use std::time::Duration;
use anyhow::Result;

use crate::config::{StatusExpect, TestConfig};
use crate::http::{run_test, TestResult};
use crate::mocks::{start_mock, MockServer};
use crate::process::{
    remove_stale_harmony_containers, run_hook, start_harmony, start_service, wait_port_released,
    RunningService,
};
use crate::readiness::wait_ready;
use crate::report;

/// The final outcome of a pipeline test run.
///
/// `passed` is true for a genuine pass AND for a skipped pipeline. Skip is
/// intentional; treating it as failure would force callers to special-case
/// every exit-code check. Callers who need to distinguish the three states
/// read `skipped` alongside `passed`.
pub struct RunOutcome {
    pub pipeline_id: String,
    pub passed: bool,
    pub skipped: bool,
    pub skip_reason: Option<String>,
    pub results: Vec<TestResult>,
    pub hook_tests_passed: Option<bool>,
}

/// Pure decision: does this parsed config declare a skip? Returns the
/// `RunOutcome` a skipped run should produce, with no I/O. Kept separate so
/// runner tests can cover the short-circuit without spawning anything.
pub fn skip_outcome_for(pipeline_id: &str, config: &TestConfig) -> Option<RunOutcome> {
    let skip = config.skip.as_ref()?;
    Some(RunOutcome {
        pipeline_id: pipeline_id.to_string(),
        passed: true,
        skipped: true,
        skip_reason: Some(skip.reason.clone()),
        results: Vec::new(),
        hook_tests_passed: None,
    })
}

/// Run all tests for a single pipeline.
///
/// `pipeline_dir` must be the absolute path to the pipeline directory.
/// `examples_dir` is the harmony-examples root (for resolving relative paths).
pub async fn run_pipeline(
    pipeline_id: &str,
    pipeline_dir: &Path,
    _examples_dir: &Path,
    harmony_bin: &str,
    hooks_dir: &Path,
    strict: bool,
) -> Result<RunOutcome> {
    // Load test.toml
    let test_toml_path = pipeline_dir.join("test.toml");
    if !test_toml_path.exists() {
        anyhow::bail!(
            "No test.toml found for pipeline '{}' at {}",
            pipeline_id,
            test_toml_path.display()
        );
    }

    let raw = tokio::fs::read_to_string(&test_toml_path).await?;
    let config: TestConfig = toml::from_str(&raw)
        .map_err(|e| anyhow::anyhow!("Failed to parse test.toml for '{}': {}", pipeline_id, e))?;

    let title = config.title.as_deref().unwrap_or(pipeline_id);
    report::print_header(title, pipeline_id);

    // Skip short-circuit: a `[skip]` block declares the example is not
    // runnable. Report it and return without touching services, Harmony,
    // or hooks. Strict validation is also bypassed — a skipped example is
    // by definition not being run.
    if let Some(outcome) = skip_outcome_for(pipeline_id, &config) {
        if let Some(reason) = outcome.skip_reason.as_deref() {
            report::print_skipped(reason);
        }
        return Ok(outcome);
    }

    // Strict mode: reject mixed 2xx / 4xx-5xx status lists BEFORE any service
    // or Harmony process is spawned. Failing here leaves no processes to clean
    // up and no listeners to unbind.
    if strict {
        if let Err(msg) = validate_strict(&config) {
            anyhow::bail!(msg);
        }
    }

    // Set up tmp dir
    let tmp_dir = pipeline_dir.join("tmp");
    tokio::fs::create_dir_all(&tmp_dir).await?;

    // Run setup hook (before any services start)
    if let Some(ref hooks) = config.hooks {
        if let Some(ref setup) = hooks.setup {
            let script_path = pipeline_dir.join(setup);
            report::print_section("Setup hook");
            let ok = run_hook(&script_path, pipeline_dir, &tmp_dir, hooks_dir).await
                .map_err(|e| anyhow::anyhow!("Setup hook failed: {}", e))?;
            if !ok {
                anyhow::bail!("Setup hook exited with non-zero status for '{}'", pipeline_id);
            }
            report::print_ok("Setup hook passed");
        }
    }

    // Start services (backends, Docker containers, embedded mocks)
    report::print_section("Starting services");
    let mut running_services: Vec<RunningService> = Vec::new();
    let mut mock_servers: Vec<MockServer> = Vec::new();

    for service in &config.service {
        report::print_status(&format!("Starting '{}'...", service.name));

        // Handle embedded mock servers separately
        if let Some(ref mock_name) = service.mock {
            let port = service.mock_port.ok_or_else(|| {
                anyhow::anyhow!("Service '{}' uses mock '{}' but mock_port is not set", service.name, mock_name)
            })?;
            let workdir = service.workdir.as_ref().map(|w| pipeline_dir.join(w));
            let mock = start_mock(mock_name, port, workdir.as_deref()).await?;
            report::print_ok(&format!("'{}' mock started on port {}", service.name, port));

            // Wait for readiness
            if let Some(ref probe) = service.readiness {
                wait_ready(probe, &service.name).await?;
            }

            mock_servers.push(mock);
            continue;
        }

        let svc = start_service(service, pipeline_dir, &tmp_dir, harmony_bin).await
            .map_err(|e| anyhow::anyhow!("Failed to start service '{}': {}", service.name, e))?;
        report::print_ok(&format!("'{}' started", service.name));

        // Wait for service readiness
        if let Some(ref probe) = service.readiness {
            report::print_status(&format!("Waiting for '{}' to be ready...", service.name));
            wait_ready(probe, &service.name).await
                .map_err(|e| anyhow::anyhow!("Service '{}' readiness failed: {}", service.name, e))?;
            report::print_ok(&format!("'{}' is ready", service.name));
        }

        running_services.push(svc);
    }

    // Check that the Harmony port is free before attempting to start.
    // If something else is already bound there the readiness probe would
    // pass immediately against the wrong process and every test would fail.
    check_port_free(&config.harmony.readiness)?;

    // Start Harmony
    report::print_section("Starting Harmony");
    let mut harmony = start_harmony(
        pipeline_dir,
        &config.harmony.config,
        &tmp_dir,
        harmony_bin,
    )
    .await
    .map_err(|e| anyhow::anyhow!("Failed to start Harmony: {}", e))?;

    report::print_ok(&format!("Harmony started (PID: {})", harmony.id().unwrap_or(0)));

    // Wait for Harmony readiness
    report::print_status("Waiting for Harmony to be ready...");
    wait_ready(&config.harmony.readiness, "harmony")
        .await
        .map_err(|e| anyhow::anyhow!("Harmony readiness failed: {}\nCheck logs: {}", e, tmp_dir.join("harmony.log").display()))?;
    report::print_ok("Harmony is ready");

    // Run HTTP test cases
    let mut results: Vec<TestResult> = Vec::new();
    if !config.test.is_empty() {
        report::print_section("Running HTTP tests");
        for test in &config.test {
            let result = run_test(test).await;
            report::print_result(&result);
            results.push(result);
        }
    }

    // Run hook tests (DICOM, log checks, etc.)
    let mut hook_tests_passed: Option<bool> = None;
    if let Some(ref hooks) = config.hooks {
        if let Some(ref tests_hook) = hooks.tests {
            let script_path = pipeline_dir.join(tests_hook);
            report::print_section("Running hook tests");
            let ok = run_hook(&script_path, pipeline_dir, &tmp_dir, hooks_dir).await
                .unwrap_or(false);
            if ok {
                report::print_ok("Hook tests passed");
            } else {
                report::print_error("Hook tests failed");
            }
            hook_tests_passed = Some(ok);
        }
    }

    // Teardown hook
    if let Some(ref hooks) = config.hooks {
        if let Some(ref teardown) = hooks.teardown {
            let script_path = pipeline_dir.join(teardown);
            let _ = run_hook(&script_path, pipeline_dir, &tmp_dir, hooks_dir).await;
        }
    }

    // Deterministic teardown before the next pipeline runs. The default Drop
    // only sends SIGTERM and does not wait, which lets a slow-exiting Harmony
    // keep its listener bound so the next pipeline binds against the old socket
    // and every test hits the wrong routes (see AURA-2392). Force-kill Harmony,
    // then confirm the port is released and sweep any leftover containers.
    let harmony_port = extract_port(&config.harmony.readiness);

    if let Err(e) = harmony.kill_and_wait().await {
        report::print_error(&format!("Failed to kill Harmony cleanly: {}", e));
    }
    drop(running_services);
    drop(mock_servers);

    if let Some(port) = harmony_port {
        if !wait_port_released(port, Duration::from_secs(5)).await {
            report::print_error(&format!(
                "Port {} still held after teardown; the next pipeline may fail to bind",
                port
            ));
        }
    }
    remove_stale_harmony_containers().await;

    let passed = report::print_summary(pipeline_id, &results, hook_tests_passed);

    Ok(RunOutcome {
        pipeline_id: pipeline_id.to_string(),
        passed,
        skipped: false,
        skip_reason: None,
        results,
        hook_tests_passed,
    })
}

/// Check that the port implied by a readiness probe is not already in use.
/// Returns an error with a clear message if something is already listening there.
fn check_port_free(probe: &crate::config::ReadinessProbe) -> Result<()> {
    let port = extract_port(probe);
    let Some(port) = port else { return Ok(()) };

    // Attempt a TCP connect — if it succeeds, something is already listening.
    // This correctly detects wildcard listeners (0.0.0.0) that a bind() check
    // on 127.0.0.1 would miss.
    match std::net::TcpStream::connect_timeout(
        &format!("127.0.0.1:{}", port).parse().unwrap(),
        std::time::Duration::from_millis(200),
    ) {
        Ok(_) => anyhow::bail!(
            "Port {} is already in use. Stop the conflicting process before running htest.\n\
             You can find it with: lsof -i :{} -sTCP:LISTEN",
            port, port
        ),
        Err(_) => Ok(()), // connection refused — port is free
    }
}

/// Extract a port number from a readiness probe, if determinable.
fn extract_port(probe: &crate::config::ReadinessProbe) -> Option<u16> {
    // Try HTTP URL first
    if let Some(url) = &probe.http {
        return parse_port_from_url(url);
    }
    // Try TCP address ("host:port" or ":port")
    if let Some(addr) = &probe.tcp {
        let addr = if addr.starts_with(':') {
            format!("127.0.0.1{}", addr)
        } else {
            addr.clone()
        };
        return addr.rsplit_once(':')
            .and_then(|(_, p)| p.parse().ok());
    }
    None
}

fn parse_port_from_url(url: &str) -> Option<u16> {
    // Minimal URL port extraction without pulling in a URL parser.
    // Handles http://host:port/path and https://host:port/path.
    let after_scheme = url.splitn(3, '/').nth(2)?; // "host:port/path" or "host/path"
    let host_port = after_scheme.split('/').next()?;
    if let Some((_, port_str)) = host_port.rsplit_once(':') {
        return port_str.parse().ok();
    }
    // No explicit port — infer from scheme
    if url.starts_with("https://") { Some(443) } else { Some(80) }
}

/// Reject any test whose `status` list mixes a 2xx (200..=299) code with any
/// 4xx or 5xx code. Under `--strict`, this runs before any service starts so
/// the pipeline never spawns Harmony for a test the user has already told us
/// is contradictory.
///
/// Pure: takes a parsed `TestConfig`, returns a fixed-format error string.
pub fn validate_strict(config: &TestConfig) -> Result<(), String> {
    for test in &config.test {
        if let StatusExpect::Many(codes) = &test.expect.status {
            let has_2xx = codes.iter().any(|c| (200..=299).contains(c));
            let has_4xx_5xx = codes.iter().any(|c| (400..=599).contains(c));
            if has_2xx && has_4xx_5xx {
                return Err(format!(
                    "strict: mixed 2xx and 4xx/5xx status list in test '{}'",
                    test.name
                ));
            }
        }
    }
    Ok(())
}

/// Discover all pipeline directories that have a `test.toml`.
pub fn discover_pipelines(examples_dir: &Path) -> Vec<(String, PathBuf)> {
    let pipelines_dir = examples_dir.join("pipelines");
    let mut found = Vec::new();

    if let Ok(entries) = std::fs::read_dir(&pipelines_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("test.toml").exists() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    found.push((name.to_string(), path));
                }
            }
        }
    }

    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> TestConfig {
        toml::from_str::<TestConfig>(src).expect("parse should succeed")
    }

    #[test]
    fn validate_strict_rejects_mixed_status_list() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "mixed"
request = { url = "http://127.0.0.1:8080/x" }
expect = { status = [200, 404] }
"#;
        let cfg = parse(src);
        let err = validate_strict(&cfg).expect_err("mixed status list must fail strict");
        assert_eq!(
            err,
            "strict: mixed 2xx and 4xx/5xx status list in test 'mixed'"
        );
    }

    #[test]
    fn validate_strict_accepts_all_2xx() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "ok"
request = { url = "http://127.0.0.1:8080/x" }
expect = { status = [200, 201, 204] }
"#;
        let cfg = parse(src);
        assert!(validate_strict(&cfg).is_ok());
    }

    #[test]
    fn validate_strict_accepts_single_status() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "single"
request = { url = "http://127.0.0.1:8080/x" }
expect = { status = 404 }
"#;
        let cfg = parse(src);
        assert!(validate_strict(&cfg).is_ok());
    }

    #[test]
    fn skip_outcome_for_returns_some_when_skip_set() {
        let src = r#"
[skip]
reason = "Illustrative example only"

[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let cfg = parse(src);
        let outcome = skip_outcome_for("santas-workshop", &cfg)
            .expect("skip_outcome_for must return Some when [skip] is set");
        assert_eq!(outcome.pipeline_id, "santas-workshop");
        assert!(outcome.skipped);
        assert!(outcome.passed, "skipped is not a failure");
        assert_eq!(outcome.skip_reason.as_deref(), Some("Illustrative example only"));
        assert!(outcome.results.is_empty());
        assert!(outcome.hook_tests_passed.is_none());
    }

    #[test]
    fn skip_outcome_for_returns_none_without_skip_block() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"
"#;
        let cfg = parse(src);
        assert!(skip_outcome_for("basic-echo", &cfg).is_none());
    }

    #[test]
    fn validate_strict_accepts_only_error_codes() {
        let src = r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

[[test]]
name = "errs"
request = { url = "http://127.0.0.1:8080/x" }
expect = { status = [404, 500] }
"#;
        let cfg = parse(src);
        assert!(validate_strict(&cfg).is_ok());
    }
}
