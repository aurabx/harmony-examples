/// Embedded mock HTTP servers replacing the Python backend scripts.
///
/// Each mock is a standalone Axum router that can be started on a given port.
/// They are spawned as background tokio tasks and stopped when the handle is dropped.
pub mod jmix;
pub mod dicomweb;
pub mod webhook;
pub mod mcp_echo;
pub mod file_server;

use anyhow::Result;
use tokio::task::JoinHandle;

/// A running mock server. The background task is aborted on drop.
pub struct MockServer {
    pub name: String,
    pub port: u16,
    handle: JoinHandle<()>,
}

impl MockServer {
    pub fn new(name: impl Into<String>, port: u16, handle: JoinHandle<()>) -> Self {
        Self {
            name: name.into(),
            port,
            handle,
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Start a named mock server on the given port.
pub async fn start_mock(mock_name: &str, port: u16, workdir: Option<&std::path::Path>) -> Result<MockServer> {
    match mock_name {
        "jmix" => jmix::start(port).await,
        "dicomweb" => dicomweb::start(port).await,
        "webhook" => webhook::start(port).await,
        "mcp-echo" => mcp_echo::start(port).await,
        "file-server" => {
            let dir = workdir.unwrap_or(std::path::Path::new(".")).to_path_buf();
            file_server::start(port, dir).await
        }
        other => anyhow::bail!("Unknown mock server type: '{}'. Supported: jmix, dicomweb, webhook, mcp-echo, file-server", other),
    }
}
