/// Process and service lifecycle management.
///
/// Handles starting/stopping Harmony, background services (local processes and Docker
/// containers), and ensures cleanup happens even on panic or early exit via RAII guards.
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;
use anyhow::{Context, Result};
use tokio::process::{Child, Command};

use crate::config::ServiceConfig;

/// A running child process. Kills the process on drop.
pub struct ManagedProcess {
    pub name: String,
    child: Option<Child>,
}

impl ManagedProcess {
    pub async fn spawn(name: &str, cmd: &mut Command) -> Result<Self> {
        let child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Failed to start process '{}'", name))?;
        Ok(Self {
            name: name.to_string(),
            child: Some(child),
        })
    }

    pub async fn spawn_with_log(name: &str, log_path: &Path, cmd: &mut Command) -> Result<Self> {
        let log_file = std::fs::File::create(log_path)
            .with_context(|| format!("Failed to create log file for '{}'", name))?;
        let stderr_file = log_file.try_clone()?;
        let child = cmd
            .stdout(log_file)
            .stderr(stderr_file)
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Failed to start process '{}'", name))?;
        Ok(Self {
            name: name.to_string(),
            child: Some(child),
        })
    }

    pub fn id(&self) -> Option<u32> {
        self.child.as_ref().and_then(|c| c.id())
    }

    /// Return the exit status if the process has already exited, without blocking.
    ///
    /// `Ok(None)` means the process is still running. Readiness polling calls
    /// this so a service that dies at startup (for example because its port is
    /// taken) fails the run instead of being masked by another listener.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        let child = self
            .child
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Process '{}' has already been killed", self.name))?;
        child
            .try_wait()
            .with_context(|| format!("Failed to check whether process '{}' is running", self.name))
    }

    /// Force-kill the process with SIGKILL and wait for it to be reaped.
    ///
    /// Used for deterministic teardown between pipelines. The default `Drop`
    /// only sends SIGTERM and does not wait, which lets a slow-exiting Harmony
    /// keep its listener socket bound while the next pipeline starts. Clears the
    /// held child so `Drop` becomes a no-op.
    pub async fn kill_and_wait(&mut self) -> Result<()> {
        if let Some(mut child) = self.child.take() {
            // tokio's Child::kill sends SIGKILL and awaits the process exit.
            child
                .kill()
                .await
                .with_context(|| format!("Failed to kill process '{}'", self.name))?;
        }
        Ok(())
    }
}

impl Drop for ManagedProcess {
    fn drop(&mut self) {
        // kill_on_drop(true) handles this, but we also try a graceful SIGTERM first.
        if let Some(child) = self.child.take() {
            #[cfg(unix)]
            {
                if let Some(pid) = child.id() {
                    unsafe {
                        libc::kill(pid as i32, libc::SIGTERM);
                    }
                }
            }
            // kill_on_drop ensures the process is killed when child is dropped.
            drop(child);
        }
    }
}

/// A running Docker container. Stops and removes the container on drop.
///
/// Before it stops the container, drop appends the container's own output
/// (`docker logs`) to `log_path`. Without this the output is lost when the
/// container is removed, and a failing service such as Orthanc leaves no trace.
pub struct ManagedContainer {
    pub name: String,
    container_name: String,
    log_path: PathBuf,
}

