/// Prerequisite checks declared by `[[requires]]` in a pipeline's test.toml.
///
/// Each requirement is a command that must exit 0, such as
/// `python3 -c "import pydicom"`. `htest check` runs them and reports the
/// result; `htest run` runs them first and refuses to start a pipeline whose
/// prerequisites are missing. Harmony Runner parses the JSON form, so the
/// shape of `PrereqReport` is a contract: `{"id", "ok", "failures":
/// [{"command": [..], "message", "detail"}]}`.
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use colored::Colorize;
use serde::Serialize;
use tokio::process::Command;

use crate::config::Requirement;

/// How long one requirement command may run before it counts as failed.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// How many trailing output lines a failure keeps as its detail.
const DETAIL_LINES: usize = 20;

/// One requirement that did not pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrereqFailure {
    /// The command as declared, one element per argv entry.
    pub command: Vec<String>,
    /// The test.toml's explanation. Empty when none was given.
    pub message: String,
    /// The end of the command's output, or why it could not run.
    pub detail: String,
}

/// The check result for one pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrereqReport {
    /// Pipeline directory name under `pipelines/`.
    pub id: String,
    pub ok: bool,
    pub failures: Vec<PrereqFailure>,
}

/// Run every requirement of one pipeline, in order, and collect failures.
///
/// Side effect: spawns each declared command from `pipeline_dir`.
pub async fn check_pipeline(
    id: &str,
    pipeline_dir: &Path,
    requirements: &[Requirement],
    timeout: Duration,
) -> PrereqReport {
    let mut failures = Vec::new();
    for requirement in requirements {
        if let Some(failure) = check_requirement(requirement, pipeline_dir, timeout).await {
            failures.push(failure);
        }
    }
    PrereqReport {
        id: id.to_string(),
        ok: failures.is_empty(),
        failures,
    }
}

