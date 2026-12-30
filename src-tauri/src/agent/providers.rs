use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::agent::cli::AgentModel;
use crate::agent::config::{redact_secrets, AgentConfig, AgentError, ProviderKind, SecretString};
use crate::agent::guidance::GUIDANCE;
use crate::agent::local::body_within;
use crate::agent::usage::AnthropicTokens;
use crate::runtime::registry::CommandMeta;

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    pub thought_signature: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ChatMessage {
    User(String),
    Assistant {
        text: String,
        tool_calls: Vec<ToolCall>,
    },
    ToolResult {
        call_id: String,
        name: String,
        content: String,
        is_error: bool,
    },
}

/// The text, the tools it asks for, and how many tokens the chat holds if the provider says.
type Turn = (String, Vec<ToolCall>, Option<u64>);

impl ChatMessage {
    /// Roughly how many bytes this message adds to a request.
    pub fn byte_size(&self) -> usize {
        match self {
            Self::User(text) => text.len(),
            Self::ToolResult { content, .. } => content.len(),
            Self::Assistant { text, tool_calls } => {
                let calls = tool_calls.iter().map(|c| {
                    c.arguments.to_string().len()
                        + c.thought_signature.as_ref().map_or(0, String::len)
                });
                text.len() + calls.sum::<usize>()
            }
        }
    }
}

/// Marks ids made up here for calls Gemini sent without one; they are never sent back.
const GEMINI_LOCAL_ID: &str = "gemini_";

/// Servers of OpenAI's kind say how many tokens a reply took only if this asks for it.
const COUNT_TOKENS: &str = "stream_options";

/// Thinking counts toward this, so a low limit can end a turn before any answer.
const MAX_OUTPUT_TOKENS: u32 = 16_000;

pub const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LIST_PAGES: usize = 10;
/// For each page.
const MAX_LIST_BYTES: usize = 1024 * 1024;
const TOO_SLOW: &str = "The provider took too long to answer.";
const NOT_A_LIST: &str = "The reply wasn't a model list.";

pub fn http_client() -> Result<Client, AgentError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        // reqwest drops only `Authorization` across hosts, not `x-api-key` or `x-goog-api-key`.
        .redirect(Policy::none())
        .build()
        .map_err(|e| AgentError::Internal(e.to_string()))
}

pub async fn test_connection(
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
) -> Result<(), AgentError> {
    let resp = models_request(client, cfg, secret, &[])?
        .send()
        .await
        .map_err(|e| provider_err(e.to_string(), secret))?;
    check_status(resp, secret).await.map(|_| ())
}

/// The one place a key is sent to list models, for the connection test and the list.
fn models_request(
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
    query: &[(&str, &str)],
) -> Result<RequestBuilder, AgentError> {
    let path = match cfg.provider {
        ProviderKind::Anthropic => "/v1/models",
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => "/models",
        ProviderKind::Gemini => "/v1beta/models",
    };
    let mut url = format!("{}{path}", cfg.effective_base_url()?);
    if !query.is_empty() {
        url = Url::parse_with_params(&url, query)
            .map_err(|_| AgentError::InvalidParams("invalid base_url".into()))?
            .into();
    }
    Ok(auth(client.get(url), cfg.provider, secret).timeout(LIST_TIMEOUT))
}

#[derive(Debug, Serialize)]
pub struct ModelList {
    pub models: Vec<AgentModel>,
    /// The provider has more than were read.
    pub partial: bool,
}

/// The provider's models that can chat; `cfg.model` is not used. `limit` covers all the pages.
pub async fn list_models(
    limit: Duration,
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
) -> Result<ModelList, AgentError> {
    timeout(limit, read_model_pages(client, cfg, secret))
        .await
        .unwrap_or_else(|_| Err(no_list(TOO_SLOW)))
}