impl ManagedContainer {
    /// Start a Docker container. Removes any existing container with the same name first.
    ///
    /// `volumes` entries are expected to be already resolved (relative host
    /// paths turned absolute against the pipeline dir); each becomes a
    /// verbatim `-v <entry>` pair. `extra_args` are inserted between the
    /// generated flags and the image reference, each as its own argv element —
    /// no shell interpretation.
    pub async fn start(
        service_name: &str,
        container_name: &str,
        image: &str,
        ports: &[String],
        env: &std::collections::HashMap<String, String>,
        volumes: &[String],
        extra_args: &[String],
        log_path: &Path,
    ) -> Result<Self> {
        // Remove any stale container with this name.
        let _ = Command::new("docker")
            .args(["rm", "-f", container_name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .await;

        let log_file = std::fs::File::create(log_path)
            .with_context(|| format!("Failed to create log file for Docker container '{}'", container_name))?;
        let stderr_file = log_file.try_clone()?;

        let full_args = build_docker_run_argv(container_name, image, ports, env, volumes, extra_args);

        let status = Command::new("docker")
            .args(&full_args)
            .stdout(log_file)
            .stderr(stderr_file)
            .status()
            .await
            .with_context(|| format!("Failed to run docker for '{}'", container_name))?;

        if !status.success() {
            anyhow::bail!("docker run failed for container '{}' (image: {})", container_name, image);
        }

        Ok(Self {
            name: service_name.to_string(),
            container_name: container_name.to_string(),
            log_path: log_path.to_path_buf(),
        })
    }
}

/// Append a container's stdout and stderr to `log_path`.
///
/// Runs `<docker_bin> logs <container_name>` and appends both streams to the
/// file, after a marker line. The file already holds the `docker run` output,
/// so it is opened in append mode. `docker_bin` is a parameter so tests can
/// pass a stand-in script. Returns an error if the file cannot be opened or
/// the command cannot start; a non-zero exit from `docker logs` is recorded
/// in the file, not returned.
pub(crate) async fn append_container_logs(
    docker_bin: &str,
    container_name: &str,
    log_path: &Path,
) -> Result<()> {
    use std::io::Write;

    let mut log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("Failed to open log file {}", log_path.display()))?;
    writeln!(log_file, "\n--- docker logs {} ---", container_name)
        .with_context(|| format!("Failed to write log file {}", log_path.display()))?;
    let stderr_file = log_file.try_clone()?;

    let status = Command::new(docker_bin)
        .args(["logs", container_name])
        .stdout(log_file)
        .stderr(stderr_file)
        .status()
        .await
        .with_context(|| format!("Failed to run docker logs for '{}'", container_name))?;

    if !status.success() {
        let mut log_file = std::fs::OpenOptions::new().append(true).open(log_path)?;
        writeln!(log_file, "--- docker logs exited with {} ---", status)?;
    }
    Ok(())
}

/// Deterministic docker-run argv builder.
///
/// Order is fixed:
///   run -d --name <name> -p ... -e ... -v ... <extra_args...> <image>
///
/// `env` is a HashMap and thus unordered; entries are sorted by key here so
/// callers get a stable argv for a given input.
pub(crate) fn build_docker_run_argv(
    container_name: &str,
    image: &str,
    ports: &[String],
    env: &std::collections::HashMap<String, String>,
    volumes: &[String],
    extra_args: &[String],
) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        container_name.to_string(),
    ];
    for p in ports {
        argv.push("-p".to_string());
        argv.push(p.clone());
    }
    let mut env_pairs: Vec<(&String, &String)> = env.iter().collect();
    env_pairs.sort_by(|a, b| a.0.cmp(b.0));
    for (k, v) in env_pairs {
        argv.push("-e".to_string());
        argv.push(format!("{}={}", k, v));
    }
    for vol in volumes {
        argv.push("-v".to_string());
        argv.push(vol.clone());
    }
    for a in extra_args {
        argv.push(a.clone());
    }
    argv.push(image.to_string());
    argv
}

/// Resolve one `docker_volumes` entry against a pipeline directory.
///
/// A volume string is `host:container` or `host:container:<opts>`. Only the
/// first component (the host path) is rewritten. Host paths starting with
/// `/` or `~`, or Windows drive-letter prefixes (`C:\...`), pass through
/// unchanged. Anything else is joined onto `pipeline_dir`. No shell
/// expansion of `~` — Docker treats those verbatim, so we do too.
pub(crate) fn resolve_volume(volume: &str, pipeline_dir: &Path) -> String {
    // Windows drive-letter guard: a single ASCII alpha followed by ':'.
    let mut chars = volume.chars();
    if let (Some(c), Some(':')) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            return volume.to_string();
        }
    }

    match volume.split_once(':') {
        Some((host, rest)) => {
            if host.is_empty() || host.starts_with('/') || host.starts_with('~') {
                volume.to_string()
            } else {
                let resolved = pipeline_dir.join(host);
                format!("{}:{}", resolved.display(), rest)
            }
        }
        None => volume.to_string(),
    }
}

