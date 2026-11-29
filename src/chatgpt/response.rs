use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::AtomicBool;

use serde_json::Value;

use super::{Error, Reply, Result, oauth};

const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_ANSWER: usize = 64 * 1024;

pub(super) fn read_answer(
    mut reply: ureq::http::Response<ureq::Body>,
    cancelled: &AtomicBool,
) -> Result<Reply> {
    oauth::check_cancelled(cancelled)?;
    let status = reply.status();
    let media_type = reply
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(str::trim);
    let format = match media_type {
        Some(kind) if kind.eq_ignore_ascii_case("text/event-stream") => "event stream",
        Some(kind)
            if kind.eq_ignore_ascii_case("application/json")
                || kind.eq_ignore_ascii_case("application/problem+json") =>
        {
            "JSON"
        }
        Some(kind) if kind.eq_ignore_ascii_case("text/html") => "HTML",
        None => "missing content type",
        _ => "unexpected content type",
    };
    let request_id = reply
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|id| {
            id.strip_prefix("req_").is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix.len() <= 64
                    && suffix.bytes().all(|b| b.is_ascii_hexdigit())
            })
        })
        .map(ToOwned::to_owned);
    let result = match (status.is_success(), format) {
        (true, "event stream") => parse_stream(reply.body_mut().as_reader(), cancelled),
        (success, "JSON") => read_json_answer(
            reply.body_mut().as_reader(),
            success,
            status.as_u16(),
            cancelled,
        ),
        (true, "missing content type") => {
            read_untyped_answer(reply.body_mut().as_reader(), cancelled)
        }
        (false, _) => Err(Error::Message(status_message(status.as_u16()))),
        (true, _) => Err(Error::Message(
            "expected a ChatGPT event stream or completed JSON response",
        )),
    };
    result.map_err(|e| with_response(e, status.as_u16(), format, request_id))
}

fn read_json_answer(
    input: impl Read,
    success: bool,
    status: u16,
    cancelled: &AtomicBool,
) -> Result<Reply> {
    let mut body = Vec::new();
    input
        .take((MAX_BODY + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| Error::Message("could not read ChatGPT JSON response"))?;
    if body.len() > MAX_BODY {
        return Err(Error::Message("oversized ChatGPT JSON response"));
    }
    oauth::check_cancelled(cancelled)?;
    let value: Value = serde_json::from_slice(&body)
        .map_err(|_| Error::Message("invalid ChatGPT JSON response"))?;
    if let Some(message) = service_error(&value["error"]) {
        Err(Error::Message(message))
    } else if success {
        completed_json(&value)
    } else {
        Err(Error::Message(status_message(status)))
    }
}

fn read_untyped_answer(input: impl Read, cancelled: &AtomicBool) -> Result<Reply> {
    let mut input = BufReader::new(input.take((MAX_BODY + 1) as u64));
    // Classify by the first non-whitespace byte, then run the normal parser.
    // Neither path publishes output without a completed Responses result.
    let first = loop {
        oauth::check_cancelled(cancelled)?;
        let bytes = input
            .fill_buf()
            .map_err(|_| Error::Message("could not read ChatGPT response"))?;
        if let Some(index) = bytes.iter().position(|b| !b.is_ascii_whitespace()) {
            let first = bytes[index];
            input.consume(index);
            break first;
        }
        if bytes.is_empty() {
            return Err(Error::Message("ChatGPT returned an empty response"));
        }
        let len = bytes.len();
        input.consume(len);
    };
    match first {
        b'{' => read_json_answer(input, true, 200, cancelled),
        b':' | b'd' | b'e' | b'i' | b'r' => parse_stream(input, cancelled),
        _ => Err(Error::Message("unrecognized ChatGPT response format")),
    }
}

fn with_response(
    error: Error,
    status: u16,
    format: &'static str,
    request_id: Option<String>,
) -> Error {
    match error {
        Error::Message(message) => Error::Response {
            message,
            status,
            format,
            request_id,
        },
        response => response,
    }
}

fn completed_json(value: &Value) -> Result<Reply> {
    if value["object"] != "response" || value["status"] != "completed" || !value["error"].is_null()
    {
        return Err(Error::Message(
            "ChatGPT returned JSON without a completed response",
        ));
    }
    let mut answer = String::new();
    for item in value["output"].as_array().into_iter().flatten() {
        if item["type"] != "message" || item["role"] != "assistant" {
            continue;
        }
        for part in item["content"].as_array().into_iter().flatten() {
            if part["type"] == "output_text" {
                let text = part["text"]
                    .as_str()
                    .ok_or(Error::Message("invalid ChatGPT text output"))?;
                append_text(&mut answer, text)?;
            }
        }
    }
    completed_reply(answer, &value["output"])
}

fn completed_reply(text: String, output: &Value) -> Result<Reply> {
    let items = output.as_array().cloned().unwrap_or_default();
    if text.trim().is_empty() && !items.iter().any(|item| item["type"] == "function_call") {
        return Err(Error::Message("ChatGPT completed without a text answer"));
    }
    Ok(Reply { text, items })
}

fn append_text(answer: &mut String, text: &str) -> Result<()> {
    if answer.len() + text.len() > MAX_ANSWER {
        return Err(Error::Message("ChatGPT answer exceeded 64 KiB"));
    }
    answer.push_str(text);
    Ok(())
}

fn service_error(error: &Value) -> Option<&'static str> {
    match error["code"].as_str()? {
        "subscription_sharing_user_not_eligible" => {
            Some("this ChatGPT account or workspace is not eligible for plan usage")
        }
        "subscription_sharing_usage_limit_exceeded" => Some("ChatGPT plan usage limit reached"),
        "subscription_sharing_usage_unavailable" => {
            Some("ChatGPT plan usage is temporarily unavailable")
        }
        "subscription_sharing_unsupported_capability" => {
            Some("ChatGPT plan usage does not support this request or model")
        }
        _ => None,
    }
}

