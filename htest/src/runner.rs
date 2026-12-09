/// Core test orchestration: load config, start services, run tests, teardown.
use std::path::{Path, PathBuf};
use std::time::Duration;
use anyhow::Result;

use crate::config::{ReadinessProbe, ServiceConfig, StatusExpect, TestConfig};
use crate::http::{run_test, TestResult};
use crate::mocks::{start_mock, MockServer};
use crate::prereq;
use crate::process::{
    hook_log_path, remove_stale_harmony_containers, run_hook, service_log_path, start_harmony,
    start_service, wait_port_released, RunningService,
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

    // Prerequisites: a missing tool is reported once, by name, before any
    // hook or service can fail on it in a less obvious way.
    if !config.requires.is_empty() {
        report::print_section("Prerequisites");
        let checked = prereq::check_pipeline(
            pipeline_id,
            pipeline_dir,
            &config.requires,
            prereq::DEFAULT_TIMEOUT,
        )
        .await;
        if !checked.ok {
            for failure in &checked.failures {
                for line in prereq::describe_failure(failure) {
                    report::print_error(&line);
                }
            }
            anyhow::bail!(
                "Prerequisites missing for '{}': {}",
                pipeline_id,
                prerequisite_summary(&checked.failures)
            );
        }
        report::print_ok("All prerequisites met");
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
                report::print_error("Setup hook failed");
                print_hook_failure_reason(&hook_log_path(&tmp_dir, &script_path));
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
                wait_ready(probe, &service.name, None).await?;
            }

            mock_servers.push(mock);
            continue;
        }

        // Same reasoning as the Harmony port check below: a leftover process on
        // the service's port would answer its readiness probe while our own
        // process fails to bind and exits.
        if let Some(port) = service_port_to_check(service) {
            ensure_port_free(port, &format!("service '{}'", service.name))?;
        }

        let mut svc = start_service(service, pipeline_dir, &tmp_dir, harmony_bin)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to start service '{}': {}", service.name, e))?;
        report::print_ok(&format!("'{}' started", service.name));

        // Wait for service readiness
        if let Some(ref probe) = service.readiness {
            report::print_status(&format!("Waiting for '{}' to be ready...", service.name));
            // Every service kind writes to its service log. A local process
            // writes there as it runs. A Docker service's container output is
            // appended when the container is dropped, which also happens when
            // this readiness check fails and the function returns early.
            let log_hint = format!(
                "\nCheck logs: {}",
                service_log_path(&tmp_dir, &service.name).display()
            );
            wait_ready(probe, &service.name, svc.process_mut())
                .await
                .map_err(|e| {
                    anyhow::anyhow!(
                        "Service '{}' readiness failed: {}{}",
                        service.name,
                        e,
                        log_hint
                    )
                })?;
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
    wait_ready(&config.harmony.readiness, "harmony", Some(&mut harmony))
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
            let ok = match run_hook(&script_path, pipeline_dir, &tmp_dir, hooks_dir).await {
                Ok(true) => {
                    report::print_ok("Hook tests passed");
                    true
                }
                Ok(false) => {
                    report::print_error("Hook tests failed");
                    print_hook_failure_reason(&hook_log_path(&tmp_dir, &script_path));
                    false
                }
                Err(e) => {
                    report::print_error(&format!("Hook tests could not run: {:#}", e));
                    false
                }
            };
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

/// Number of trailing log lines shown when a failed hook printed no `FAIL:` line.
const HOOK_LOG_TAIL_LINES: usize = 20;

/// Pick the lines of a hook log that explain why the hook failed.
///
/// Returns every line that starts with `FAIL:`. The shared hook library's
/// `fail` function writes these (`htest/hooks/lib.sh`). If there are none,
/// for example because the hook died on `set -e`, returns the last
/// `HOOK_LOG_TAIL_LINES` lines instead. Pure, so it can be unit tested.
fn hook_failure_reason(log: &str) -> Vec<&str> {
    let fail_lines: Vec<&str> = log.lines().filter(|l| l.starts_with("FAIL:")).collect();
    if !fail_lines.is_empty() {
        return fail_lines;
    }
    let lines: Vec<&str> = log.lines().collect();
    let start = lines.len().saturating_sub(HOOK_LOG_TAIL_LINES);
    lines[start..].to_vec()
}

/// Print why a hook failed, read from its log, followed by the log's path.
fn print_hook_failure_reason(log_path: &Path) {
    match std::fs::read_to_string(log_path) {
        Ok(log) => {
            let reason = hook_failure_reason(&log);
            if reason.iter().any(|l| l.starts_with("FAIL:")) {
                for line in reason {
                    report::print_error(line);
                }
            } else if reason.is_empty() {
                report::print_status("The hook log is empty.");
            } else {
                report::print_status(&format!(
                    "No FAIL: line in the hook log. Last {} lines:",
                    reason.len()
                ));
                for line in reason {
                    report::print_status(&format!("  {}", line));
                }
            }
        }
        Err(e) => report::print_error(&format!(
            "Could not read hook log {}: {}",
            log_path.display(),
            e
        )),
    }
    report::print_status(&format!("Hook log: {}", log_path.display()));
}

/// Check that the port implied by a readiness probe is not already in use.
/// Returns an error with a clear message if something is already listening there.
fn check_port_free(probe: &ReadinessProbe) -> Result<()> {
    let port = extract_port(probe);
    let Some(port) = port else { return Ok(()) };
    ensure_port_free(port, "Harmony")
}

/// Fail if anything is already listening on `127.0.0.1:<port>`.
///
/// `owner` names what needs the port (for example `Harmony` or
/// `service 'backend'`) so the error says which start-up was refused.
fn ensure_port_free(port: u16, owner: &str) -> Result<()> {
    // Attempt a TCP connect — if it succeeds, something is already listening.
    // This correctly detects wildcard listeners (0.0.0.0) that a bind() check
    // on 127.0.0.1 would miss.
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    match std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200)) {
        Ok(_) => anyhow::bail!(
            "Port {} needed by {} is already in use. Stop the conflicting process before running htest.\n\
             You can find it with: lsof -i :{} -sTCP:LISTEN",
            port, owner, port
        ),
        Err(_) => Ok(()), // connection refused — port is free
    }
}