async fn read_model_pages(
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
) -> Result<ModelList, AgentError> {
    // The query that names a page, and what the first page is asked with.
    let (size, after) = match cfg.provider {
        ProviderKind::Anthropic => (Some(("limit", "1000")), "after_id"),
        ProviderKind::Gemini => (Some(("pageSize", "1000")), "pageToken"),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => (None, "after"),
    };
    let mut models = Vec::new();
    let mut next: Option<String> = None;
    let mut partial = false;
    let (mut readable, mut skipped) = (false, false);
    for _ in 0..MAX_LIST_PAGES {
        let mut query: Vec<_> = size.into_iter().collect();
        query.extend(next.as_deref().map(|token| (after, token)));
        let page = read_page(models_request(client, cfg, secret, &query)?).await?;
        let had = models.len();
        let rows = match cfg.provider {
            // Gemini leaves an empty list out, so then nothing else may be there but the next page.
            ProviderKind::Gemini => page.as_object().and_then(|page| {
                let bare = page.keys().all(|key| key == "nextPageToken");
                Some(page.get("models")).filter(|rows| rows.is_some() || bare)
            }),
            _ => page.get("data").map(Some),
        };
        match rows.ok_or_else(|| no_list(NOT_A_LIST))? {
            Some(Value::Array(rows)) => {
                for row in rows {
                    match chat_model(cfg.provider, row) {
                        Some(model) => {
                            readable = true;
                            models.extend(model);
                        }
                        None => skipped = true,
                    }
                }
            }
            // Older Ollama says `null`, not `[]`, when nothing is installed.
            None | Some(Value::Null) => {}
            Some(_) => return Err(no_list(NOT_A_LIST)),
        }
        let mut seen = BTreeSet::new();
        models.retain(|model: &AgentModel| seen.insert(model.id.clone()));
        let has_more = page["has_more"] == true;
        let asked_with = next.take();
        next = match cfg.provider {
            ProviderKind::Gemini => page["nextPageToken"].as_str(),
            _ if has_more => page["last_id"].as_str(),
            _ => None,
        }
        .filter(|token| !token.is_empty())
        .map(str::to_owned);
        partial = has_more || next.is_some();
        // A server that ignores `after` gives it all again. A Gemini page may hold no chat model.
        if cfg.provider != ProviderKind::Gemini && asked_with.is_some() && models.len() == had {
            partial = false;
            break;
        }
        if next.is_none() || next == asked_with {
            break;
        }
    }
    if skipped && !readable {
        return Err(no_list(NOT_A_LIST));
    }
    partial |= skipped;
    Ok(ModelList { models, partial })
}

/// One page of a model list. Errors never repeat the provider's words, which may hold the key.
async fn read_page(request: RequestBuilder) -> Result<Value, AgentError> {
    let unreachable = |e: reqwest::Error| {
        no_list(if e.is_timeout() {
            TOO_SLOW
        } else {
            "Couldn't reach the provider."
        })
    };
    let reply = request.send().await.map_err(unreachable)?;
    let code = reply.status();
    if !code.is_success() {
        return Err(match code.as_u16() {
            400 => no_list("The provider refused the request. Check the API key and address."),
            401 | 403 => no_list("The provider didn't accept the API key."),
            404 => no_list("This address has no model list."),
            429 => no_list("The provider says there were too many requests. Try again shortly."),
            _ if code.is_redirection() => {
                no_list("This address redirects elsewhere, which Cartridge doesn't follow.")
            }
            number => no_list(&format!("The provider answered with HTTP {number}.")),
        });
    }
    let body = body_within(reply, MAX_LIST_BYTES)
        .await
        .map_err(unreachable)?
        .ok_or_else(|| no_list("The model list is too large."))?;
    serde_json::from_slice(&body).map_err(|_| no_list(NOT_A_LIST))
}

fn no_list(why: &str) -> AgentError {
    AgentError::NoModelList(why.into())
}