impl Drop for ManagedContainer {
    fn drop(&mut self) {
        let name = self.container_name.clone();
        let log_path = self.log_path.clone();
        // Block the current thread until Docker cleanup completes.
        // This prevents the next pipeline from racing to bind the same ports.
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("cleanup runtime");
            rt.block_on(async {
                // Save the container's output before it is removed. This also
                // runs when readiness fails, because the early return drops
                // the container. A failure here must not stop the cleanup.
                if let Err(e) = append_container_logs("docker", &name, &log_path).await {
                    eprintln!("  Could not save logs for container '{}': {:#}", name, e);
                }
                let _ = Command::new("docker")
                    .args(["stop", &name])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                    .await;
                let _ = Command::new("docker")
                    .args(["rm", &name])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                    .await;
            });
        })
        // Join the thread — blocks until docker stop + rm complete.
        .join()
        .ok();
    }
}

/// Start Harmony using the pipeline's config file.
pub async fn start_harmony(
    pipeline_dir: &Path,
    config_file: &str,
    tmp_dir: &Path,
    harmony_bin: &str,
) -> Result<ManagedProcess> {
    let config_path = pipeline_dir.join(config_file);
    if !config_path.exists() {
        anyhow::bail!(
            "Harmony config not found: {}",
            config_path.display()
        );
    }

    let log_path = tmp_dir.join("harmony.log");
    let mut cmd = Command::new(harmony_bin);
    cmd.arg("--config")
        .arg(&config_path)
        .current_dir(pipeline_dir);

    ManagedProcess::spawn_with_log("harmony", &log_path, &mut cmd).await
}

/// Start a background service defined in `test.toml`.
pub enum RunningService {
    Process(ManagedProcess),
    Container(ManagedContainer),
}

impl RunningService {
    pub fn name(&self) -> &str {
        match self {
            RunningService::Process(p) => &p.name,
            RunningService::Container(c) => &c.name,
        }
    }

    /// The local child process behind this service, if it has one.
    ///
    /// Docker containers return `None`: the `docker run -d` client exits as
    /// soon as the container starts, so there is no child to watch.
    pub fn process_mut(&mut self) -> Option<&mut ManagedProcess> {
        match self {
            RunningService::Process(p) => Some(p),
            RunningService::Container(_) => None,
        }
    }
}

/// Log file that captures a service's stdout and stderr.
pub fn service_log_path(tmp_dir: &Path, service_name: &str) -> PathBuf {
    tmp_dir.join(format!("{}.log", service_name))
}