/// The local port to check is free before starting `service`, if any.
///
/// Only `command` and `harmony_config` services are checked. Their port is
/// taken from the readiness probe, the same source the Harmony check uses.
/// Mocks are skipped: they bind 127.0.0.1 in-process, so a same-address
/// holder makes the bind fail loudly, and a wildcard holder loses 127.0.0.1
/// traffic to the more specific mock binding. Docker services are not checked.
fn service_port_to_check(service: &ServiceConfig) -> Option<u16> {
    if service.command.is_none() && service.harmony_config.is_none() {
        return None;
    }
    local_probe_port(service.readiness.as_ref()?)
}

/// Port a readiness probe targets, when its host is this machine.
///
/// Accepts `127.0.0.1`, `localhost`, and the bare `:port` TCP form. Any other
/// host, or a `command`-only probe, returns `None` because there is no local
/// port to check.
fn local_probe_port(probe: &ReadinessProbe) -> Option<u16> {
    let (host, port) = if let Some(url) = &probe.http {
        split_url_host_port(url)?
    } else if let Some(addr) = &probe.tcp {
        let (host, port) = addr.rsplit_once(':')?;
        (host.to_string(), port.parse().ok()?)
    } else {
        return None;
    };
    let host = host.to_ascii_lowercase();
    matches!(host.as_str(), "" | "127.0.0.1" | "localhost").then_some(port)
}

