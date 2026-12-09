#![allow(dead_code)] // Public API fields used progressively as test.toml files are added

/// htest — Harmony example pipeline test runner.
///
/// Usage:
///   htest run <pipeline-id>          Run a single pipeline's tests
///   htest run --all                  Run all pipelines with test.toml
///   htest list                       List available pipelines
///   htest check <id>... | --all      Check [[requires]] prerequisites
///
/// The examples directory is resolved in this order:
///   1. --examples-dir CLI flag
///   2. HARMONY_EXAMPLES_DIR environment variable
///   3. ../  relative to htest binary (i.e. the harmony-examples root)

mod config;
mod http;
mod lint;
mod mocks;
mod prereq;
mod process;
mod readiness;
mod report;
mod runner;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use clap::{Parser, Subcommand};
use colored::Colorize;

#[derive(Parser)]
#[command(name = "htest", about = "Harmony pipeline test runner", version)]
struct Cli {
    /// Path to the harmony-examples directory.
    #[arg(long, env = "HARMONY_EXAMPLES_DIR")]
    examples_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run tests for one or all pipelines.
    Run {
        /// Pipeline ID (directory name under pipelines/). Omit with --all to run everything.
        pipeline_id: Option<String>,

        /// Run all pipelines that have a test.toml.
        #[arg(long)]
        all: bool,

        /// Continue after a pipeline failure when running --all.
        #[arg(long)]
        keep_going: bool,

        /// Strict mode is on by default. It rejects any test whose `status`
        /// list mixes a 2xx with a 4xx or 5xx, before any service starts.
        /// This flag is accepted so existing commands keep working.
        #[arg(long, conflicts_with = "no_strict")]
        strict: bool,

        /// Turn strict mode off.
        #[arg(long)]
        no_strict: bool,

        /// Emit a machine-readable JSON array of per-pipeline results instead
        /// of the human batch summary. Only meaningful with --all.
        #[arg(long)]
        json: bool,
    },

    /// Check the `[[requires]]` prerequisites of pipelines without running them.
    ///
    /// Exits 0 when every prerequisite is met, 1 when any is missing (the
    /// report is still printed), and 2 for usage errors such as an unknown
    /// pipeline or an unreadable test.toml.
    Check {
        /// Pipeline IDs (directory names under pipelines/).
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        ids: Vec<String>,

        /// Check every pipeline that has a test.toml.
        #[arg(long)]
        all: bool,

        /// Print a JSON array of `{id, ok, failures}` instead of the report.
        #[arg(long)]
        json: bool,
    },

    /// List all pipelines that have a test.toml.
    List {
        /// Emit a machine-readable JSON array of pipelines instead of the
        /// human-readable listing.
        #[arg(long)]
        json: bool,
    },

    /// Statically lint pipelines.json + every test.toml for host-port conflicts.
    ///
    /// Exits 1 when two examples bind the same host port, 0 otherwise.
    /// Warnings (missing `port_block`, port outside declared block) print but
    /// do not affect the exit code.
    Lint,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    let examples_dir = match resolve_examples_dir(cli.examples_dir.as_deref()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            // `check` reserves exit 1 for "prerequisites missing", so a
            // setup error there must not look like a check result.
            return if matches!(cli.command, Commands::Check { .. }) {
                ExitCode::from(USAGE_ERROR)
            } else {
                ExitCode::FAILURE
            };
        }
    };

    match cli.command {
        Commands::List { json } => run_list(&examples_dir, json),

        Commands::Lint => run_lint(&examples_dir),

        Commands::Check { ids, all, json } => run_check(&examples_dir, &ids, all, json).await,

        Commands::Run { pipeline_id, all, keep_going, strict: _, no_strict, json } => {
            let strict = !no_strict;
            if all {
                // Always continue past failures when running all — the batch summary
                // shows the full picture. --keep-going has no effect here.
                let _ = keep_going;
                run_all(&examples_dir, strict, json).await
            } else if let Some(id) = pipeline_id {
                if json {
                    eprintln!(
                        "{} --json requires --all",
                        "error:".red().bold()
                    );
                    return ExitCode::FAILURE;
                }
                run_one(&id, &examples_dir, strict).await
            } else {
                eprintln!("{} Provide a pipeline ID or --all", "error:".red().bold());
                ExitCode::FAILURE
            }
        }
    }
}