fn status_message(status: u16) -> &'static str {
    match status {
        401 => "ChatGPT session expired or was rejected; restart zledsh --chatgpt",
        403 => "ChatGPT denied access for this account or model",
        429 => "ChatGPT usage or rate limit reached",
        503 => "ChatGPT service is temporarily unavailable",
        _ => "ChatGPT request failed",
    }
}

pub(super) fn request_error(error: ureq::Error) -> Error {
    // Never display response bodies, URLs with OAuth values, or request headers.
    Error::Message(match error {
        ureq::Error::StatusCode(status) => status_message(status),
        _ => "ChatGPT request failed",
    })
}

pub(super) fn read_json(mut reply: ureq::http::Response<ureq::Body>) -> Result<Value> {
    if !reply.status().is_success() {
        return Err(Error::Message("unexpected OpenAI response status"));
    }
    reply
        .body_mut()
        .with_config()
        .limit(MAX_BODY as u64)
        .read_json()
        .map_err(|_| Error::Message("invalid or oversized OpenAI response"))
}

pub(super) fn parse_stream(input: impl Read, cancelled: &AtomicBool) -> Result<Reply> {
    let mut input = BufReader::new(input.take(MAX_BODY as u64));
    let mut answer = String::new();
    let mut data = String::new();
    let mut line = String::new();
    loop {
        oauth::check_cancelled(cancelled)?;
        line.clear();
        if input
            .read_line(&mut line)
            .map_err(|_| Error::Message("could not read ChatGPT response"))?
            == 0
        {
            return Err(Error::Message("ChatGPT response ended before completion"));
        }
        let field = line.trim_end_matches(['\r', '\n']);
        if let Some(value) = field.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
            continue;
        }
        if !field.is_empty() || data.is_empty() {
            continue;
        }
        let event: Value = serde_json::from_str(&data)
            .map_err(|_| Error::Message("invalid ChatGPT stream event"))?;
        data.clear();
        match event["type"].as_str() {
            Some("response.output_text.delta") => {
                let text = event["delta"]
                    .as_str()
                    .ok_or(Error::Message("invalid ChatGPT text event"))?;
                append_text(&mut answer, text)?;
            }
            Some("response.completed") => {
                if event["response"]["output"].is_array() {
                    return completed_json(&event["response"]);
                }
                return completed_reply(answer, &Value::Null);
            }
            Some("response.failed" | "response.incomplete" | "error") => {
                let message = service_error(&event["response"]["error"])
                    .or_else(|| service_error(&event))
                    .unwrap_or("ChatGPT did not complete the request");
                return Err(Error::Message(message));
            }
            _ => {}
        }
    }
}
