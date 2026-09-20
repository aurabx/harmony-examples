//! Runs the shell test suite for `htest/hooks/lib.sh` via `bash`.
//!
//! The bash script is authoritative: it exercises `pass`, `fail`,
//! `require_tools`, `study_uid` and `wait_for_http`. This Rust wrapper only
//! invokes it and forwards the exit code, so `cargo test` fails loudly if
//! the shared library regresses.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn shared_hook_library_tests_pass() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let lib = manifest_dir.join("hooks/lib.sh");
    let script = manifest_dir.join("hooks/tests/lib_test.sh");

    assert!(lib.is_file(), "hooks/lib.sh missing at {}", lib.display());
    assert!(
        script.is_file(),
        "hooks/tests/lib_test.sh missing at {}",
        script.display()
    );

    let output = Command::new("bash")
        .arg(&script)
        .arg(&lib)
        .output()
        .expect("bash must be available on PATH to run the shell test suite");

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        panic!(
            "lib_test.sh failed (status: {:?})\n--- stdout ---\n{}\n--- stderr ---\n{}",
            output.status.code(),
            stdout,
            stderr
        );
    }
}
