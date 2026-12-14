//! `GM_xmlhttpRequest`: requests leave from Rust, limited to the script's
//! `@connect` hosts, so the page's CORS and CSP rules do not apply.

use super::Meta;
use base64::Engine as _;
use serde::Deserialize;
use std::{collections::HashMap, time::Duration};
use tauri::Url;

const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub(crate) struct Request {
    pub id: String,
    pub reply: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub data: Option<String>,
    #[serde(default)]
    pub binary: bool,
    #[serde(default)]
    pub timeout: f64,
}

fn loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// `page` is the address of the document that made the request.
pub(crate) fn allowed(meta: &Meta, page: &Url, target: &Url) -> bool {
    if !matches!(target.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = target.host_str() else {
        return false;
    };
    let own = page.host_str() == Some(host);
    meta.connect.iter().any(|rule| match rule.as_str() {
        "*" => true,
        "self" => own,
        rule => {
            host == rule
                || host.ends_with(&format!(".{rule}"))
                || (rule == "localhost" && loopback(host))
        }
    }) || own
}

async fn perform(meta: &Meta, page: &Url, request: &Request) -> Result<serde_json::Value, String> {
    let target = Url::parse(&request.url).map_err(|_| "Invalid request address")?;
    if !allowed(meta, page, &target) {
        return Err(format!(
            "{} is not listed in the script's @connect lines",
            target.host_str().unwrap_or("that address")
        ));
    }
    let rules = Meta {
        connect: meta.connect.clone(),
        ..Meta::default()
    };
    let origin = page.clone();
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() < 10 && allowed(&rules, &origin, attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("redirect is not allowed by @connect")
        }
    });
    let timeout = if request.timeout >= 1.0 {
        Duration::from_millis(request.timeout.min(120_000.0) as u64)
    } else {
        Duration::from_secs(60)
    };
    let mut client = reqwest::Client::builder().redirect(policy).timeout(timeout);
    // A local API must never be sent to a configured proxy.
    if target.host_str().is_some_and(loopback) {
        client = client.no_proxy();
    }
    let client = client.build().map_err(|error| error.to_string())?;
    let method = reqwest::Method::from_bytes(request.method.to_ascii_uppercase().as_bytes())
        .map_err(|_| "Invalid request method")?;
    let mut builder = client.request(method, target);
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    if let Some(data) = &request.data {
        builder = builder.body(data.clone());
    }
    let failed = |error: reqwest::Error| {
        if error.is_timeout() {
            "timeout".to_owned()
        } else {
            error.to_string()
        }
    };
    let mut response = builder.send().await.map_err(failed)?;
    let status = response.status();
    let final_url = response.url().to_string();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let headers: String = response
        .headers()
        .iter()
        .map(|(name, value)| format!("{name}: {}\r\n", value.to_str().unwrap_or_default()))
        .collect();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("The response is larger than 8 MB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = if request.binary {
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(serde_json::json!({
        "id": request.id,
        "status": status.as_u16(),
        "statusText": status.canonical_reason().unwrap_or_default(),
        "finalUrl": final_url,
        "headers": headers,
        "contentType": content_type,
        "body": body,
    }))
}

/// Always produces a reply object for the script, successful or not.
pub(crate) async fn run(meta: Meta, page: Url, request: Request) -> serde_json::Value {
    perform(&meta, &page, &request)
        .await
        .unwrap_or_else(|error| {
            serde_json::json!({
                "id": request.id,
                "timeout": error == "timeout",
                "error": error,
            })
        })
}