/// `None` for a row that can't be read. `Some(None)` if the provider says it can't chat.
fn chat_model(provider: ProviderKind, row: &Value) -> Option<Option<AgentModel>> {
    let (id, name) = match provider {
        ProviderKind::Gemini => {
            let methods = row["supportedGenerationMethods"].as_array();
            if methods.is_some_and(|all| !all.iter().any(|one| one == "generateContent")) {
                return Some(None);
            }
            let id = row["name"].as_str()?;
            (id.strip_prefix("models/").unwrap_or(id), "displayName")
        }
        _ => (row["id"].as_str()?, "display_name"),
    };
    if id.trim().is_empty() {
        return None;
    }
    let name = row[name].as_str().filter(|name| !name.trim().is_empty());
    Some(Some(AgentModel {
        id: id.into(),
        name: name.unwrap_or(id).into(),
        is_default: false,
        efforts: Vec::new(),
        default_effort: None,
    }))
}

pub async fn stream_turn<F: FnMut(&str)>(
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
    messages: &[ChatMessage],
    tools: &[CommandMeta],
    cancel: &CancellationToken,
    on_delta: F,
) -> Result<Turn, AgentError> {
    let request = build_request(cfg.effective_base_url()?, cfg, messages, tools);
    stream(client, cfg, secret, request, cancel, on_delta).await
}

/// Asks for words only. The tools are still sent, because earlier messages use them.
/// Some servers ignore this, so a reply can still hold tool calls.
pub async fn stream_words_only<F: FnMut(&str)>(
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
    messages: &[ChatMessage],
    tools: &[CommandMeta],
    cancel: &CancellationToken,
    on_delta: F,
) -> Result<Turn, AgentError> {
    let mut request = build_request(cfg.effective_base_url()?, cfg, messages, tools);
    let (field, off) = match cfg.provider {
        ProviderKind::Anthropic => ("tool_choice", json!({"type": "none"})),
        ProviderKind::Gemini => (
            "toolConfig",
            json!({"functionCallingConfig": {"mode": "NONE"}}),
        ),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => ("tool_choice", json!("none")),
    };
    request.1[field] = off;
    stream(client, cfg, secret, request, cancel, on_delta).await
}

async fn stream<F: FnMut(&str)>(
    client: &Client,
    cfg: &AgentConfig,
    secret: Option<&SecretString>,
    (url, mut body): (String, Value),
    cancel: &CancellationToken,
    mut on_delta: F,
) -> Result<Turn, AgentError> {
    let open = async {
        loop {
            let req = auth(client.post(&url), cfg.provider, secret).json(&body);
            let resp = req.send().await;
            let resp = resp.map_err(|e| provider_err(e.to_string(), secret))?;
            let code = resp.status();
            if code.is_success() {
                return Ok(resp);
            }
            let said = resp.text().await.unwrap_or_default();
            // Some servers refuse a field they don't know, often without naming it.
            let unclear = cfg.provider == ProviderKind::OpenAiCompatible;
            let refused =
                matches!(code.as_u16(), 400 | 422) && (unclear || said.contains(COUNT_TOKENS));
            let fields = body.as_object_mut().filter(|_| refused);
            if fields.and_then(|f| f.remove(COUNT_TOKENS)).is_none() {
                return Err(status_err(code, &said, secret));
            }
        }
    };
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(AgentError::Cancelled),
        r = open => r?,
    };
    let mut stream = resp.bytes_stream();
    let mut acc = StreamAcc::default();
    let mut raw = Vec::new();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(AgentError::Cancelled),
            item = stream.next() => item,
        };
        let Some(chunk) = next else { break };
        raw.extend_from_slice(&chunk.map_err(|e| provider_err(e.to_string(), secret))?);
        while let Some(pos) = raw.iter().position(|&b| b == b'\n') {
            let line = String::from_utf8_lossy(&raw[..pos])
                .trim_end_matches('\r')
                .to_owned();
            raw.drain(..=pos);
            handle_sse_line(cfg.provider, secret, &line, &mut acc, &mut on_delta)?;
        }
    }
    if !raw.is_empty() {
        handle_sse_line(
            cfg.provider,
            secret,
            String::from_utf8_lossy(&raw).trim(),
            &mut acc,
            &mut on_delta,
        )?;
    }
    acc.finish()
}

