//! Logic AI. The assistant can only talk and suggest trade values; it has no
//! way to place, change or close an order.

use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    Groq,
    OpenRouter,
    Nvidia,
    Cloudflare,
}

impl Provider {
    pub const ALL: [Provider; 4] = [
        Provider::Groq,
        Provider::OpenRouter,
        Provider::Nvidia,
        Provider::Cloudflare,
    ];

    /// Best first; the first one the account offers is selected.
    fn preferred(self) -> &'static [&'static str] {
        match self {
            Provider::Groq => &["openai/gpt-oss-120b", "llama-3.3-70b-versatile"],
            Provider::OpenRouter => &["openrouter/free"],
            Provider::Nvidia => &["meta/llama-3.3-70b-instruct", "meta/llama-3.1-8b-instruct"],
            Provider::Cloudflare => &[
                "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
                "@cf/openai/gpt-oss-120b",
                "@cf/openai/gpt-oss-20b",
                "@cf/meta/llama-3.1-8b-instruct-fast",
            ],
        }
    }
}

impl std::fmt::Display for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Provider::Groq => "Groq",
            Provider::OpenRouter => "OpenRouter",
            Provider::Nvidia => "NVIDIA",
            Provider::Cloudflare => "Cloudflare",
        })
    }
}

/// API key (and Cloudflare account id). `Debug` never prints them.
#[derive(Clone)]
pub struct Key {
    pub key: String,
    pub account: String,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// The second name is where test builds kept keys.
const APPS: [&str; 2] = ["logilator", "project2"];

fn entry(app: &str, provider: Provider) -> Result<keyring::Entry, String> {
    keyring::Entry::new(&format!("{app}.ai-{provider}"), "api")
        .map_err(|e| format!("Keychain unavailable: {e}"))
}

pub fn load_key(provider: Provider) -> Option<Key> {
    let stored = APPS
        .iter()
        .find_map(|app| entry(app, provider).ok()?.get_password().ok())?;
    let (key, account) = stored.split_once('\n')?;
    Some(Key {
        key: key.to_string(),
        account: account.to_string(),
    })
}

pub fn save_key(provider: Provider, key: &Key) -> Result<(), String> {
    entry(APPS[0], provider)?
        .set_password(&format!("{}\n{}", key.key, key.account))
        .map_err(|e| format!("Could not save to the keychain: {e}"))
}

pub fn delete_key(provider: Provider) -> Result<(), String> {
    for app in APPS {
        match entry(app, provider)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(format!("Could not remove the key: {e}")),
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub from_user: bool,
    pub text: String,
}

fn base(provider: Provider, account: &str) -> Result<String, String> {
    Ok(match provider {
        Provider::Groq => "https://api.groq.com/openai/v1".into(),
        Provider::OpenRouter => "https://openrouter.ai/api/v1".into(),
        Provider::Nvidia => "https://integrate.api.nvidia.com/v1".into(),
        Provider::Cloudflare => {
            if account.is_empty() || !account.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err("That Cloudflare account ID does not look right.".into());
            }
            format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/v1")
        }
    })
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        // between pieces of a reply, not for the whole reply
        .read_timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
}

fn problem(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["errors"][0]["message"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let hint = match status {
        401 | 403 => "The provider rejected the key",
        404 => "That model is not available",
        429 => "Rate limit reached, try again shortly",
        _ => "The provider returned an error",
    };
    format!("{hint} (HTTP {status}). {detail}")
}

/// Chat models this key can use, the recommended one first.
pub async fn models(provider: Provider, key: &Key) -> Result<Vec<String>, String> {
    // Cloudflare has no OpenAI-style list.
    if provider == Provider::Cloudflare {
        base(provider, &key.account)?;
        return Ok(provider.preferred().iter().map(|m| m.to_string()).collect());
    }
    let url = format!("{}/models", base(provider, &key.account)?);
    // OpenRouter lists models without a key, so the key is checked on its own.
    if provider == Provider::OpenRouter {
        get(&format!("{}/key", base(provider, "")?), &key.key).await?;
    }
    let body = get(&url, &key.key).await?;
    Ok(pick_models(provider, &body))
}

async fn get(url: &str, key: &str) -> Result<Value, String> {
    let response = http()
        .get(url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| format!("Could not reach the provider ({}).", e.without_url()))?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    if status != 200 {
        return Err(problem(status, &body));
    }
    serde_json::from_str(&body).map_err(|_| "Unexpected reply from the provider.".into())
}

fn pick_models(provider: Provider, body: &Value) -> Vec<String> {
    const NOT_CHAT: [&str; 12] = [
        "whisper",
        "tts",
        "embed",
        "guard",
        "rerank",
        "image",
        "audio",
        "vision-encoder",
        "ocr",
        "reward",
        "safety",
        "clip",
    ];
    let mut models: Vec<String> = body["data"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .filter(|id| {
            let lower = id.to_lowercase();
            !NOT_CHAT.iter().any(|word| lower.contains(word))
        })
        // Only free OpenRouter models, so no credits are spent by surprise.
        .filter(|id| provider != Provider::OpenRouter || id.ends_with(":free"))
        .map(str::to_string)
        .collect();
    models.sort();
    if provider == Provider::OpenRouter {
        models.insert(0, "openrouter/free".into());
    }
    for wanted in provider.preferred().iter().rev() {
        if let Some(i) = models.iter().position(|m| m == wanted) {
            let model = models.remove(i);
            models.insert(0, model);
        }
    }
    models
}

const SYSTEM: &str = "You are Logic AI, the assistant inside a crypto futures charting and \
position-size app. Answer questions about trading mechanics, risk and the numbers shown. Be \
concise and professional, in plain text without markdown tables. You are not a financial \
advisor: never promise profits and never push the user into a trade.\n\
You cannot place, change or close orders, move funds or read keys. When the user asks you to \
set up a trade and you know the direction, entry, stop loss and take profit, END the reply with \
one fenced block named trade holding a JSON object, for example:\n\
```trade\n{\"side\":\"long\",\"balance\":1000,\"riskPct\":1,\"entry\":2000,\"stopLoss\":1980,\
\"takeProfit\":2040}\n```\n\
balance and riskPct are optional. This only offers the values to the calculator; the user \
reviews and places any order themselves. If something is missing, ask. A long needs stop loss \
below entry below take profit; a short the opposite.";

/// Trade values offered by the assistant.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub short: bool,
    pub balance: Option<f64>,
    pub risk_pct: Option<f64>,
    pub entry: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
}

/// Splits a finished reply into what to show and the trade it offers, if that
/// trade's levels are on the correct sides.
pub fn split_reply(reply: &str) -> (String, Option<Suggestion>) {
    let Some((before, rest)) = reply.rsplit_once("```trade") else {
        return (reply.trim().to_string(), None);
    };
    let block = rest.split("```").next().unwrap_or_default();
    let parse = || {
        let v: Value = serde_json::from_str(block.trim()).ok()?;
        let positive = |name: &str| v[name].as_f64().filter(|n| n.is_finite() && *n > 0.0);
        let short = match v["side"].as_str()? {
            "long" => false,
            "short" => true,
            _ => return None,
        };
        let s = Suggestion {
            short,
            balance: positive("balance"),
            risk_pct: positive("riskPct").filter(|r| *r <= 100.0),
            entry: positive("entry")?,
            stop_loss: positive("stopLoss")?,
            take_profit: positive("takeProfit")?,
        };
        let ordered = if short {
            s.take_profit < s.entry && s.entry < s.stop_loss
        } else {
            s.stop_loss < s.entry && s.entry < s.take_profit
        };
        ordered.then_some(s)
    };
    (before.trim().to_string(), parse())
}

/// The text carried by one line of a streamed reply.
fn delta(line: &str) -> Option<String> {
    let data = line.strip_prefix("data:")?.trim();
    let value: Value = serde_json::from_str(data).ok()?;
    value["choices"][0]["delta"]["content"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn request_body(model: &str, turns: &[Turn], context: &str) -> Value {
    let mut messages = vec![json!({
        "role": "system",
        "content": format!("{SYSTEM}\n\nCalculator now: {context}"),
    })];
    // the recent part of the conversation is enough
    let recent = turns.len().saturating_sub(12);
    messages.extend(turns[recent..].iter().map(
        |t| json!({"role": if t.from_user { "user" } else { "assistant" }, "content": t.text}),
    ));
    json!({"model": model, "messages": messages, "stream": true, "max_tokens": 1500})
}

/// Streams a reply, calling `on_text` with each new piece.
pub async fn chat(
    provider: Provider,
    key: &Key,
    model: &str,
    turns: &[Turn],
    context: &str,
    on_text: impl FnMut(String),
) -> Result<(), String> {
    let url = format!("{}/chat/completions", base(provider, &key.account)?);
    stream(
        &url,
        &key.key,
        &request_body(model, turns, context),
        on_text,
    )
    .await
}

async fn stream(
    url: &str,
    key: &str,
    body: &Value,
    mut on_text: impl FnMut(String),
) -> Result<(), String> {
    let mut response = http()
        .post(url)
        .bearer_auth(key)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("Could not reach the provider ({}).", e.without_url()))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(problem(status, &response.text().await.unwrap_or_default()));
    }
    // Lines are cut on bytes, so characters split across pieces stay whole.
    let mut pending = Vec::new();
    let mut received = false;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The reply was interrupted.".to_string())?
    {
        pending.extend_from_slice(&chunk);
        while let Some(end) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            if let Some(piece) = delta(String::from_utf8_lossy(&line).trim_end()) {
                received = true;
                on_text(piece);
            }
        }
    }
    if received {
        Ok(())
    } else {
        Err("The model sent an empty reply. Try another model.".into())
    }
}

#[cfg(test)]
mod tests;