/// Split an `http(s)://host[:port]/...` URL into host and port.
/// Without an explicit port the scheme default (80 or 443) is used.
fn split_url_host_port(url: &str) -> Option<(String, u16)> {
    let after_scheme = url.splitn(3, '/').nth(2)?;
    let host_port = after_scheme.split(['/', '?', '#']).next()?;
    match host_port.rsplit_once(':') {
        Some((host, port)) => Some((host.to_string(), port.parse().ok()?)),
        None => {
            let default = if url.starts_with("https://") { 443 } else { 80 };
            Some((host_port.to_string(), default))
        }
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

/// One-line summary of failed prerequisites for the run error. Pure.
fn prerequisite_summary(failures: &[prereq::PrereqFailure]) -> String {
    failures
        .iter()
        .map(|f| {
            if f.message.is_empty() {
                format!("`{}` failed", f.command.join(" "))
            } else {
                f.message.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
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

    #[test]
    fn hook_failure_reason_returns_every_fail_line() {
        let log = "PASS: echo ok\nFAIL: C-STORE rejected\nsome noise\nFAIL: study not found\n";
        assert_eq!(
            hook_failure_reason(log),
            vec!["FAIL: C-STORE rejected", "FAIL: study not found"]
        );
    }

    #[test]
    fn hook_failure_reason_ignores_fail_not_at_line_start() {
        let log = "note: FAIL: quoted\nlast line\n";
        assert_eq!(hook_failure_reason(log), vec!["note: FAIL: quoted", "last line"]);
    }

    #[test]
    fn hook_failure_reason_falls_back_to_last_lines() {
        let log: String = (1..=25).map(|i| format!("line {}\n", i)).collect();
        let reason = hook_failure_reason(&log);
        assert_eq!(reason.len(), HOOK_LOG_TAIL_LINES);
        assert_eq!(reason.first(), Some(&"line 6"));
        assert_eq!(reason.last(), Some(&"line 25"));
    }

    #[test]
    fn hook_failure_reason_returns_short_log_whole() {
        assert_eq!(hook_failure_reason("a\nb\n"), vec!["a", "b"]);
        assert!(hook_failure_reason("").is_empty());
    }

    fn probe(http: Option<&str>, tcp: Option<&str>, command: Option<&[&str]>) -> ReadinessProbe {
        ReadinessProbe {
            http: http.map(str::to_string),
            http_status: None,
            tcp: tcp.map(str::to_string),
            command: command.map(|c| c.iter().map(|s| s.to_string()).collect()),
            timeout_secs: 5,
        }
    }

    #[test]
    fn local_probe_port_reads_local_tcp_targets() {
        assert_eq!(
            local_probe_port(&probe(None, Some("127.0.0.1:13310"), None)),
            Some(13310)
        );
        assert_eq!(
            local_probe_port(&probe(None, Some("localhost:9000"), None)),
            Some(9000)
        );
        assert_eq!(
            local_probe_port(&probe(None, Some(":9001"), None)),
            Some(9001)
        );
    }

    #[test]
    fn local_probe_port_reads_local_http_targets() {
        let p = probe(Some("http://127.0.0.1:13188/health"), None, None);
        assert_eq!(local_probe_port(&p), Some(13188));
        let p = probe(Some("http://LocalHost:8080?x=1"), None, None);
        assert_eq!(local_probe_port(&p), Some(8080));
        let p = probe(Some("http://127.0.0.1/"), None, None);
        assert_eq!(local_probe_port(&p), Some(80));
        let p = probe(Some("https://localhost/"), None, None);
        assert_eq!(local_probe_port(&p), Some(443));
    }

    #[test]
    fn local_probe_port_skips_remote_hosts_and_command_probes() {
        assert_eq!(
            local_probe_port(&probe(None, Some("10.0.0.5:9000"), None)),
            None
        );
        let p = probe(Some("http://example.com:8080/"), None, None);
        assert_eq!(local_probe_port(&p), None);
        let p = probe(None, None, Some(&["echoscu", "127.0.0.1", "11112"]));
        assert_eq!(local_probe_port(&p), None);
        assert_eq!(
            local_probe_port(&probe(None, Some("127.0.0.1:notaport"), None)),
            None
        );
    }

    fn service_config(service_toml: &str) -> TestConfig {
        parse(&format!(
            r#"
[harmony]
config = "config.toml"

[harmony.readiness]
tcp = "127.0.0.1:8080"

{}
"#,
            service_toml
        ))
    }

    #[test]
    fn service_port_to_check_covers_command_and_harmony_config_services() {
        let cfg = service_config(
            r#"
[[service]]
name = "backend"
command = ["python3", "-m", "http.server", "12388"]
[service.readiness]
http = "http://127.0.0.1:12388/"

[[service]]
name = "node-b"
harmony_config = "nodes/node-b/config.toml"
[service.readiness]
tcp = "127.0.0.1:13310"
"#,
        );
        assert_eq!(service_port_to_check(&cfg.service[0]), Some(12388));
        assert_eq!(service_port_to_check(&cfg.service[1]), Some(13310));
    }

    #[test]
    fn service_port_to_check_skips_mocks_docker_and_portless_probes() {
        let cfg = service_config(
            r#"
[[service]]
name = "mock"
mock = "webhook"
mock_port = 12001
[service.readiness]
http = "http://127.0.0.1:12001/_htest/received"

[[service]]
name = "orthanc"
docker_image = "orthancteam/orthanc"
docker_name = "harmony-orthanc"
[service.readiness]
http = "http://127.0.0.1:11180/system"

[[service]]
name = "cmd-probe"
command = ["./server"]
[service.readiness]
command = ["true"]

[[service]]
name = "no-probe"
command = ["./server"]
"#,
        );
        for service in &cfg.service {
            assert_eq!(
                service_port_to_check(service),
                None,
                "service '{}'",
                service.name
            );
        }
    }

    #[test]
    fn ensure_port_free_refuses_busy_port() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();

        let err = ensure_port_free(port, "service 'backend'")
            .expect_err("a port with a listener must be refused");
        let msg = err.to_string();
        assert!(
            msg.contains(&format!(
                "Port {} needed by service 'backend' is already in use",
                port
            )),
            "got: {}",
            msg
        );
        // No "released port is free" check: tests run in parallel and
        // another one can take the ephemeral port as soon as it is dropped.
        drop(listener);
    }

    /// A scratch pipeline directory holding only a `test.toml`. Removed on drop.
    struct ScratchPipeline(PathBuf);

    impl ScratchPipeline {
        fn new(test_toml: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("htest-runner-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create scratch pipeline dir");
            std::fs::write(dir.join("test.toml"), test_toml).expect("write test.toml");
            Self(dir)
        }
    }

    impl Drop for ScratchPipeline {
        fn drop(&mut self) {
            // Best-effort cleanup of a temp dir; a leftover is harmless.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Run a scratch pipeline and return its error. Harmony must never be
    /// reached, so the binary path is deliberately invalid.
    async fn run_expecting_error(pipeline: &ScratchPipeline) -> String {
        let result = run_pipeline(
            "scratch",
            &pipeline.0,
            &pipeline.0,
            "/nonexistent/harmony",
            &pipeline.0,
            false,
        )
        .await;
        match result {
            Ok(_) => panic!("run_pipeline should fail before Harmony starts"),
            Err(e) => e.to_string(),
        }
    }

    #[tokio::test]
    async fn run_refuses_command_service_whose_port_is_busy() {
        let stand_in = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stand-in");
        let port = stand_in.local_addr().expect("addr").port();
        let pipeline = ScratchPipeline::new(&format!(
            r#"
[harmony]
config = "config.toml"
[harmony.readiness]
tcp = "127.0.0.1:1"

[[service]]
name = "backend"
command = ["sh", "-c", "sleep 30"]
[service.readiness]
tcp = "127.0.0.1:{}"
timeout_secs = 5
"#,
            port
        ));

        let err = run_expecting_error(&pipeline).await;
        assert!(
            err.contains(&format!(
                "Port {} needed by service 'backend' is already in use",
                port
            )),
            "got: {}",
            err
        );
    }

    #[tokio::test]
    async fn run_fails_when_service_exits_during_readiness() {
        let pipeline = ScratchPipeline::new(
            r#"
[harmony]
config = "config.toml"
[harmony.readiness]
tcp = "127.0.0.1:1"

[[service]]
name = "backend"
command = ["sh", "-c", "exit 2"]
[service.readiness]
command = ["true"]
timeout_secs = 5
"#,
        );

        let err = run_expecting_error(&pipeline).await;
        assert!(
            err.contains(
                "Service 'backend' readiness failed: 'backend' exited before it became ready"
            ),
            "got: {}",
            err
        );
        assert!(err.contains("Check logs: "), "got: {}", err);
        assert!(err.contains("backend.log"), "got: {}", err);
    }

    #[tokio::test]
    async fn run_refuses_pipeline_with_missing_prerequisite() {
        let pipeline = ScratchPipeline::new(
            r#"
[[requires]]
command = ["sh", "-c", "echo 'No module named pydicom' >&2; exit 1"]
message = "pydicom is not installed. Run: pip install pydicom"

[[requires]]
command = ["htest-no-such-binary-xyz"]

[harmony]
config = "config.toml"
[harmony.readiness]
tcp = "127.0.0.1:1"

[[service]]
name = "never-started"
command = ["sh", "-c", "touch started; sleep 30"]
"#,
        );

        let err = run_expecting_error(&pipeline).await;
        assert_eq!(
            err,
            "Prerequisites missing for 'scratch': pydicom is not installed. Run: pip install pydicom; `htest-no-such-binary-xyz` failed"
        );
        assert!(!pipeline.0.join("started").exists(), "services must not start");
    }
}