async fn check_status(
    resp: Response,
    secret: Option<&SecretString>,
) -> Result<Response, AgentError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let code = resp.status();
    let said = resp.text().await.unwrap_or_default();
    Err(status_err(code, &said, secret))
}

fn status_err(code: StatusCode, said: &str, secret: Option<&SecretString>) -> AgentError {
    match provider_err(format!("HTTP {code}: {said}"), secret) {
        AgentError::Provider(msg) if matches!(code.as_u16(), 400 | 413) => {
            AgentError::Rejected(msg)
        }
        err => err,
    }
}

fn auth(req: RequestBuilder, p: ProviderKind, s: Option<&SecretString>) -> RequestBuilder {
    match (p, s) {
        (ProviderKind::Anthropic, Some(k)) => req
            .header("x-api-key", k.expose())
            .header("anthropic-version", "2023-06-01"),
        (ProviderKind::Anthropic, None) => req.header("anthropic-version", "2023-06-01"),
        (ProviderKind::Gemini, Some(k)) => req.header("x-goog-api-key", k.expose()),
        (ProviderKind::OpenAi | ProviderKind::OpenAiCompatible, Some(k)) => {
            req.bearer_auth(k.expose())
        }
        (_, None) => req,
    }
}

fn provider_err(raw: String, secret: Option<&SecretString>) -> AgentError {
    let clean = redact_secrets(&raw, secret.map(SecretString::expose));
    AgentError::Provider(clean.chars().take(400).collect())
}

fn build_request(
    base: &str,
    cfg: &AgentConfig,
    msgs: &[ChatMessage],
    tools: &[CommandMeta],
) -> (String, Value) {
    match cfg.provider {
        ProviderKind::Anthropic => {
            let m: Vec<Value> = msgs.iter().map(msg_anthropic).collect();
            let t: Vec<Value> = tools.iter().map(|s| json!({"name": s.name, "description": s.description, "input_schema": s.input_schema})).collect();
            (
                format!("{base}/v1/messages"),
                json!({"model": cfg.model, "max_tokens": MAX_OUTPUT_TOKENS, "stream": true, "system": GUIDANCE, "messages": m, "tools": t}),
            )
        }
        ProviderKind::Gemini => {
            let c = contents_gemini(msgs);
            let d: Vec<Value> = tools.iter().map(|s| json!({"name": s.name, "description": s.description, "parametersJsonSchema": s.input_schema})).collect();
            let mut body =
                json!({"systemInstruction": {"parts": [{"text": GUIDANCE}]}, "contents": c});
            if !d.is_empty() {
                body["tools"] = json!([{"functionDeclarations": d}]);
            }
            (
                format!(
                    "{base}/v1beta/models/{}:streamGenerateContent?alt=sse",
                    cfg.model
                ),
                body,
            )
        }
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            let system = json!({"role": "system", "content": GUIDANCE});
            let m: Vec<Value> = std::iter::once(system)
                .chain(msgs.iter().map(msg_openai))
                .collect();
            let t: Vec<Value> = tools.iter().map(|s| json!({"type": "function", "function": {"name": s.name, "description": s.description, "parameters": s.input_schema}})).collect();
            (
                format!("{base}/chat/completions"),
                json!({"model": cfg.model, "stream": true, COUNT_TOKENS: {"include_usage": true}, "messages": m, "tools": t}),
            )
        }
    }
}