/// Run one requirement. Returns `None` when it exits 0.
///
/// The command runs without a shell and with stdin closed, so a tool that
/// waits for input cannot hang the check. A command still running after
/// `timeout` is killed (`kill_on_drop`) and reported as failed.
pub async fn check_requirement(
    requirement: &Requirement,
    pipeline_dir: &Path,
    timeout: Duration,
) -> Option<PrereqFailure> {
    let fail = |detail: String| PrereqFailure {
        command: requirement.command.clone(),
        message: requirement.message.clone(),
        detail,
    };

    // Config parsing guarantees a non-empty command; guard anyway so an
    // internally built Requirement cannot panic here.
    let Some((program, args)) = requirement.command.split_first() else {
        return Some(fail("empty command".to_string()));
    };

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(pipeline_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    match tokio::time::timeout(timeout, cmd.output()).await {
        Err(_) => Some(fail(format!("timed out after {}s", timeout.as_secs_f64()))),
        Ok(Err(e)) => Some(fail(format!("could not run '{}': {}", program, e))),
        Ok(Ok(output)) if output.status.success() => None,
        Ok(Ok(output)) => {
            let stderr = tail(&String::from_utf8_lossy(&output.stderr), DETAIL_LINES);
            let detail = if !stderr.is_empty() {
                stderr
            } else {
                let stdout = tail(&String::from_utf8_lossy(&output.stdout), DETAIL_LINES);
                if stdout.is_empty() {
                    format!("exited with {}", output.status)
                } else {
                    stdout
                }
            };
            Some(fail(detail))
        }
    }
}

/// The last `lines` lines of `text`, after trimming surrounding whitespace. Pure.
fn tail(text: &str, lines: usize) -> String {
    let trimmed = text.trim();
    let all: Vec<&str> = trimmed.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

/// The JSON array `htest check --json` prints. Pure.
pub fn reports_json(reports: &[PrereqReport]) -> serde_json::Result<serde_json::Value> {
    serde_json::to_value(reports)
}

/// Describe one failure as indented lines for human output. Pure.
pub fn describe_failure(failure: &PrereqFailure) -> Vec<String> {
    let mut lines = vec![format!("`{}` failed", failure.command.join(" "))];
    if !failure.message.is_empty() {
        lines.push(failure.message.clone());
    }
    for line in failure.detail.lines() {
        lines.push(format!("  {}", line));
    }
    lines
}

/// Print the human-readable `htest check` report.
pub fn print_reports(reports: &[PrereqReport]) {
    for report in reports {
        if report.ok {
            println!("  {}  {}", "✓".green().bold(), report.id);
            continue;
        }
        println!("  {}  {}", "✗".red().bold(), report.id.bold());
        for failure in &report.failures {
            for (i, line) in describe_failure(failure).iter().enumerate() {
                let text = if i == 0 { line.red().to_string() } else { line.dimmed().to_string() };
                println!("       {}", text);
            }
        }
    }
    let failed = reports.iter().filter(|r| !r.ok).count();
    println!();
    if failed == 0 {
        println!("{} all prerequisites met for {} pipeline(s)", "ok:".green().bold(), reports.len());
    } else {
        println!(
            "{} {} of {} pipeline(s) have missing prerequisites",
            "error:".red().bold(),
            failed,
            reports.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requirement(command: &[&str], message: &str) -> Requirement {
        Requirement {
            command: command.iter().map(|s| s.to_string()).collect(),
            message: message.to_string(),
        }
    }

    fn here() -> std::path::PathBuf {
        std::env::temp_dir()
    }

    #[tokio::test]
    async fn passing_command_has_no_failure() {
        let req = requirement(&["sh", "-c", "exit 0"], "");
        assert_eq!(check_requirement(&req, &here(), DEFAULT_TIMEOUT).await, None);
    }

    #[tokio::test]
    async fn failing_command_keeps_message_and_stderr_tail() {
        let req = requirement(
            &["sh", "-c", "echo noise; echo first >&2; echo 'No module named pydicom' >&2; exit 1"],
            "pydicom is not installed. Run: pip install pydicom",
        );
        let failure = check_requirement(&req, &here(), DEFAULT_TIMEOUT)
            .await
            .expect("non-zero exit must fail");
        assert_eq!(failure.command, req.command);
        assert_eq!(failure.message, "pydicom is not installed. Run: pip install pydicom");
        assert_eq!(failure.detail, "first\nNo module named pydicom");
    }

    #[tokio::test]
    async fn failing_command_without_stderr_falls_back_to_stdout_then_status() {
        let req = requirement(&["sh", "-c", "echo only-stdout; exit 3"], "");
        let failure = check_requirement(&req, &here(), DEFAULT_TIMEOUT).await.unwrap();
        assert_eq!(failure.detail, "only-stdout");

        let silent = requirement(&["sh", "-c", "exit 4"], "");
        let failure = check_requirement(&silent, &here(), DEFAULT_TIMEOUT).await.unwrap();
        assert!(failure.detail.contains('4'), "got: {}", failure.detail);
    }

    #[tokio::test]
    async fn slow_command_times_out() {
        let req = requirement(&["sleep", "5"], "slow tool");
        let started = std::time::Instant::now();
        let failure = check_requirement(&req, &here(), Duration::from_millis(200))
            .await
            .expect("timeout must fail");
        assert!(started.elapsed() < Duration::from_secs(4), "timeout did not stop the command");
        assert!(failure.detail.starts_with("timed out after"), "got: {}", failure.detail);
        assert_eq!(failure.message, "slow tool");
    }

    #[tokio::test]
    async fn missing_binary_reports_spawn_error() {
        let req = requirement(&["htest-no-such-binary-xyz"], "install it");
        let failure = check_requirement(&req, &here(), DEFAULT_TIMEOUT).await.unwrap();
        assert!(
            failure.detail.starts_with("could not run 'htest-no-such-binary-xyz'"),
            "got: {}",
            failure.detail
        );
    }

    #[tokio::test]
    async fn command_runs_from_the_pipeline_folder() {
        let dir = std::env::temp_dir().join(format!("htest-prereq-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("marker"), "").unwrap();
        let req = requirement(&["test", "-f", "marker"], "");
        let result = check_requirement(&req, &dir, DEFAULT_TIMEOUT).await;
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, None);
    }

    #[tokio::test]
    async fn check_pipeline_collects_every_failure() {
        let reqs = vec![
            requirement(&["sh", "-c", "exit 0"], ""),
            requirement(&["sh", "-c", "exit 1"], "a"),
            requirement(&["htest-no-such-binary-xyz"], "b"),
        ];
        let report = check_pipeline("dicomweb", &here(), &reqs, DEFAULT_TIMEOUT).await;
        assert!(!report.ok);
        assert_eq!(report.failures.len(), 2);
        assert_eq!(report.failures[0].message, "a");
        assert_eq!(report.failures[1].message, "b");

        let empty = check_pipeline("basic-echo", &here(), &[], DEFAULT_TIMEOUT).await;
        assert!(empty.ok);
        assert!(empty.failures.is_empty());
    }

    #[test]
    fn json_matches_the_runner_contract() {
        let reports = vec![
            PrereqReport {
                id: "dicomweb".into(),
                ok: false,
                failures: vec![PrereqFailure {
                    command: vec!["python3".into(), "-c".into(), "import pydicom".into()],
                    message: "pydicom is not installed. Run: pip install pydicom".into(),
                    detail: "ModuleNotFoundError: No module named 'pydicom'".into(),
                }],
            },
            PrereqReport { id: "basic-echo".into(), ok: true, failures: vec![] },
        ];
        let value = reports_json(&reports).expect("serializes");
        assert_eq!(
            value,
            serde_json::json!([
                {"id": "dicomweb", "ok": false, "failures": [{
                    "command": ["python3", "-c", "import pydicom"],
                    "message": "pydicom is not installed. Run: pip install pydicom",
                    "detail": "ModuleNotFoundError: No module named 'pydicom'"
                }]},
                {"id": "basic-echo", "ok": true, "failures": []}
            ])
        );
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail("a\nb\nc\n", 2), "b\nc");
        assert_eq!(tail("  \n", 2), "");
        assert_eq!(tail("one", 5), "one");
    }

    #[test]
    fn describe_failure_lists_command_message_and_detail() {
        let failure = PrereqFailure {
            command: vec!["python3".into(), "-c".into(), "import pydicom".into()],
            message: "install pydicom".into(),
            detail: "line1\nline2".into(),
        };
        assert_eq!(
            describe_failure(&failure),
            vec!["`python3 -c import pydicom` failed", "install pydicom", "  line1", "  line2"]
        );
    }
}
