use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::Result;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ValidationState {
    Ok,
    Rejected,
    Offline,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidateResult {
    pub state: ValidationState,
    pub http_status: Option<u16>,
    pub model_count: Option<usize>,
    pub latency_ms: u64,
}

/// GET {base}/v1/models with the bearer. Never fails the configure flow —
/// offline is a state, not an error.
pub async fn validate_key(secret: &str, relay_base_url: &str) -> Result<ValidateResult> {
    let start = Instant::now();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let url = format!("{}/v1/models", relay_base_url.trim_end_matches('/'));
    let response = client.get(&url).bearer_auth(secret).send().await;

    let latency_ms = start.elapsed().as_millis() as u64;
    match response {
        Ok(response) => {
            let status = response.status();
            if status.is_success() {
                let model_count =
                    response
                        .json::<serde_json::Value>()
                        .await
                        .ok()
                        .and_then(|body| {
                            body.get("data")
                                .and_then(serde_json::Value::as_array)
                                .map(Vec::len)
                        });
                Ok(ValidateResult {
                    state: ValidationState::Ok,
                    http_status: Some(status.as_u16()),
                    model_count,
                    latency_ms,
                })
            } else {
                Ok(ValidateResult {
                    state: ValidationState::Rejected,
                    http_status: Some(status.as_u16()),
                    model_count: None,
                    latency_ms,
                })
            }
        }
        Err(_) => Ok(ValidateResult {
            state: ValidationState::Offline,
            http_status: None,
            model_count: None,
            latency_ms,
        }),
    }
}
