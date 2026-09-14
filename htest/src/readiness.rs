/// Readiness probes — polling until a service is ready or timeout is reached.
use std::net::SocketAddr;
use std::process::Stdio;
use std::time::Duration;
use anyhow::Result;
use tokio::time::sleep;

use crate::config::ReadinessProbe;

/// Poll until the readiness probe succeeds, or return an error on timeout.
pub async fn wait_ready(probe: &ReadinessProbe, service_name: &str) -> Result<()> {
    let timeout = Duration::from_secs(probe.timeout_secs);
    let deadline = tokio::time::Instant::now() + timeout;
    let poll_interval = Duration::from_millis(500);

    loop {
        if tokio::time::Instant::now() >= deadline {
            anyhow::bail!(
                "Readiness timeout after {}s waiting for '{}'",
                probe.timeout_secs,
                service_name
            );
        }

        let ready = check_once(probe).await;
        if ready {
            return Ok(());
        }

        sleep(poll_interval).await;
    }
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
