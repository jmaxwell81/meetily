//! "Strata (local)" preset for the custom OpenAI-compatible provider.
//!
//! Strata is a local OpenAI-style LLM server. It needs no API key, so the
//! preset is just a base URL plus a model id read from `GET /v1/models`.
//! The choice is stored in the existing `customOpenAIConfig` setting; no new
//! provider variant or DB column exists.

use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const STRATA_DEFAULT_ENDPOINT: &str = "http://127.0.0.1:8082/v1";
/// Short on purpose: a stopped Strata must produce an error, not a hang.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StrataPreset {
    pub endpoint: String,
    pub model: String,
    pub models: Vec<String>,
}

#[derive(Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
}

/// True when `endpoint` is the local Strata server (localhost == 127.0.0.1).
pub fn is_strata_endpoint(endpoint: &str) -> bool {
    let norm = |e: &str| e.trim().trim_end_matches('/').to_lowercase().replace("://localhost:", "://127.0.0.1:");
    norm(endpoint) == norm(STRATA_DEFAULT_ENDPOINT)
}

/// Trim, default to the Strata URL when blank, and require http(s).
pub fn normalize_endpoint(endpoint: Option<&str>) -> Result<String, String> {
    let raw = endpoint.map(str::trim).filter(|e| !e.is_empty()).unwrap_or(STRATA_DEFAULT_ENDPOINT);
    if !raw.starts_with("http://") && !raw.starts_with("https://") {
        return Err("Endpoint must start with http:// or https://".to_string());
    }
    Ok(raw.trim_end_matches('/').to_string())
}

/// Model ids from an OpenAI `/v1/models` body, in server order.
pub fn parse_models(body: &str) -> Result<Vec<String>, String> {
    let parsed: ModelsResponse = serde_json::from_str(body)
        .map_err(|_| "Server answered, but not with an OpenAI /v1/models list".to_string())?;
    let ids: Vec<String> = parsed.data.into_iter().map(|m| m.id).filter(|id| !id.is_empty()).collect();
    if ids.is_empty() {
        return Err("Strata is up but reports no models (nothing loaded)".to_string());
    }
    Ok(ids)
}

/// Keep the user's model when the server still lists it, else take the first.
pub fn choose_model(models: &[String], current: Option<&str>) -> Option<String> {
    current
        .filter(|c| models.iter().any(|m| m == c))
        .map(str::to_string)
        .or_else(|| models.first().cloned())
}

/// Tauri command: probe Strata's `/v1/models` and build the preset.
#[tauri::command]
pub async fn api_strata_discover(
    endpoint: Option<String>,
    current_model: Option<String>,
) -> Result<StrataPreset, String> {
    let endpoint = normalize_endpoint(endpoint.as_deref())?;
    let client = reqwest::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;
    let url = format!("{}/models", endpoint);
    let response = client.get(&url).send().await.map_err(|e| {
        if e.is_timeout() {
            format!("Strata did not answer within {}s at {}. Is strata.service running?", PROBE_TIMEOUT.as_secs(), endpoint)
        } else if e.is_connect() {
            format!("Cannot reach Strata at {}. Is strata.service running?", endpoint)
        } else {
            format!("Strata request failed at {}: {}", endpoint, e.without_url())
        }
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Strata at {} answered HTTP {}", endpoint, status.as_u16()));
    }
    let body = response.text().await.map_err(|e| format!("Could not read Strata reply: {}", e.without_url()))?;
    let models = parse_models(&body)?;
    let model = choose_model(&models, current_model.as_deref()).expect("models is non-empty");
    Ok(StrataPreset { endpoint, model, models })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_BODY: &str = r#"{"object":"list","data":[{"id":"qwen3.8-flash-next-iq3_xxs","object":"model","status":{"value":"loaded"}}]}"#;

    #[test]
    fn blank_endpoint_falls_back_to_strata_default() {
        assert_eq!(normalize_endpoint(None).unwrap(), STRATA_DEFAULT_ENDPOINT);
        assert_eq!(normalize_endpoint(Some("  ")).unwrap(), STRATA_DEFAULT_ENDPOINT);
    }

    #[test]
    fn endpoint_is_trimmed_and_scheme_checked() {
        assert_eq!(normalize_endpoint(Some(" http://h:1/v1/ ")).unwrap(), "http://h:1/v1");
        assert!(normalize_endpoint(Some("ftp://x")).is_err());
        assert!(normalize_endpoint(Some("127.0.0.1:8082")).is_err());
    }

    #[test]
    fn strata_endpoint_matches_like_the_frontend() {
        assert!(is_strata_endpoint(" http://localhost:8082/v1/ "));
        assert!(!is_strata_endpoint("http://127.0.0.1:8000/v1"));
    }

    #[test]
    fn parses_strata_models_body() {
        assert_eq!(parse_models(REAL_BODY).unwrap(), vec!["qwen3.8-flash-next-iq3_xxs"]);
    }

    #[test]
    fn empty_or_foreign_body_is_an_error() {
        assert!(parse_models(r#"{"data":[]}"#).unwrap_err().contains("no models"));
        assert!(parse_models("<html>").is_err());
    }

    #[test]
    fn model_choice_keeps_current_when_listed() {
        let m = vec!["a".to_string(), "b".to_string()];
        assert_eq!(choose_model(&m, Some("b")).as_deref(), Some("b"));
        assert_eq!(choose_model(&m, Some("gone")).as_deref(), Some("a"));
        assert_eq!(choose_model(&m, None).as_deref(), Some("a"));
        assert_eq!(choose_model(&[], Some("a")), None);
    }

    #[tokio::test]
    async fn discover_reports_down_server_quickly() {
        // Port 1 on loopback refuses connections.
        let started = std::time::Instant::now();
        let err = api_strata_discover(Some("http://127.0.0.1:1/v1".into()), None).await.unwrap_err();
        assert!(err.contains("Cannot reach Strata"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