/// Handle `htest list` and `htest list --json`.
///
/// Human mode prints one pipeline per line, appending `skip: "<reason>"`
/// for skipped examples. JSON mode emits a single top-level array where
/// each entry carries `id`, `skipped`, and `skip_reason` — a stable schema
/// the harmony-runner and downstream tooling can rely on.
fn run_list(examples_dir: &Path, json: bool) -> ExitCode {
    let pipelines = runner::discover_pipelines(examples_dir);

    // Read each pipeline's test.toml so we can surface skip metadata. A parse
    // failure is a hard error in JSON mode (so machine callers do not silently
    // lose an entry); in human mode we degrade to a printed warning and mark
    // the entry as non-skipped, since `htest run` will re-parse and report the
    // real error with full context.
    let mut entries: Vec<serde_json::Value> = Vec::new();
    let mut hard_error = false;

    if !json && !pipelines.is_empty() {
        println!("Available pipelines:");
    }

    for (id, dir) in &pipelines {
        let test_toml = dir.join("test.toml");
        let (skipped, skip_reason) = match std::fs::read_to_string(&test_toml) {
            Ok(raw) => match toml::from_str::<config::TestConfig>(&raw) {
                Ok(cfg) => match cfg.skip {
                    Some(s) => (true, Some(s.reason)),
                    None => (false, None),
                },
                Err(e) => {
                    if json {
                        eprintln!(
                            "{} failed to parse {}: {}",
                            "error:".red().bold(),
                            test_toml.display(),
                            e
                        );
                        hard_error = true;
                    } else {
                        eprintln!(
                            "{} {}: {}",
                            "warn:".yellow().bold(),
                            test_toml.display(),
                            e
                        );
                    }
                    (false, None)
                }
            },
            Err(e) => {
                eprintln!(
                    "{} could not read {}: {}",
                    "error:".red().bold(),
                    test_toml.display(),
                    e
                );
                hard_error = true;
                (false, None)
            }
        };

        if json {
            entries.push(list_entry_json(id, skipped, skip_reason.as_deref()));
        } else if skipped {
            let reason = skip_reason.as_deref().unwrap_or("");
            println!("  {}  skip: \"{}\"", id, reason);
        } else {
            println!("  {}", id);
        }
    }

    if json {
        match serde_json::to_string_pretty(&entries) {
            Ok(s) => println!("{}", s),
            Err(e) => {
                eprintln!("{} failed to serialize JSON: {}", "error:".red().bold(), e);
                return ExitCode::FAILURE;
            }
        }
        return if hard_error { ExitCode::FAILURE } else { ExitCode::SUCCESS };
    }

    if pipelines.is_empty() {
        println!("No pipelines with test.toml found under {}", examples_dir.display());
    }
    if hard_error { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Exit code for `htest check` usage errors, matching clap's own.
const USAGE_ERROR: u8 = 2;

/// Handle `htest check`.
///
/// Resolves the selected pipelines the way `htest run` does: an ID is the
/// folder `pipelines/<id>`, and `--all` is every folder with a test.toml.
/// Every target is resolved and parsed before any command runs, so a usage
/// error never leaves a half-printed report.
async fn run_check(examples_dir: &Path, ids: &[String], all: bool, json: bool) -> ExitCode {
    let targets = if all {
        runner::discover_pipelines(examples_dir)
    } else {
        ids.iter()
            .map(|id| (id.clone(), examples_dir.join("pipelines").join(id)))
            .collect()
    };

    let mut loaded: Vec<(String, PathBuf, Vec<config::Requirement>)> = Vec::new();
    for (id, dir) in targets {
        match load_requirements(&id, &dir) {
            Ok(requirements) => loaded.push((id, dir, requirements)),
            Err(e) => {
                eprintln!("{} {}", "error:".red().bold(), e);
                return ExitCode::from(USAGE_ERROR);
            }
        }
    }

    let mut reports = Vec::new();
    for (id, dir, requirements) in &loaded {
        reports.push(prereq::check_pipeline(id, dir, requirements, prereq::DEFAULT_TIMEOUT).await);
    }

    if json {
        let rendered = prereq::reports_json(&reports).and_then(|v| serde_json::to_string_pretty(&v));
        match rendered {
            Ok(s) => println!("{}", s),
            Err(e) => {
                eprintln!("{} failed to serialize JSON: {}", "error:".red().bold(), e);
                return ExitCode::FAILURE;
            }
        }
    } else {
        prereq::print_reports(&reports);
    }

    if reports.iter().all(|r| r.ok) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Read and parse one pipeline's test.toml and return its requirements.
fn load_requirements(id: &str, dir: &Path) -> Result<Vec<config::Requirement>, String> {
    let test_toml = dir.join("test.toml");
    if !test_toml.is_file() {
        return Err(format!(
            "pipeline '{}' has no test.toml at {}",
            id,
            test_toml.display()
        ));
    }
    let raw = std::fs::read_to_string(&test_toml)
        .map_err(|e| format!("could not read {}: {}", test_toml.display(), e))?;
    let cfg: config::TestConfig = toml::from_str(&raw)
        .map_err(|e| format!("failed to parse test.toml for '{}': {}", id, e))?;
    Ok(cfg.requires)
}

/// Build the JSON object emitted for a single pipeline in `htest list --json`.
///
/// Exposed as a pure helper so the on-disk stable schema (`id`, `skipped`,
/// `skip_reason`) can be unit-tested without walking a real examples tree.
fn list_entry_json(id: &str, skipped: bool, skip_reason: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "skipped": skipped,
        "skip_reason": skip_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed_no_strict(args: &[&str]) -> Result<bool, clap::Error> {
        let cli = Cli::try_parse_from(args)?;
        match cli.command {
            Commands::Run { no_strict, .. } => Ok(no_strict),
            _ => panic!("expected the run subcommand"),
        }
    }

    #[test]
    fn run_is_strict_by_default() {
        assert!(!parsed_no_strict(&["htest", "run", "--all"]).unwrap());
        assert!(!parsed_no_strict(&["htest", "run", "--all", "--strict"]).unwrap());
    }

    #[test]
    fn no_strict_turns_strict_mode_off() {
        assert!(parsed_no_strict(&["htest", "run", "basic-echo", "--no-strict"]).unwrap());
    }

    #[test]
    fn strict_and_no_strict_conflict() {
        assert!(parsed_no_strict(&["htest", "run", "--all", "--strict", "--no-strict"]).is_err());
    }

    #[test]
    fn check_accepts_several_ids_and_json() {
        let cli = Cli::try_parse_from(["htest", "check", "dicomweb", "basic-echo", "--json"]).unwrap();
        match cli.command {
            Commands::Check { ids, all, json } => {
                assert_eq!(ids, vec!["dicomweb", "basic-echo"]);
                assert!(!all);
                assert!(json);
            }
            _ => panic!("expected the check subcommand"),
        }
    }

    #[test]
    fn check_requires_ids_or_all_but_not_both() {
        assert!(Cli::try_parse_from(["htest", "check", "--all"]).is_ok());
        let none = Cli::try_parse_from(["htest", "check"]).err().expect("needs a selector");
        assert_eq!(none.exit_code(), 2);
        let both = Cli::try_parse_from(["htest", "check", "x", "--all"]).err().expect("conflict");
        assert_eq!(both.exit_code(), 2);
    }

    #[test]
    fn load_requirements_rejects_missing_test_toml() {
        let dir = std::env::temp_dir().join(format!("htest-main-{}", uuid::Uuid::new_v4()));
        let err = load_requirements("nope", &dir).unwrap_err();
        assert!(err.contains("has no test.toml"), "got: {}", err);
    }

    #[test]
    fn list_entry_json_marks_skip_and_carries_reason() {
        let value = list_entry_json("santas-workshop", true, Some("Illustrative example only"));
        assert_eq!(value["id"], "santas-workshop");
        assert_eq!(value["skipped"], true);
        assert_eq!(value["skip_reason"], "Illustrative example only");
    }

    #[test]
    fn list_entry_json_uses_null_skip_reason_when_not_skipped() {
        let value = list_entry_json("basic-echo", false, None);
        assert_eq!(value["id"], "basic-echo");
        assert_eq!(value["skipped"], false);
        // Skip reason is JSON null (not an empty string, not missing) so
        // machine consumers get a stable three-shape signal.
        assert!(value["skip_reason"].is_null());
        // Guard against schema drift: exactly the three documented fields.
        let obj = value.as_object().expect("json object");
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, vec!["id", "skip_reason", "skipped"]);
    }
}

async fn run_one(pipeline_id: &str, examples_dir: &Path, strict: bool) -> ExitCode {
    let pipeline_dir = examples_dir.join("pipelines").join(pipeline_id);
    if !pipeline_dir.exists() {
        eprintln!(
            "{} Pipeline directory not found: {}",
            "error:".red().bold(),
            pipeline_dir.display()
        );
        return ExitCode::FAILURE;
    }

    let harmony_bin = match process::resolve_harmony_bin(examples_dir).await {
        Ok(bin) => bin,
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            return ExitCode::FAILURE;
        }
    };

    let hooks_dir = match resolve_hooks_dir(examples_dir) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            return ExitCode::FAILURE;
        }
    };

    match runner::run_pipeline(pipeline_id, &pipeline_dir, examples_dir, &harmony_bin, &hooks_dir, strict).await {
        Ok(outcome) => {
            if outcome.passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            ExitCode::FAILURE
        }
    }
}

