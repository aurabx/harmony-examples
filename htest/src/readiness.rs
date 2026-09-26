/// Readiness probes — polling until a service is ready or timeout is reached.
use std::net::SocketAddr;
use std::process::Stdio;
use std::time::Duration;
use anyhow::Result;
use tokio::time::sleep;

use crate::config::ReadinessProbe;
use crate::process::ManagedProcess;

/// How long a watched process must stay alive after its probe first succeeds.
///
/// A probe can succeed against some other process that already holds the
/// port, before our own child has had time to fail its bind and exit. This
/// short wait gives such a child time to exit so it is reported, not ignored.
const EXIT_GRACE: Duration = Duration::from_millis(300);

/// Poll until the readiness probe succeeds, or return an error on timeout.
///
/// When `process` is given, each iteration also checks whether that child has
/// exited, and the child must still be running `EXIT_GRACE` after the probe
/// succeeds. A child that exits fails readiness with its exit status. Pass
/// `None` for services with no local child (embedded mocks, Docker).
pub async fn wait_ready(
    probe: &ReadinessProbe,
    service_name: &str,
    mut process: Option<&mut ManagedProcess>,
) -> Result<()> {
    let timeout = Duration::from_secs(probe.timeout_secs);
    let deadline = tokio::time::Instant::now() + timeout;
    let poll_interval = Duration::from_millis(500);

    loop {
        if let Some(p) = process.as_deref_mut() {
            ensure_running(p, service_name)?;
        }

        if tokio::time::Instant::now() >= deadline {
            anyhow::bail!(
                "Readiness timeout after {}s waiting for '{}'",
                probe.timeout_secs,
                service_name
            );
        }

        let ready = check_once(probe).await;
        if ready {
            if let Some(p) = process.as_deref_mut() {
                sleep(EXIT_GRACE).await;
                ensure_running(p, service_name)?;
            }
            return Ok(());
        }

        sleep(poll_interval).await;
    }
}

/// Fail if the watched process has already exited.
fn ensure_running(process: &mut ManagedProcess, service_name: &str) -> Result<()> {
    if let Some(status) = process.try_wait()? {
        anyhow::bail!(
            "'{}' exited before it became ready ({})",
            service_name,
            status
        );
    }
    Ok(())
}

/// Perform a single readiness check. Returns true if the service is ready.
async fn check_once(probe: &ReadinessProbe) -> bool {
    if let Some(url) = &probe.http {
        return check_http(url, probe.http_status.as_deref()).await;
    }
    if let Some(addr) = &probe.tcp {
        return check_tcp(addr).await;
    }
    if let Some(cmd) = &probe.command {
        return check_command(cmd).await;
    }
    // No probe configured — assume ready immediately.
    true
}

/// HTTP readiness check. Succeeds if the URL responds without a connection error.
/// If `accepted_statuses` is Some, the status must be in the list.
/// If None, any HTTP response (including 4xx/5xx) counts as ready — we just need the
/// server to be listening.
async fn check_http(url: &str, accepted_statuses: Option<&[u16]>) -> bool {
    let client = match reqwest::ClientBuilder::new()
        .timeout(Duration::from_secs(5))
        .danger_accept_invalid_certs(true)
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };

    match client.get(url).send().await {
        Ok(resp) => {
            match accepted_statuses {
                Some(codes) => codes.contains(&resp.status().as_u16()),
                None => true, // any response means the server is listening
            }
        }
        Err(_) => false,
    }
}

/// TCP port readiness check. Succeeds if a connection can be established.
async fn check_tcp(addr: &str) -> bool {
    // addr is either "host:port" or just ":port"
    let addr = if addr.starts_with(':') {
        format!("127.0.0.1{}", addr)
    } else {
        addr.to_string()
    };

    match addr.parse::<SocketAddr>() {
        Ok(socket_addr) => {
            tokio::net::TcpStream::connect(socket_addr).await.is_ok()
        }
        Err(_) => {
            // Try as a hostname:port string via tokio
            tokio::net::TcpStream::connect(addr).await.is_ok()
        }
    }
}

/// Command-based readiness check. Succeeds if the command exits with code 0.
async fn check_command(argv: &[String]) -> bool {
    if argv.is_empty() {
        return false;
    }
    match tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
    {
        Ok(status) => status.success(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::process::Command;

    fn tcp_probe(addr: String, timeout_secs: u64) -> ReadinessProbe {
        ReadinessProbe {
            http: None,
            http_status: None,
            tcp: Some(addr),
            command: None,
            timeout_secs,
        }
    }

    async fn spawn_sh(name: &str, script: &str) -> ManagedProcess {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        ManagedProcess::spawn(name, &mut cmd)
            .await
            .expect("sh must be available to spawn the test process")
    }

    /// The AURA-2451 defect: a stand-in already holds the probed port, so the
    /// probe succeeds even though our own process has died. Readiness must
    /// still fail and name the service and its exit status.
    #[tokio::test]
    async fn exited_process_fails_readiness_even_when_probed_port_is_held() {
        let stand_in = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stand-in");
        let port = stand_in.local_addr().expect("stand-in addr").port();
        let probe = tcp_probe(format!("127.0.0.1:{}", port), 5);
        let mut process = spawn_sh("backend", "exit 3").await;

        let err = wait_ready(&probe, "backend", Some(&mut process))
            .await
            .expect_err("a process that exited must not be reported ready");
        let msg = err.to_string();
        assert!(
            msg.contains("'backend' exited before it became ready (exit status: 3)"),
            "got: {}",
            msg
        );
    }

    #[tokio::test]
    async fn running_process_passes_readiness_when_probe_succeeds() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let port = listener.local_addr().expect("listener addr").port();
        let probe = tcp_probe(format!("127.0.0.1:{}", port), 5);
        let mut process = spawn_sh("backend", "sleep 30").await;

        let result = wait_ready(&probe, "backend", Some(&mut process)).await;
        process.kill_and_wait().await.expect("kill test process");
        result.expect("a live process with a passing probe is ready");
    }

    /// Exit detection also fails fast when nothing answers the probe, instead
    /// of waiting out the whole timeout.
    #[tokio::test]
    async fn exited_process_fails_before_readiness_timeout() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = closed.local_addr().expect("addr").port();
        drop(closed);
        let probe = tcp_probe(format!("127.0.0.1:{}", port), 20);
        let mut process = spawn_sh("harmony", "exit 1").await;

        let started = std::time::Instant::now();
        let err = wait_ready(&probe, "harmony", Some(&mut process))
            .await
            .expect_err("a process that exited must not be reported ready");
        assert!(
            err.to_string()
                .contains("'harmony' exited before it became ready"),
            "got: {}",
            err
        );
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "exit should be reported well before the 20s timeout, took {:?}",
            started.elapsed()
        );
    }
}