fn msg_anthropic(m: &ChatMessage) -> Value {
    match m {
        ChatMessage::User(t) => json!({"role": "user", "content": t}),
        ChatMessage::Assistant { text, tool_calls } => {
            let mut b: Vec<Value> = (!text.is_empty())
                .then(|| json!({"type": "text", "text": text}))
                .into_iter()
                .collect();
            b.extend(tool_calls.iter().map(
                |c| json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments}),
            ));
            json!({"role": "assistant", "content": b})
        }
        ChatMessage::ToolResult {
            call_id,
            content,
            is_error,
            ..
        } => {
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": call_id, "content": content, "is_error": is_error}]})
        }
    }
}

/// Gemini answers 400 unless the results of parallel calls share one content, in call order.
fn contents_gemini(msgs: &[ChatMessage]) -> Vec<Value> {
    let is_result = |m: &ChatMessage| matches!(m, ChatMessage::ToolResult { .. });
    msgs.chunk_by(|a, b| is_result(a) && is_result(b))
        .map(|group| {
            let from_model = matches!(group, [ChatMessage::Assistant { .. }]);
            let parts: Vec<Value> = group.iter().flat_map(parts_gemini).collect();
            json!({"role": if from_model { "model" } else { "user" }, "parts": parts})
        })
        .collect()
}

fn parts_gemini(m: &ChatMessage) -> Vec<Value> {
    let with_id = |mut call: Value, id: &str| {
        if !id.starts_with(GEMINI_LOCAL_ID) {
            call["id"] = json!(id);
        }
        call
    };
    match m {
        ChatMessage::User(t) => vec![json!({"text": t})],
        ChatMessage::Assistant { text, tool_calls } => {
            let mut p: Vec<Value> = (!text.is_empty())
                .then(|| json!({"text": text}))
                .into_iter()
                .collect();
            p.extend(tool_calls.iter().map(|c| {
                let call = with_id(json!({"name": c.name, "args": c.arguments}), &c.id);
                let mut part = json!({"functionCall": call});
                if let Some(sig) = &c.thought_signature {
                    part["thoughtSignature"] = Value::String(sig.clone());
                }
                part
            }));
            p
        }
        ChatMessage::ToolResult {
            call_id,
            name,
            content,
            ..
        } => {
            let response = json!({"name": name, "response": {"output": content}});
            vec![json!({"functionResponse": with_id(response, call_id)})]
        }
    }
}

fn msg_openai(m: &ChatMessage) -> Value {
    match m {
        ChatMessage::User(t) => json!({"role": "user", "content": t}),
        ChatMessage::Assistant { text, tool_calls } => {
            let mut o = json!({"role": "assistant", "content": text});
            if !tool_calls.is_empty() {
                o["tool_calls"] = Value::Array(tool_calls.iter().map(|c| {
                    json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments.to_string()}})
                }).collect());
            }
            o
        }
        ChatMessage::ToolResult {
            call_id, content, ..
        } => json!({"role": "tool", "tool_call_id": call_id, "content": content}),
    }
}

#[derive(Default)]
struct StreamAcc {
    text: String,
    pending: BTreeMap<usize, (String, String, String)>,
    calls: Vec<ToolCall>,
    stopped_early: Option<String>,
    anthropic: AnthropicTokens,
    tokens: Option<u64>,
}

impl StreamAcc {
    fn finish(mut self) -> Result<Turn, AgentError> {
        // Checked first: tool arguments cut off mid-way would otherwise read as malformed.
        if let Some(reason) = self.stopped_early {
            return Err(AgentError::Provider(format!(
                "the model stopped early ({reason}), so this reply is incomplete"
            )));
        }
        for (i, (id, name, args)) in self.pending {
            if !name.is_empty() {
                let arguments = if args.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&args).map_err(|e| {
                        AgentError::Provider(format!("malformed tool arguments for '{name}': {e}"))
                    })?
                };
                let id = if id.is_empty() {
                    format!("call_{i}")
                } else {
                    id
                };
                self.calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                    thought_signature: None,
                });
            }
        }
        Ok((self.text, self.calls, self.tokens))
    }
}