async fn run_all(examples_dir: &Path, strict: bool, json: bool) -> ExitCode {
    let pipelines = runner::discover_pipelines(examples_dir);

    if pipelines.is_empty() {
        if json {
            println!("[]");
        } else {
            println!("No pipelines with test.toml found.");
        }
        return ExitCode::SUCCESS;
    }

    // Build the harmony binary once, before any pipeline runs.
    let harmony_bin = match process::resolve_harmony_bin(examples_dir).await {
        Ok(bin) => bin,
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            return ExitCode::FAILURE;
        }
    };

    let hooks_dir = match resolve_hooks_dir(examples_dir) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            return ExitCode::FAILURE;
        }
    };

    // Each row is (id, BatchStatus, skip_reason). skip_reason is Some only for
    // Skipped rows; the JSON emitter uses it to fill `skip_reason` while other
    // statuses report null. Any_failed only counts BatchStatus::Failed —
    // skipped is not failure.
    let mut batch_results: Vec<(String, report::BatchStatus, Option<String>)> = Vec::new();
    let mut any_failed = false;

    // We need owned strings for the batch; collect IDs first.
    let owned: Vec<(String, PathBuf)> = pipelines;

    for (id, dir) in &owned {
        match runner::run_pipeline(id, dir, examples_dir, &harmony_bin, &hooks_dir, strict).await {
            Ok(outcome) => {
                let status = if outcome.skipped {
                    report::BatchStatus::Skipped
                } else if outcome.passed {
                    report::BatchStatus::Passed
                } else {
                    report::BatchStatus::Failed
                };
                if status == report::BatchStatus::Failed {
                    any_failed = true;
                }
                batch_results.push((id.clone(), status, outcome.skip_reason));
            }
            Err(e) => {
                eprintln!("{} Pipeline '{}' error: {}", "error:".red().bold(), id, e);
                batch_results.push((id.clone(), report::BatchStatus::Failed, None));
                any_failed = true;
            }
        }
    }

    if json {
        let out: Vec<serde_json::Value> = batch_results
            .iter()
            .map(|(id, status, skip_reason)| {
                serde_json::json!({
                    "id": id,
                    "passed": matches!(status, report::BatchStatus::Passed | report::BatchStatus::Skipped),
                    "skipped": matches!(status, report::BatchStatus::Skipped),
                    "skip_reason": skip_reason,
                })
            })
            .collect();
        match serde_json::to_string_pretty(&out) {
            Ok(s) => println!("{}", s),
            Err(e) => {
                eprintln!("{} failed to serialize JSON: {}", "error:".red().bold(), e);
                return ExitCode::FAILURE;
            }
        }
    } else {
        let view: Vec<(&str, report::BatchStatus)> = batch_results
            .iter()
            .map(|(id, status, _)| (id.as_str(), *status))
            .collect();
        report::print_batch_summary(&view);
    }

    if any_failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Run `htest lint` — static, no processes spawned.
