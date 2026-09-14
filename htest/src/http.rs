/// HTTP test execution and assertion logic.
use std::time::Duration;
use anyhow::Result;

use crate::config::{TestCase, ExpectConfig};

/// The outcome of a single test case.
#[derive(Debug)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub failure_reason: Option<String>,
    pub actual_status: Option<u16>,
    pub duration_ms: u64,
}

impl TestResult {
    pub fn pass(name: &str, status: u16, duration_ms: u64) -> Self {
        Self {
            name: name.to_string(),
            passed: true,
            failure_reason: None,
            actual_status: Some(status),
            duration_ms,
        }
    }

    pub fn fail(name: &str, reason: impl Into<String>, status: Option<u16>, duration_ms: u64) -> Self {
        Self {
            name: name.to_string(),
            passed: false,
            failure_reason: Some(reason.into()),
            actual_status: status,
            duration_ms,
        }
    }

    pub fn error(name: &str, err: impl std::fmt::Display) -> Self {
        Self {
            name: name.to_string(),
            passed: false,
            failure_reason: Some(format!("Request error: {}", err)),
            actual_status: None,
            duration_ms: 0,
        }
    }
}

/// Execute a single test case and return the result.
pub async fn run_test(test: &TestCase) -> TestResult {
    let start = std::time::Instant::now();

    let client = match build_client() {
        Ok(c) => c,
        Err(e) => return TestResult::error(&test.name, e),
    };

    let result = execute_request(&client, test).await;
    let duration_ms = start.elapsed().as_millis() as u64;

    match result {
        Err(e) => TestResult::error(&test.name, e),
        Ok((status, body, headers)) => {
            check_expectations(&test.name, &test.expect, status, &body, &headers, duration_ms)
        }
    }
}

fn build_client() -> Result<reqwest::Client> {
    reqwest::ClientBuilder::new()
        .timeout(Duration::from_secs(30))
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| anyhow::anyhow!("Failed to build HTTP client: {}", e))
}

async fn execute_request(
    client: &reqwest::Client,
    test: &TestCase,
) -> Result<(u16, String, reqwest::header::HeaderMap)> {
    let req_cfg = &test.request;

    let method = req_cfg.method.to_uppercase();
    let url = &req_cfg.url;

    let mut builder = match method.as_str() {
        "GET"    => client.get(url),
        "POST"   => client.post(url),
        "PUT"    => client.put(url),
        "DELETE" => client.delete(url),
        "PATCH"  => client.patch(url),
        "HEAD"   => client.head(url),
        "OPTIONS" => client.request(reqwest::Method::OPTIONS, url),
        other => anyhow::bail!("Unknown HTTP method: {}", other),
    };

    // Headers
    for (key, value) in &req_cfg.headers {
        builder = builder.header(key.as_str(), value.as_str());
    }

    // Basic auth
    if let Some(auth) = &req_cfg.basic_auth {
        if let Some((user, pass)) = auth.split_once(':') {
            builder = builder.basic_auth(user, Some(pass));
        }
    }

    // Body
    if let Some(body) = &req_cfg.body {
        builder = builder.body(body.clone());
    }

    let resp = builder.send().await?;
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let body = resp.text().await.unwrap_or_default();

    Ok((status, body, headers))
}

fn check_expectations(
    name: &str,
    expect: &ExpectConfig,
    status: u16,
    body: &str,
    headers: &reqwest::header::HeaderMap,
    duration_ms: u64,
) -> TestResult {
    // Status check
    if !expect.status.accepts(status) {
        return TestResult::fail(
            name,
            format!(
                "expected status {} but got {}",
                expect.status.describe(),
                status
            ),
            Some(status),
            duration_ms,
        );
    }

    // Body contains
    if let Some(needle) = &expect.body_contains {
        if !body.contains(needle.as_str()) {
            return TestResult::fail(
                name,
                format!("expected body to contain {:?} but it didn't", needle),
                Some(status),
                duration_ms,
            );
        }
    }

    // Body not contains
    if let Some(needle) = &expect.body_not_contains {
        if body.contains(needle.as_str()) {
            return TestResult::fail(
                name,
                format!("expected body NOT to contain {:?} but it did", needle),
                Some(status),
                duration_ms,
            );
        }
    }

    // Body is JSON
    if expect.body_is_json && serde_json::from_str::<serde_json::Value>(body).is_err() {
        return TestResult::fail(
            name,
            "expected body to be valid JSON but it wasn't",
            Some(status),
            duration_ms,
        );
    }

    // JSON pointer
    if let Some(ptr) = &expect.json_pointer {
        match serde_json::from_str::<serde_json::Value>(body) {
            Err(_) => {
                return TestResult::fail(
                    name,
                    format!("json_pointer check requires valid JSON body; got: {}", &body[..body.len().min(80)]),
                    Some(status),
                    duration_ms,
                );
            }
            Ok(json) => {
                if json.pointer(ptr).is_none() {
                    return TestResult::fail(
                        name,
                        format!("JSON pointer {:?} not found in response body", ptr),
                        Some(status),
                        duration_ms,
                    );
                }
            }
        }
    }

    // Header present
    if let Some(header_name) = &expect.header_present {
        let key = reqwest::header::HeaderName::from_bytes(header_name.to_lowercase().as_bytes());
        let present = key.map(|k| headers.contains_key(&k)).unwrap_or(false);
        if !present {
            return TestResult::fail(
                name,
                format!("expected response header {:?} to be present", header_name),
                Some(status),
                duration_ms,
            );
        }
    }

    TestResult::pass(name, status, duration_ms)
}