pub async fn start_service(
    service: &ServiceConfig,
    pipeline_dir: &Path,
    tmp_dir: &Path,
    harmony_bin: &str,
) -> Result<RunningService> {
    if let Some(harmony_config) = &service.harmony_config {
        let config_path = pipeline_dir.join(harmony_config);
        if !config_path.exists() {
            anyhow::bail!(
                "Service '{}' harmony_config not found: {}",
                service.name,
                config_path.display()
            );
        }

        let log_path = service_log_path(tmp_dir, &service.name);
        let mut cmd = Command::new(harmony_bin);
        cmd.arg("--config")
            .arg(&config_path)
            .current_dir(pipeline_dir)
            .envs(&service.env);

        let process = ManagedProcess::spawn_with_log(&service.name, &log_path, &mut cmd).await?;
        return Ok(RunningService::Process(process));
    }

    if let Some(image) = &service.docker_image {
        let container_name = service
            .docker_name
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Service '{}' has docker_image but no docker_name", service.name))?;
        let log_path = service_log_path(tmp_dir, &service.name);
        let resolved_volumes: Vec<String> = service
            .docker_volumes
            .iter()
            .map(|v| resolve_volume(v, pipeline_dir))
            .collect();
        let container = ManagedContainer::start(
            &service.name,
            container_name,
            image,
            &service.docker_ports,
            &service.docker_env,
            &resolved_volumes,
            &service.docker_args,
            &log_path,
        )
        .await?;
        return Ok(RunningService::Container(container));
    }

    if let Some(argv) = &service.command {
        if argv.is_empty() {
            anyhow::bail!("Service '{}' has empty command", service.name);
        }
        let workdir = service
            .workdir
            .as_ref()
            .map(|w| pipeline_dir.join(w))
            .unwrap_or_else(|| pipeline_dir.to_path_buf());

        // Ensure workdir exists.
        tokio::fs::create_dir_all(&workdir).await?;

        let log_path = service_log_path(tmp_dir, &service.name);
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .current_dir(&workdir)
            .envs(&service.env);

        let process = ManagedProcess::spawn_with_log(&service.name, &log_path, &mut cmd).await?;
        return Ok(RunningService::Process(process));
    }

    anyhow::bail!(
        "Service '{}' must specify one of: command, docker_image, mock, harmony_config",
        service.name
    )
}

/// Build the `bash` command that will invoke a hook script.
///
/// Kept as a pure builder returning `std::process::Command` so unit tests can
/// inspect the env vars it sets without spawning a process. The runner
/// converts the result into `tokio::process::Command` and attaches stdio.
///
/// Every hook receives:
/// - `TMP_DIR` — the pipeline's `tmp/` directory
/// - `PIPELINE_DIR` — the pipeline directory
/// - `HTEST_LIB` — absolute path to the shared shell library (`htest/hooks/lib.sh`)
/// - `HTEST_HOOKS_DIR` — the directory containing `HTEST_LIB` and its Python helpers
pub fn build_hook_command(
    script_path: &Path,
    pipeline_dir: &Path,
    tmp_dir: &Path,
    hooks_dir: &Path,
) -> std::process::Command {
    let mut cmd = std::process::Command::new("bash");
    cmd.arg(script_path)
        .current_dir(pipeline_dir)
        .env("TMP_DIR", tmp_dir)
        .env("PIPELINE_DIR", pipeline_dir)
        .env("HTEST_LIB", hooks_dir.join("lib.sh"))
        .env("HTEST_HOOKS_DIR", hooks_dir);
    cmd
}

/// Log file that captures a hook script's stdout and stderr.
///
/// The name is the script's file stem plus `_hook.log`, for example
/// `tmp/tests_hook.log` for `tests.sh`.
pub fn hook_log_path(tmp_dir: &Path, script_path: &Path) -> PathBuf {
    let stem = script_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("hook");
    tmp_dir.join(format!("{}_hook.log", stem))
}

/// Run a shell hook script and return whether it succeeded.
pub async fn run_hook(
    script_path: &Path,
    pipeline_dir: &Path,
    tmp_dir: &Path,
    hooks_dir: &Path,
) -> Result<bool> {
    if !script_path.exists() {
        anyhow::bail!("Hook script not found: {}", script_path.display());
    }

    let log_path = hook_log_path(tmp_dir, script_path);
    let log_file = std::fs::File::create(&log_path)?;
    let stderr_file = log_file.try_clone()?;

    let std_cmd = build_hook_command(script_path, pipeline_dir, tmp_dir, hooks_dir);
    let mut cmd = Command::from(std_cmd);
    let status = cmd
        .stdout(log_file)
        .stderr(stderr_file)
        .status()
        .await
        .with_context(|| format!("Failed to run hook: {}", script_path.display()))?;

    Ok(status.success())
}