///
/// Reads `pipelines.json` and every discovered `pipelines/<id>/test.toml`,
/// collects host-facing ports, and prints findings. Exit code semantics:
///   * 0 — no duplicate host ports across examples.
///   * 1 — one or more `DuplicatePort` findings. Warnings alone never fail.
fn run_lint(examples_dir: &Path) -> ExitCode {
    let pipelines_json = examples_dir.join("pipelines.json");
    let registry = match lint::read_registry(&pipelines_json) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{} {}", "error:".red().bold(), e);
            return ExitCode::FAILURE;
        }
    };

    // Two catalog entries may share one pipeline directory (e.g. the pair
    // au-erequesting-http-to-fhir + au-erequesting-fhir-to-http both point at
    // pipelines/au-erequesting). Loading each entry independently would double-
    // count the same test.toml's port bindings and fire a spurious DuplicatePort
    // finding. Dedupe by canonical pipeline directory. When two entries share a
    // directory, prefer the one that declares a port_block so the block is
    // honoured; otherwise the first entry in alphabetical (BTreeMap) order wins.
    let mut inputs: Vec<lint::ExampleInput> = Vec::new();
    let mut seen_dirs: std::collections::HashMap<PathBuf, usize> =
        std::collections::HashMap::new();
    for (id, entry) in &registry {
        let dir = examples_dir.join("pipelines").join(&entry.directory);
        let canonical = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if let Some(&existing_idx) = seen_dirs.get(&canonical) {
            // Already have an input for this directory. Upgrade it if the new
            // entry has a port_block and the existing one does not.
            if inputs[existing_idx].port_block.is_none() && entry.port_block.is_some() {
                match lint::load_example(id, &dir, entry.port_block) {
                    Ok(Some(input)) => inputs[existing_idx] = input,
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("{} {}", "error:".red().bold(), e);
                        return ExitCode::FAILURE;
                    }
                }
            }
            continue;
        }
        match lint::load_example(id, &dir, entry.port_block) {
            Ok(Some(input)) => {
                seen_dirs.insert(canonical, inputs.len());
                inputs.push(input);
            }
            Ok(None) => continue, // no test.toml — out of scope for the lint
            Err(e) => {
                eprintln!("{} {}", "error:".red().bold(), e);
                return ExitCode::FAILURE;
            }
        }
    }

    let findings = lint::run_lint(&inputs);

    let mut errors = 0usize;
    let mut warnings = 0usize;

    for finding in &findings {
        match finding {
            lint::Finding::DuplicatePort { port, example_a, example_b } => {
                errors += 1;
                eprintln!(
                    "{} port {} bound by both '{}' and '{}'",
                    "error:".red().bold(),
                    port,
                    example_a,
                    example_b
                );
            }
            lint::Finding::PortOutsideBlock { example_id, port, block } => {
                warnings += 1;
                eprintln!(
                    "{} '{}' binds port {} outside declared block {}-{}",
                    "warn:".yellow().bold(),
                    example_id,
                    port,
                    block.start,
                    block.end
                );
            }
            lint::Finding::NoPortBlock { example_id } => {
                warnings += 1;
                eprintln!(
                    "{} '{}' has no port_block in pipelines.json",
                    "warn:".yellow().bold(),
                    example_id
                );
            }
        }
    }

    if errors == 0 && warnings == 0 {
        println!("{} no port conflicts across {} example(s)", "ok:".green().bold(), inputs.len());
    } else {
        eprintln!(
            "\n{} errors, {} warnings across {} example(s)",
            errors, warnings, inputs.len()
        );
    }

    if errors > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Resolve the shared htest hook library directory.