fn handle_sse_line<F: FnMut(&str)>(
    p: ProviderKind,
    secret: Option<&SecretString>,
    line: &str,
    acc: &mut StreamAcc,
    on_delta: &mut F,
) -> Result<(), AgentError> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
        return Ok(());
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(());
    }
    let v: Value = serde_json::from_str(data)
        .map_err(|e| AgentError::Provider(format!("malformed SSE JSON: {e}")))?;
    if v.get("type").and_then(Value::as_str) == Some("error") || v.get("error").is_some() {
        let detail = v
            .get("error")
            .map(Value::to_string)
            .unwrap_or_else(|| data.to_owned());
        return Err(provider_err(detail, secret));
    }
    let s = |ptr: &str| v.pointer(ptr).and_then(Value::as_str);
    let stop = match p {
        ProviderKind::Anthropic => s("/delta/stop_reason").filter(|r| {
            matches!(
                *r,
                "max_tokens" | "model_context_window_exceeded" | "refusal"
            )
        }),
        ProviderKind::Gemini => s("/candidates/0/finishReason").filter(|r| *r != "STOP"),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            s("/choices/0/finish_reason").filter(|r| matches!(*r, "length" | "content_filter"))
        }
    };
    if let Some(reason) = stop {
        acc.stopped_early = Some(reason.to_owned());
    }
    let tokens = match p {
        ProviderKind::Anthropic => acc.anthropic.count(&v),
        ProviderKind::Gemini => v["usageMetadata"]["totalTokenCount"].as_u64(),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            v["usage"]["total_tokens"].as_u64()
        }
    };
    acc.tokens = tokens.or(acc.tokens);
    let mut emit = |t: &str| {
        acc.text.push_str(t);
        on_delta(t);
    };
    match p {
        ProviderKind::Anthropic => match s("/type") {
            Some("content_block_start") if s("/content_block/type") == Some("tool_use") => {
                let idx = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                acc.pending.insert(
                    idx,
                    (
                        s("/content_block/id").unwrap_or("").into(),
                        s("/content_block/name").unwrap_or("").into(),
                        String::new(),
                    ),
                );
            }
            Some("content_block_delta") => match s("/delta/type") {
                Some("text_delta") => {
                    if let Some(t) = s("/delta/text") {
                        emit(t);
                    }
                }
                Some("input_json_delta") => {
                    let idx = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if let (Some(e), Some(part)) =
                        (acc.pending.get_mut(&idx), s("/delta/partial_json"))
                    {
                        e.2.push_str(part);
                    }
                }
                _ => {}
            },
            _ => {}
        },
        ProviderKind::Gemini => {
            for part in v
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    emit(t);
                }
                if let Some(name) = part.pointer("/functionCall/name").and_then(Value::as_str) {
                    let id = part
                        .pointer("/functionCall/id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map_or_else(
                            || format!("{GEMINI_LOCAL_ID}{}", acc.calls.len()),
                            str::to_owned,
                        );
                    let arguments = part
                        .pointer("/functionCall/args")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let thought_signature = part
                        .get("thoughtSignature")
                        .or_else(|| part.get("thought_signature"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    acc.calls.push(ToolCall {
                        id,
                        name: name.into(),
                        arguments,
                        thought_signature,
                    });
                }
            }
        }
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            if let Some(t) = s("/choices/0/delta/content") {
                emit(t);
            }
            for tc in v
                .pointer("/choices/0/delta/tool_calls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let e = acc
                    .pending
                    .entry(tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize)
                    .or_default();
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    e.0.push_str(id);
                }
                if let Some(n) = tc.pointer("/function/name").and_then(Value::as_str) {
                    e.1.push_str(n);
                }
                if let Some(a) = tc.pointer("/function/arguments").and_then(Value::as_str) {
                    e.2.push_str(a);
                }
            }
        }
    }
    Ok(())
}
