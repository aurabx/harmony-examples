/// Test output formatting and summary reporting.
use colored::Colorize;

use crate::http::TestResult;

/// Print a single test result line.
pub fn print_result(result: &TestResult) {
    let status_str = match result.actual_status {
        Some(s) => format!("HTTP {}", s),
        None => "no response".to_string(),
    };

    if result.passed {
        println!(
            "  {}  {} ({}, {}ms)",
            "✓".green().bold(),
            result.name,
            status_str.dimmed(),
            result.duration_ms,
        );
    } else {
        println!("  {}  {}", "✗".red().bold(), result.name,);
        if let Some(reason) = &result.failure_reason {
            println!("       {}", reason.red());
        }
    }
}

/// Print the overall test summary. Returns whether all tests passed.
pub fn print_summary(
    pipeline_id: &str,
    results: &[TestResult],
    hook_tests_passed: Option<bool>,
) -> bool {
    let http_passed = results.iter().filter(|r| r.passed).count();
    let http_failed = results.iter().filter(|r| !r.passed).count();
    let http_total = results.len();

    println!();
    println!("{}", "=== Summary ===".blue().bold());
    println!();
    println!("  Pipeline: {}", pipeline_id.bold());

    if http_total > 0 {
        println!(
            "  HTTP tests: {}/{} passed",
            http_passed.to_string().green(),
            http_total,
        );
    }

    if let Some(hook_passed) = hook_tests_passed {
        let label = if hook_passed {
            "passed".green().to_string()
        } else {
            "FAILED".red().to_string()
        };
        println!("  Hook tests: {}", label);
    }

    let all_passed = http_failed == 0 && hook_tests_passed.unwrap_or(true);

    println!();
    if all_passed {
        println!("{}", "  ✓ All tests passed".green().bold());
    } else {
        println!("{}", "  ✗ Some tests failed".red().bold());
    }
    println!();

    all_passed
}

/// Print the header for a pipeline test run.
pub fn print_header(title: &str, pipeline_id: &str) {
    println!();
    println!("{}", format!("=== {} ===", title).blue().bold());
    println!("  Pipeline: {}", pipeline_id.dimmed());
    println!();
}

/// Print a section divider.
pub fn print_section(label: &str) {
    println!("{}", format!("--- {} ---", label).yellow());
}

/// Print a status message (service start, wait, etc.).
pub fn print_status(msg: &str) {
    println!("  {}", msg.dimmed());
}

/// Print a success note.
pub fn print_ok(msg: &str) {
    println!("  {}  {}", "✓".green(), msg);
}

/// Print an error and exit. Used for fatal setup failures.
pub fn print_error(msg: &str) {
    eprintln!("  {}  {}", "✗".red().bold(), msg.red());
}

/// Print results for a batch run.
pub fn print_batch_summary(results: &[(&str, bool)]) {
    let passed = results.iter().filter(|(_, ok)| *ok).count();
    let failed = results.iter().filter(|(_, ok)| !*ok).count();
    let total = results.len();

    println!();
    println!("{}", "=== Batch Summary ===".blue().bold());
    println!();
    for (id, ok) in results {
        let marker = if *ok {
            "✓".green().to_string()
        } else {
            "✗".red().to_string()
        };
        println!("  {}  {}", marker, id);
    }
    println!();
    println!(
        "  {}/{} pipelines passed",
        passed.to_string().green(),
        total,
    );
    if failed > 0 {
        println!("  {} failed", failed.to_string().red());
    }
    println!();
}