///
/// The library lives at `<examples_dir>/htest/hooks/` and is checked into the
/// repository alongside the htest source. We do not search PATH — the caller
/// has already anchored `examples_dir` to a known checkout.
fn resolve_hooks_dir(examples_dir: &Path) -> anyhow::Result<PathBuf> {
    let dir = examples_dir.join("htest").join("hooks");
    if !dir.is_dir() {
        anyhow::bail!(
            "htest hooks directory not found at {}. \
             Expected the shared hook library at <examples>/htest/hooks/lib.sh.",
            dir.display()
        );
    }
    let lib = dir.join("lib.sh");
    if !lib.is_file() {
        anyhow::bail!(
            "htest hook library not found at {}. \
             The shared hook library must exist before hooks can source it.",
            lib.display()
        );
    }
    Ok(dir)
}

fn resolve_examples_dir(arg: Option<&Path>) -> anyhow::Result<PathBuf> {
    // 1. CLI flag / env var
    if let Some(p) = arg {
        let canonical = p.canonicalize()
            .map_err(|e| anyhow::anyhow!("examples-dir '{}': {}", p.display(), e))?;
        return Ok(canonical);
    }

    // 2. Relative to the binary: binary lives at <examples>/htest/target/*/htest,
    //    so walk up until we find pipelines.json.
    if let Ok(exe) = std::env::current_exe() {
        let mut candidate = exe.as_path();
        for _ in 0..6 {
            if candidate.join("pipelines.json").exists() {
                return Ok(candidate.to_path_buf());
            }
            match candidate.parent() {
                Some(p) => candidate = p,
                None => break,
            }
        }
    }

    // 3. Current working directory
    let cwd = std::env::current_dir()?;
    if cwd.join("pipelines.json").exists() {
        return Ok(cwd);
    }

    Err(anyhow::anyhow!(
        "Could not find harmony-examples directory. \
         Use --examples-dir or set HARMONY_EXAMPLES_DIR."
    ))
}