/// Resolve the `harmony` binary to test against.
///
/// harmony-proxy is built fresh (debug) every run and the freshly built binary
/// is returned, so tests never run against a stale installed binary (AURA-2392).
/// Every service that needs Harmony (including the `harmony_config` service
/// kind) uses this same binary, so all Harmony processes in a run come from
/// the same build.
///
/// `examples_dir` is the harmony-examples root; harmony-proxy is expected as
/// its sibling, overridable via `HARMONY_PROXY_DIR`.
pub async fn resolve_harmony_bin(examples_dir: &Path) -> Result<String> {
    let proxy_dir = harmony_proxy_dir(examples_dir)?;
    let bin = build_harmony(&proxy_dir).await?;
    Ok(bin.to_string_lossy().into_owned())
}

/// Locate the harmony-proxy source directory.
///
/// Honours `HARMONY_PROXY_DIR` if set, otherwise defaults to a sibling of the
/// examples directory (`<examples_dir>/../harmony-proxy`).
fn harmony_proxy_dir(examples_dir: &Path) -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("HARMONY_PROXY_DIR") {
        let path = PathBuf::from(dir);
        if !path.is_dir() {
            anyhow::bail!("HARMONY_PROXY_DIR '{}' is not a directory", path.display());
        }
        return Ok(path);
    }

    let candidate = examples_dir
        .parent()
        .map(|p| p.join("harmony-proxy"))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Cannot derive harmony-proxy directory from examples dir '{}'",
                examples_dir.display()
            )
        })?;

    if !candidate.is_dir() {
        anyhow::bail!(
            "harmony-proxy not found at '{}'. Set HARMONY_PROXY_DIR to its path.",
            candidate.display()
        );
    }
    Ok(candidate)
}

/// Build harmony-proxy (debug profile) and return the path to the built binary.
///
/// cargo is incremental, so this is a no-op when nothing changed. Build output is
/// inherited so progress and errors are visible. Fails loudly if the build fails
/// or the binary is missing afterward.
pub async fn build_harmony(proxy_dir: &Path) -> Result<PathBuf> {
    let status = Command::new("cargo")
        .arg("build")
        .current_dir(proxy_dir)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .await
        .with_context(|| format!("Failed to run cargo build in '{}'", proxy_dir.display()))?;

    if !status.success() {
        anyhow::bail!(
            "cargo build failed for harmony-proxy in '{}'",
            proxy_dir.display()
        );
    }

    let bin = proxy_dir.join("target").join("debug").join("harmony");
    if !bin.exists() {
        anyhow::bail!(
            "harmony binary not found after build: {}",
            bin.display()
        );
    }
    Ok(bin)
}

