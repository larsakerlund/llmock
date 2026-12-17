//! In-process wire golden tests.
//!
//! Drive the full router with `tower::oneshot` and assert the **exact bytes**
//! each adapter emits (with volatile ids/timestamps redacted to `<ID>`/`<TS>`).
//! Spec correctness is verified separately by the real-SDK e2e suites; these
//! tests pin the wire format byte-for-byte so a refactor cannot silently change
//! it. Regenerate the expected strings with `cargo test tests::wire::dump --
//! --ignored --nocapture`.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use regex::Regex;
use tower::ServiceExt;

use crate::build_app;
use crate::fixtures::Fixtures;
use crate::state::AppState;

const FIXTURES: &str = r#"
rules:
  - match: { user_contains: "forecast" }
    respond:
      tool_calls:
        - name: get_weather
          arguments: { location: Tokyo, unit: celsius }
  - match: {}
    respond:
      content: "Hello there, friend."
"#;

fn app() -> Router {
    let fixtures = Fixtures::from_yaml(FIXTURES).expect("valid fixtures");
    build_app(AppState::new(
        fixtures,
        crate::core::StreamDefaults::instant(),
    ))
}

/// A test router with a small request-body cap, to exercise the 413 path.
fn app_with_limit(max_body_bytes: usize) -> Router {
    let fixtures = Fixtures::from_yaml(FIXTURES).expect("valid fixtures");
    build_app(
        AppState::new(fixtures, crate::core::StreamDefaults::instant())
            .with_max_body_bytes(max_body_bytes),
    )
}

async fn post_app(app: Router, uri: &str, body: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = std::str::from_utf8(&bytes).unwrap().to_string();
    (status, text)
}

