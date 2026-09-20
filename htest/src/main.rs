#![allow(dead_code)] // Public API fields used progressively as test.toml files are added

/// htest — Harmony example pipeline test runner.
///
/// Usage:
///   htest run <pipeline-id>          Run a single pipeline's tests
///   htest run --all                  Run all pipelines with test.toml
///   htest list                       List available pipelines
///
/// The examples directory is resolved in this order:
///   1. --examples-dir CLI flag
///   2. HARMONY_EXAMPLES_DIR environment variable
///   3. ../  relative to htest binary (i.e. the harmony-examples root)

mod config;
mod http;
mod lint;
mod mocks;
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

        /// Reject any test whose `status` list mixes a 2xx with a 4xx or 5xx.
        /// Validation happens before any service starts.
        #[arg(long)]
        strict: bool,
    },

    /// List all pipelines that have a test.toml.
    List,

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
            return ExitCode::FAILURE;
        }
    };

    match cli.command {
        Commands::List => {
            let pipelines = runner::discover_pipelines(&examples_dir);
            if pipelines.is_empty() {
                println!("No pipelines with test.toml found under {}", examples_dir.display());
            } else {
                println!("Available pipelines:");
                for (id, _) in &pipelines {
                    println!("  {}", id);
                }
            }
            ExitCode::SUCCESS
        }

        Commands::Lint => run_lint(&examples_dir),

        Commands::Run { pipeline_id, all, keep_going, strict } => {
            if all {
                // Always continue past failures when running all — the batch summary
                // shows the full picture. --keep-going has no effect here.
                let _ = keep_going;
                run_all(&examples_dir, strict).await
            } else if let Some(id) = pipeline_id {
                run_one(&id, &examples_dir, strict).await
            } else {
                eprintln!("{} Provide a pipeline ID or --all", "error:".red().bold());
                ExitCode::FAILURE
            }
        }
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

async fn run_all(examples_dir: &Path, strict: bool) -> ExitCode {
    let pipelines = runner::discover_pipelines(examples_dir);

    if pipelines.is_empty() {
        println!("No pipelines with test.toml found.");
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

    let mut batch_results: Vec<(&str, bool)> = Vec::new();
    let mut any_failed = false;

    // We need owned strings for the batch; collect IDs first.
    let owned: Vec<(String, PathBuf)> = pipelines;

    for (id, dir) in &owned {
        match runner::run_pipeline(id, dir, examples_dir, &harmony_bin, &hooks_dir, strict).await {
            Ok(outcome) => {
                batch_results.push((id.as_str(), outcome.passed));
                if !outcome.passed {
                    any_failed = true;
                }
            }
            Err(e) => {
                eprintln!("{} Pipeline '{}' error: {}", "error:".red().bold(), id, e);
                batch_results.push((id.as_str(), false));
                any_failed = true;
            }
        }
    }

    report::print_batch_summary(&batch_results);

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

    let mut inputs: Vec<lint::ExampleInput> = Vec::new();
    for (id, entry) in &registry {
        let dir = examples_dir.join("pipelines").join(&entry.directory);
        match lint::load_example(id, &dir, entry.port_block) {
            Ok(Some(input)) => inputs.push(input),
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