/// Poll until no process holds a LISTEN socket on `port`, or `timeout` elapses.
///
/// Returns `true` once the port is released, `false` if it is still held at the
/// deadline. Used between pipelines to confirm the previous Harmony's listener
/// is gone before the next one tries to bind the same port. Best-effort and
/// Unix-only (relies on `lsof`); on other platforms it returns `true` at once.
pub async fn wait_port_released(port: u16, timeout: Duration) -> bool {
    #[cfg(unix)]
    {
        let deadline = tokio::time::Instant::now() + timeout;
        let poll_interval = Duration::from_millis(150);

        loop {
            let held = match Command::new("lsof")
                .args(["-i", &format!(":{}", port), "-sTCP:LISTEN", "-t"])
                .output()
                .await
            {
                // Non-empty stdout means at least one PID is still listening.
                Ok(output) => !output.stdout.iter().all(u8::is_ascii_whitespace),
                // If lsof is unavailable we cannot observe the port; do not block.
                Err(_) => return true,
            };

            if !held {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(poll_interval).await;
        }
    }

    #[cfg(not(unix))]
    {
        let _ = (port, timeout);
        true
    }
}

/// Remove any leftover Docker containers whose name starts with `harmony-`.
///
/// htest names its container fixtures with the `harmony-` prefix (for example
/// `harmony-dicomweb-orthanc`). A container left behind by a crashed run keeps
/// its host ports bound and breaks the next pipeline. Best-effort: if Docker is
/// absent or a removal fails, it is ignored.
pub async fn remove_stale_harmony_containers() {
    let output = match Command::new("docker")
        .args(["ps", "-aq", "--filter", "name=harmony-"])
        .output()
        .await
    {
        Ok(o) => o,
        Err(_) => return, // Docker not installed or not running; nothing to do.
    };

    let ids = String::from_utf8_lossy(&output.stdout);
    for id in ids.split_whitespace() {
        let _ = Command::new("docker")
            .args(["rm", "-f", id])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .await;
    }
}

/// Kill any process currently bound to a port (best-effort, Unix only).
pub async fn kill_port(port: u16) {
    #[cfg(unix)]
    {
        // lsof -ti :<port> returns PIDs bound to the port
        if let Ok(output) = Command::new("lsof")
            .args(["-ti", &format!(":{}", port)])
            .output()
            .await
        {
            let pids = String::from_utf8_lossy(&output.stdout);
            for pid_str in pids.split_whitespace() {
                if let Ok(pid) = pid_str.parse::<i32>() {
                    unsafe { libc::kill(pid, libc::SIGTERM); }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    #[test]
    fn docker_run_argv_order_is_stable() {
        let mut env = HashMap::new();
        env.insert("B".to_string(), "2".to_string());
        env.insert("A".to_string(), "1".to_string());

        let argv = build_docker_run_argv(
            "harmony-orthanc",
            "orthanc/orthanc",
            &["4242:4242".to_string(), "8042:8042".to_string()],
            &env,
            &[
                "/abs/host/orthanc.json:/etc/orthanc/orthanc.json:ro".to_string(),
                "/abs/db:/var/lib/orthanc/db".to_string(),
            ],
            &["--memory".to_string(), "512m".to_string()],
        );

        assert_eq!(
            argv,
            vec![
                "run".to_string(),
                "-d".to_string(),
                "--name".to_string(),
                "harmony-orthanc".to_string(),
                "-p".to_string(),
                "4242:4242".to_string(),
                "-p".to_string(),
                "8042:8042".to_string(),
                "-e".to_string(),
                "A=1".to_string(),
                "-e".to_string(),
                "B=2".to_string(),
                "-v".to_string(),
                "/abs/host/orthanc.json:/etc/orthanc/orthanc.json:ro".to_string(),
                "-v".to_string(),
                "/abs/db:/var/lib/orthanc/db".to_string(),
                "--memory".to_string(),
                "512m".to_string(),
                "orthanc/orthanc".to_string(),
            ]
        );
    }

    #[test]
    fn resolves_relative_volume_host_against_pipeline_dir() {
        let dir = PathBuf::from("/pipelines/orthanc");
        let out = resolve_volume("orthanc.json:/etc/orthanc/orthanc.json:ro", &dir);
        assert_eq!(out, "/pipelines/orthanc/orthanc.json:/etc/orthanc/orthanc.json:ro");
    }

    #[test]
    fn passes_absolute_volume_host_through_unchanged() {
        let dir = PathBuf::from("/pipelines/orthanc");
        let out = resolve_volume("/tmp/db:/var/lib/orthanc/db", &dir);
        assert_eq!(out, "/tmp/db:/var/lib/orthanc/db");
    }

    #[test]
    fn passes_tilde_volume_host_through_unchanged() {
        let dir = PathBuf::from("/pipelines/orthanc");
        let out = resolve_volume("~/data:/var/lib/orthanc/db", &dir);
        assert_eq!(out, "~/data:/var/lib/orthanc/db");
    }

    #[test]
    fn passes_windows_drive_letter_volume_through_unchanged() {
        let dir = PathBuf::from("/pipelines/orthanc");
        let out = resolve_volume("C:\\host\\data:/var/lib/orthanc/db", &dir);
        assert_eq!(out, "C:\\host\\data:/var/lib/orthanc/db");
    }

    #[test]
    fn hook_log_path_uses_script_stem() {
        let tmp = PathBuf::from("/p/tmp");
        assert_eq!(
            hook_log_path(&tmp, &PathBuf::from("/p/hooks/tests.sh")),
            PathBuf::from("/p/tmp/tests_hook.log")
        );
    }

    /// A scratch directory under the system temp dir. Removed on drop.
    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("htest-process-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create scratch dir");
            Self(dir)
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            // Best-effort cleanup of a temp dir; a leftover is harmless.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Write an executable stand-in for `docker` that prints its arguments
    /// to stdout and a fixed line to stderr, then exits with `exit_code`.
    #[cfg(unix)]
    fn fake_docker(dir: &Path, exit_code: i32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-docker");
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"out: $*\"\necho \"err: boom\" >&2\nexit {}\n",
                exit_code
            ),
        )
        .expect("write fake docker");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake docker");
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn append_container_logs_appends_stdout_and_stderr() {
        let scratch = ScratchDir::new();
        let docker = fake_docker(&scratch.0, 0);
        let log_path = scratch.0.join("orthanc.log");
        std::fs::write(&log_path, "abc123\n").expect("seed docker run output");

        append_container_logs(docker.to_str().unwrap(), "harmony-orthanc", &log_path)
            .await
            .expect("append should succeed");

        let log = std::fs::read_to_string(&log_path).expect("read log");
        assert!(log.starts_with("abc123\n"), "docker run output must be kept, got: {}", log);
        assert!(log.contains("--- docker logs harmony-orthanc ---"), "got: {}", log);
        assert!(log.contains("out: logs harmony-orthanc"), "got: {}", log);
        assert!(log.contains("err: boom"), "got: {}", log);
        assert!(!log.contains("exited with"), "got: {}", log);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn append_container_logs_records_failed_exit() {
        let scratch = ScratchDir::new();
        let docker = fake_docker(&scratch.0, 1);
        let log_path = scratch.0.join("orthanc.log");

        append_container_logs(docker.to_str().unwrap(), "gone", &log_path)
            .await
            .expect("a failed docker logs is recorded, not returned");

        let log = std::fs::read_to_string(&log_path).expect("read log");
        assert!(log.contains("err: boom"), "got: {}", log);
        assert!(log.contains("--- docker logs exited with"), "got: {}", log);
    }

    /// Assert that `build_hook_command` populates `HTEST_LIB` and
    /// `HTEST_HOOKS_DIR` and that they point at real files/directories on
    /// disk when given the repository's actual `htest/hooks` path.
    #[test]
    fn hook_command_sets_htest_lib_and_hooks_dir() {
        use std::ffi::OsStr;

        // CARGO_MANIFEST_DIR is the htest crate root (harmony-examples/htest).
        // The shared hooks directory sits next to src/ at htest/hooks/.
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let hooks_dir = manifest_dir.join("hooks");
        assert!(
            hooks_dir.is_dir(),
            "expected htest/hooks/ to exist at {}",
            hooks_dir.display()
        );

        let pipeline_dir = manifest_dir.clone();
        let tmp_dir = manifest_dir.clone();
        let script = manifest_dir.join("hooks/lib.sh"); // any real path; not executed

        let cmd = build_hook_command(&script, &pipeline_dir, &tmp_dir, &hooks_dir);

        let mut htest_lib: Option<PathBuf> = None;
        let mut htest_hooks_dir: Option<PathBuf> = None;
        for (k, v) in cmd.get_envs() {
            let value = match v {
                Some(v) => PathBuf::from(v),
                None => continue,
            };
            if k == OsStr::new("HTEST_LIB") {
                htest_lib = Some(value);
            } else if k == OsStr::new("HTEST_HOOKS_DIR") {
                htest_hooks_dir = Some(value);
            }
        }

        let htest_lib = htest_lib.expect("HTEST_LIB env var must be set on hook command");
        let htest_hooks_dir =
            htest_hooks_dir.expect("HTEST_HOOKS_DIR env var must be set on hook command");

        assert!(
            htest_lib.is_file(),
            "HTEST_LIB should point at an existing file, got {}",
            htest_lib.display()
        );
        assert!(
            htest_hooks_dir.is_dir(),
            "HTEST_HOOKS_DIR should point at an existing directory, got {}",
            htest_hooks_dir.display()
        );
    }
}