/// Replace random ids and timestamps with stable placeholders.
fn redact(s: &str) -> String {
    static IDS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static TS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let ids = IDS.get_or_init(|| {
        Regex::new(r"(chatcmpl-|fp_|call_|resp_|msg_|fc_|toolu_)[A-Za-z0-9]+").unwrap()
    });
    let s = ids.replace_all(s, "${1}<ID>");
    let ts = TS.get_or_init(|| Regex::new(r#""(created|created_at)":\d+"#).unwrap());
    ts.replace_all(&s, r#""$1":<TS>"#).into_owned()
}

async fn post(uri: &str, body: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = std::str::from_utf8(&bytes).unwrap();
    (status, redact(text))
}

#[tokio::test]
async fn openai_chat_non_stream_text() {
    let (status, out) = post(
        "/openai/v1/chat/completions",
        r#"{"model":"gpt-4o","messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        out,
        r#"{"id":"chatcmpl-<ID>","object":"chat.completion","created":<TS>,"model":"gpt-4o","system_fingerprint":"fp_<ID>","choices":[{"index":0,"message":{"role":"assistant","content":"Hello there, friend.","refusal":null},"logprobs":null,"finish_reason":"stop"}],"usage":{"prompt_tokens":8,"completion_tokens":5,"total_tokens":13}}"#
    );
}

#[tokio::test]
async fn openai_chat_stream_text() {
    let (status, out) = post(
        "/openai/v1/chat/completions",
        r#"{"model":"gpt-4o","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let expected = concat!(
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hello \"},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"there, \"},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"friend.\"},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{},\"logprobs\":null,\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    assert_eq!(out, expected);
}

#[tokio::test]
async fn openai_chat_stream_tool() {
    let (status, out) = post(
        "/openai/v1/chat/completions",
        r#"{"model":"gpt-4o","stream":true,"messages":[{"role":"user","content":"forecast"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let expected = concat!(
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_<ID>\",\"type\":\"function\",\"function\":{\"name\":\"get_weather\",\"arguments\":\"\"}}]},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"location\\\":\\\"Tokyo\\\",\\\"unit\\\":\\\"celsius\\\"}\"}}]},\"logprobs\":null,\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-<ID>\",\"object\":\"chat.completion.chunk\",\"created\":<TS>,\"model\":\"gpt-4o\",\"system_fingerprint\":\"fp_<ID>\",\"choices\":[{\"index\":0,\"delta\":{},\"logprobs\":null,\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    assert_eq!(out, expected);
}

#[tokio::test]
async fn anthropic_non_stream_text() {
    let (status, out) = post(
        "/anthropic/v1/messages",
        r#"{"model":"claude-opus-4-8","max_tokens":16,"messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        out,
        r#"{"model":"claude-opus-4-8","id":"msg_<ID>","type":"message","role":"assistant","content":[{"type":"text","text":"Hello there, friend."}],"stop_reason":"end_turn","stop_sequence":null,"stop_details":null,"usage":{"input_tokens":7,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"cache_creation":{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":0},"output_tokens":5,"service_tier":"standard","inference_geo":"not_available"}}"#
    );
}

#[tokio::test]
async fn anthropic_stream_text() {
    let (status, out) = post(
        "/anthropic/v1/messages",
        r#"{"model":"claude-opus-4-8","max_tokens":16,"stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let expected = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-opus-4-8\",\"id\":\"msg_<ID>\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"stop_reason\":null,\"stop_sequence\":null,\"stop_details\":null,\"usage\":{\"input_tokens\":7,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0,\"cache_creation\":{\"ephemeral_5m_input_tokens\":0,\"ephemeral_1h_input_tokens\":0},\"output_tokens\":1,\"service_tier\":\"standard\",\"inference_geo\":\"not_available\"}}}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: ping\ndata: {\"type\":\"ping\"}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello \"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"there, \"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"friend.\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_sequence\":null,\"stop_details\":null},\"usage\":{\"input_tokens\":7,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0,\"output_tokens\":5}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    );
    assert_eq!(out, expected);
}

#[tokio::test]
async fn gemini_non_stream_text() {
    let (status, out) = post(
        "/gemini/v1beta/models/gemini-2.0-flash:generateContent",
        r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        out,
        r#"{"candidates":[{"content":{"parts":[{"text":"Hello there, friend."}],"role":"model"},"finishReason":"STOP","index":0}],"usageMetadata":{"promptTokenCount":7,"candidatesTokenCount":5,"totalTokenCount":12},"modelVersion":"gemini-2.0-flash"}"#
    );
}

#[tokio::test]
async fn gemini_stream_text() {
    let (status, out) = post(
        "/gemini/v1beta/models/gemini-2.0-flash:streamGenerateContent?alt=sse",
        r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let expected = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello \"}],\"role\":\"model\"},\"index\":0}],\"modelVersion\":\"gemini-2.0-flash\"}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"there, \"}],\"role\":\"model\"},\"index\":0}],\"modelVersion\":\"gemini-2.0-flash\"}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"friend.\"}],\"role\":\"model\"},\"index\":0}],\"modelVersion\":\"gemini-2.0-flash\"}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[],\"role\":\"model\"},\"finishReason\":\"STOP\",\"index\":0}],\"usageMetadata\":{\"promptTokenCount\":7,\"candidatesTokenCount\":5,\"totalTokenCount\":12},\"modelVersion\":\"gemini-2.0-flash\"}\n\n",
    );
    assert_eq!(out, expected);
}

/// google-genai 3 calls the stable `/v1` API version and earlier releases
/// call `/v1beta`; both must produce the same bytes.
#[tokio::test]
async fn gemini_v1_matches_v1beta() {
    let body = r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}]}"#;
    for action in ["generateContent", "streamGenerateContent?alt=sse"] {
        let beta = post(
            &format!("/gemini/v1beta/models/gemini-2.0-flash:{action}"),
            body,
        )
        .await;
        let stable = post(
            &format!("/gemini/v1/models/gemini-2.0-flash:{action}"),
            body,
        )
        .await;
        assert_eq!(beta.0, StatusCode::OK, "{action}");
        assert_eq!(stable, beta, "{action}");
    }
}

#[tokio::test]
async fn responses_non_stream_text() {
    let (status, out) = post("/openai/v1/responses", r#"{"model":"gpt-4o","input":"hi"}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        out,
        r#"{"id":"resp_<ID>","object":"response","created_at":<TS>,"model":"gpt-4o","status":"completed","error":null,"incomplete_details":null,"instructions":null,"metadata":{},"output":[{"id":"msg_<ID>","type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":"Hello there, friend.","annotations":[]}]}],"parallel_tool_calls":true,"tool_choice":"auto","tools":[],"temperature":null,"top_p":null,"usage":{"input_tokens":8,"input_tokens_details":{"cached_tokens":0},"output_tokens":5,"output_tokens_details":{"reasoning_tokens":0},"total_tokens":13}}"#
    );
}

#[tokio::test]
async fn responses_stream_text() {
    let (status, out) = post(
        "/openai/v1/responses",
        r#"{"model":"gpt-4o","stream":true,"input":"hi"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let expected = concat!(
        "event: response.created\ndata: {\"type\":\"response.created\",\"sequence_number\":0,\"response\":{\"id\":\"resp_<ID>\",\"object\":\"response\",\"created_at\":<TS>,\"model\":\"gpt-4o\",\"status\":\"in_progress\",\"error\":null,\"incomplete_details\":null,\"instructions\":null,\"metadata\":{},\"output\":[],\"parallel_tool_calls\":true,\"tool_choice\":\"auto\",\"tools\":[],\"temperature\":null,\"top_p\":null}}\n\n",
        "event: response.in_progress\ndata: {\"type\":\"response.in_progress\",\"sequence_number\":1,\"response\":{\"id\":\"resp_<ID>\",\"object\":\"response\",\"created_at\":<TS>,\"model\":\"gpt-4o\",\"status\":\"in_progress\",\"error\":null,\"incomplete_details\":null,\"instructions\":null,\"metadata\":{},\"output\":[],\"parallel_tool_calls\":true,\"tool_choice\":\"auto\",\"tools\":[],\"temperature\":null,\"top_p\":null}}\n\n",
        "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"sequence_number\":2,\"output_index\":0,\"item\":{\"id\":\"msg_<ID>\",\"type\":\"message\",\"status\":\"in_progress\",\"role\":\"assistant\",\"content\":[]}}\n\n",
        "event: response.content_part.added\ndata: {\"type\":\"response.content_part.added\",\"sequence_number\":3,\"item_id\":\"msg_<ID>\",\"output_index\":0,\"content_index\":0,\"part\":{\"type\":\"output_text\",\"text\":\"\",\"annotations\":[]}}\n\n",
        "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"sequence_number\":4,\"item_id\":\"msg_<ID>\",\"output_index\":0,\"content_index\":0,\"delta\":\"Hello \",\"logprobs\":[]}\n\n",
        "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"sequence_number\":5,\"item_id\":\"msg_<ID>\",\"output_index\":0,\"content_index\":0,\"delta\":\"there, \",\"logprobs\":[]}\n\n",
        "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"sequence_number\":6,\"item_id\":\"msg_<ID>\",\"output_index\":0,\"content_index\":0,\"delta\":\"friend.\",\"logprobs\":[]}\n\n",
        "event: response.output_text.done\ndata: {\"type\":\"response.output_text.done\",\"sequence_number\":7,\"item_id\":\"msg_<ID>\",\"output_index\":0,\"content_index\":0,\"text\":\"Hello there, friend.\",\"logprobs\":[]}\n\n",
        "event: response.content_part.done\ndata: {\"type\":\"response.content_part.done\",\"sequence_number\":8,\"item_id\":\"msg_<ID>\",\"output_index\":0,\"content_index\":0,\"part\":{\"type\":\"output_text\",\"text\":\"Hello there, friend.\",\"annotations\":[]}}\n\n",
        "event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"sequence_number\":9,\"output_index\":0,\"item\":{\"id\":\"msg_<ID>\",\"type\":\"message\",\"status\":\"completed\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hello there, friend.\",\"annotations\":[]}]}}\n\n",
        "event: response.completed\ndata: {\"type\":\"response.completed\",\"sequence_number\":10,\"response\":{\"id\":\"resp_<ID>\",\"object\":\"response\",\"created_at\":<TS>,\"model\":\"gpt-4o\",\"status\":\"completed\",\"error\":null,\"incomplete_details\":null,\"instructions\":null,\"metadata\":{},\"output\":[{\"id\":\"msg_<ID>\",\"type\":\"message\",\"status\":\"completed\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hello there, friend.\",\"annotations\":[]}]}],\"parallel_tool_calls\":true,\"tool_choice\":\"auto\",\"tools\":[],\"temperature\":null,\"top_p\":null,\"usage\":{\"input_tokens\":8,\"input_tokens_details\":{\"cached_tokens\":0},\"output_tokens\":5,\"output_tokens_details\":{\"reasoning_tokens\":0},\"total_tokens\":13}}}\n\n",
    );
    assert_eq!(out, expected);
}

#[tokio::test]
async fn provider_prefixes_route_to_the_right_adapter() {
    // OpenAI under /openai (Chat Completions + Responses).
    let (status, out) = post(
        "/openai/v1/chat/completions",
        r#"{"model":"gpt-4o","messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(out.contains("\"object\":\"chat.completion\""), "{out}");

    let (status, out) = post("/openai/v1/responses", r#"{"model":"gpt-4o","input":"hi"}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert!(out.contains("\"object\":\"response\""), "{out}");

    // Anthropic under /anthropic.
    let (status, out) = post(
        "/anthropic/v1/messages",
        r#"{"model":"claude-opus-4-8","max_tokens":16,"messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(out.contains("\"type\":\"message\""), "{out}");

    // Gemini under /gemini.
    let (status, out) = post(
        "/gemini/v1beta/models/gemini-2.0-flash:generateContent",
        r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        out.contains("\"modelVersion\":\"gemini-2.0-flash\""),
        "{out}"
    );

    // Root no longer carries any provider API: the old unprefixed paths 404.
    let (status, _) = post(
        "/v1/chat/completions",
        r#"{"model":"gpt-4o","messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = post("/v1/responses", r#"{"model":"gpt-4o","input":"hi"}"#).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = post(
        "/v1/messages",
        r#"{"model":"claude-opus-4-8","max_tokens":16,"messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for version in ["v1", "v1beta"] {
        let (status, _) = post(
            &format!("/{version}/models/gemini-2.0-flash:generateContent"),
            r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{version}");
    }
}

/// Regeneration helper: prints redacted output for representative cases.
#[tokio::test]
#[ignore = "prints golden output for manual regeneration"]
async fn dump() {
    let cases: &[(&str, &str)] = &[
        ("/openai/v1/responses", r#"{"model":"gpt-4o","input":"hi"}"#),
        (
            "/openai/v1/responses",
            r#"{"model":"gpt-4o","stream":true,"input":"hi"}"#,
        ),
    ];
    for (uri, body) in cases {
        let (status, out) = post(uri, body).await;
        println!("\n===== {uri} [{status}] =====\n{out}");
    }
}

/// The non-streaming handler waits the model's latency before replying — the
/// other tests use instant timing, so this is the only check that the adapter
/// actually applies the delay (not just that `response_delay` computes it).
#[tokio::test]
async fn non_stream_response_waits_for_the_model_latency() {
    use std::time::{Duration, Instant};
    let fixtures = Fixtures::from_yaml(FIXTURES).expect("valid fixtures");
    let app = build_app(AppState::new(
        fixtures,
        crate::core::StreamDefaults {
            ttft_ms: Some(40),
            inter_token_ms: Some(40),
            jitter_ms: Some(0),
            burstiness: Some(0.0),
            chunk_by: Some(crate::core::ChunkBy::Word),
        },
    ));
    // The fallback fixture replies "Hello there, friend." (3 word pieces):
    // ttft + 2*inter = 120ms.
    let req = Request::builder()
        .method("POST")
        .uri("/openai/v1/chat/completions")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"model":"gpt-4o","messages":[{"role":"user","content":"hi"}]}"#.to_string(),
        ))
        .unwrap();
    let start = Instant::now();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let _ = resp.into_body().collect().await.unwrap();
    // Lower bound only, for robustness; the real total is ~120ms.
    assert!(
        start.elapsed() >= Duration::from_millis(80),
        "non-streaming response should wait ~the model latency"
    );
}

// --- Request body-size limit (413) ---

/// A valid JSON body padded past the configured cap, so `to_bytes` overflows and
/// each adapter must answer with its own 413 envelope.
fn oversized_body(content_len: usize) -> String {
    let filler = "x".repeat(content_len);
    format!(r#"{{"model":"gpt-4o","messages":[{{"role":"user","content":"{filler}"}}]}}"#)
}

#[tokio::test]
async fn openai_chat_body_too_large() {
    let (status, out) = post_app(
        app_with_limit(64),
        "/openai/v1/chat/completions",
        &oversized_body(1024),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let v: serde_json::Value = serde_json::from_str(&out).expect("OpenAI error envelope");
    assert_eq!(v["error"]["type"], "invalid_request_error");
}

#[tokio::test]
async fn openai_responses_body_too_large() {
    let (status, out) = post_app(
        app_with_limit(64),
        "/openai/v1/responses",
        &oversized_body(1024),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let v: serde_json::Value = serde_json::from_str(&out).expect("OpenAI error envelope");
    assert_eq!(v["error"]["type"], "invalid_request_error");
}

#[tokio::test]
async fn anthropic_body_too_large() {
    let (status, out) = post_app(
        app_with_limit(64),
        "/anthropic/v1/messages",
        &oversized_body(1024),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let v: serde_json::Value = serde_json::from_str(&out).expect("Anthropic error envelope");
    assert_eq!(v["type"], "error");
    assert_eq!(v["error"]["type"], "request_too_large");
}

#[tokio::test]
async fn gemini_body_too_large() {
    let (status, out) = post_app(
        app_with_limit(64),
        "/gemini/v1beta/models/gemini-2.0-flash:generateContent",
        &oversized_body(1024),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let v: serde_json::Value = serde_json::from_str(&out).expect("Gemini error envelope");
    assert_eq!(v["error"]["code"], 413);
    assert_eq!(v["error"]["status"], "FAILED_PRECONDITION");
}

#[tokio::test]
async fn body_just_under_limit_succeeds() {
    // A small but legitimate body well under a generous cap is not clipped.
    let body = r#"{"model":"gpt-4o","messages":[{"role":"user","content":"hi"}]}"#;
    let cap = body.len() + 16;
    let (status, out) = post_app(app_with_limit(cap), "/openai/v1/chat/completions", body).await;
    assert_eq!(status, StatusCode::OK);
    assert!(out.contains("chat.completion"));
}
