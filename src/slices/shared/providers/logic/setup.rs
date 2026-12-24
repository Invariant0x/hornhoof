//! Public input validation delegates directly to `runtime::endpoint::normalize`,
//! so setup validation and the native runtime share one source of truth.
use super::runtime::{
    endpoint::{self, Endpoint, Invalid, Kind, Protocol},
    filters::Secret,
};
use serde_json::{Value, json};

const ADDRESS: &str = "Invalid model endpoint";
const KEY: &str = "Invalid API key";

pub(super) fn validate(body: &Value) -> Result<(), &'static str> {
    let raw_kind = body["kind"]
        .as_str()
        .filter(|k| super::profiles::supported(k))
        .ok_or("Unknown provider")?;
    let key = match body.get("key") {
        None | Some(Value::Null) => "",
        Some(Value::String(s)) => s.trim(),
        _ => return Err(KEY),
    };
    let address = ["protocol", "baseUrl", "model"]
        .iter()
        .any(|k| body.get(*k).is_some());
    let Some(kind) = Kind::parse(raw_kind) else {
        if address || body.get("key").is_some() {
            return Err("Unexpected subscription settings");
        }
        return Ok(());
    };
    if matches!(kind, Kind::Glm | Kind::Api) && address {
        return Err("Fixed provider settings");
    }
    let protocol = match kind {
        Kind::Api => Protocol::OpenAi,
        Kind::Glm => Protocol::Anthropic,
        Kind::CustomApi | Kind::LocalModel => body["protocol"]
            .as_str()
            .and_then(Protocol::parse)
            .ok_or("Invalid protocol")?,
    };
    let (base_url, model) = if matches!(kind, Kind::Glm | Kind::Api) {
        (String::new(), String::new())
    } else {
        let model = body["model"].as_str().ok_or(ADDRESS)?.to_string();
        let base_url = body["baseUrl"].as_str().ok_or(ADDRESS)?.to_string();
        (base_url, model)
    };
    let mut ep = Endpoint {
        model,
        protocol,
        base_url,
        key: Secret::new(key.to_string()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(kind, &mut ep).map_err(|err| match err {
        Invalid::Key => KEY,
        Invalid::Protocol => "Invalid protocol",
        Invalid::Model => "Invalid model",
        Invalid::Address => ADDRESS,
    })
}

pub(super) fn settings(body: &Value) -> Value {
    let mut out = json!({});
    for key in ["protocol", "baseUrl", "model", "key"] {
        if let Some(text) = body[key].as_str() {
            out[key] = json!(text.trim())
        }
    }
    if body["kind"] == "api" {
        out["model"] = json!("gpt-5")
    }
    out
}
