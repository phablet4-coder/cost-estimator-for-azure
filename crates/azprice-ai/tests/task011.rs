//! Acceptance tests for task 011. No network.

use azprice_ai::*;
use serde_json::json;

const KEY: &str = "sk-test-0123456789abcdefWXYZ";

fn cfg(provider: Provider, base_url: &str) -> AiConfig {
    AiConfig { provider: provider.id().into(), base_url: base_url.into(), ..Default::default() }
}

#[test]
fn local_urls_are_exactly_localhost_127_0_0_1_and_ipv6_loopback() {
    for u in ["http://localhost:1234/v1", "http://127.0.0.1:1234/v1", "http://[::1]:11434/v1", "https://LOCALHOST/v1", "http://localhost"] {
        assert!(is_local_url(u), "{u} should be local");
    }
    for u in [
        "http://localhost.example.com/v1",
        "http://127.0.0.1.nip.io/v1",
        "http://example.com/localhost",
        "http://user@localhost.evil.com/",
        "http://localhost@evil.com/",
        "http://[::1].evil.com/",
        "http://10.0.0.5:1234/v1",
        "ftp://localhost/",
        "localhost:1234",
        "",
    ] {
        assert!(!is_local_url(u), "{u} must not be local");
    }
}

#[test]
fn consent_rules() {
    let purpose = "This design";
    // 1. A local URL never asks.
    assert_eq!(gate(&cfg(Provider::OpenAiCompatible, "http://127.0.0.1:1234/v1"), false, purpose).unwrap(), Gate::Send);
    // A remote OpenAI-compatible URL is the internet.
    assert!(matches!(gate(&cfg(Provider::OpenAiCompatible, "https://gateway.example.com/v1"), false, purpose).unwrap(), Gate::Ask(_)));

    // 4. No remembered choice: ask, naming the provider and what is sent.
    let mut c = cfg(Provider::Anthropic, "");
    let Gate::Ask(req) = gate(&c, false, purpose).unwrap() else { panic!("should ask") };
    assert_eq!(req.provider, "anthropic");
    assert_eq!(req.purpose, "This design will be sent to Anthropic (Claude) over the public internet.");
    assert!(consent_error(&req).starts_with(CONSENT_NEEDED));

    // Allow this time: one request only, nothing remembered.
    assert!(apply_choice(&mut c, Provider::Anthropic, Choice::Once));
    assert!(c.consent.is_empty());
    assert_eq!(gate(&c, true, purpose).unwrap(), Gate::Send);
    assert!(matches!(gate(&c, false, purpose).unwrap(), Gate::Ask(_)));

    // Not this time: nothing remembered, no grant.
    assert!(!apply_choice(&mut c, Provider::Anthropic, Choice::Cancel));
    assert!(c.consent.is_empty());

    // 3. Always: remembered for that provider only.
    apply_choice(&mut c, Provider::Anthropic, Choice::Always);
    assert_eq!(gate(&c, false, purpose).unwrap(), Gate::Send);
    c.provider = Provider::Gemini.id().into();
    assert!(matches!(gate(&c, false, purpose).unwrap(), Gate::Ask(_)), "a new provider asks again");

    // 2. Never: blocked, even with a one-time grant.
    apply_choice(&mut c, Provider::Gemini, Choice::Never);
    let Gate::Blocked(msg) = gate(&c, true, purpose).unwrap() else { panic!("should block") };
    assert!(msg.contains("Never") && msg.contains("Google (Gemini)"), "{msg}");
}

#[test]
fn settings_never_hold_a_key_and_old_files_still_load() {
    let mut c = cfg(Provider::Anthropic, "");
    c.model = "claude-opus-5-5".into();
    apply_choice(&mut c, Provider::Anthropic, Choice::Always);
    let text = serde_json::to_string_pretty(&c).unwrap();
    assert!(!text.contains(KEY) && !text.to_lowercase().contains("key"), "{text}");
    assert!(text.contains("\"anthropic\": \"always\""), "{text}");

    // An ai.json from before task 011 keeps the local URL setup.
    let old: AiConfig = serde_json::from_str(r#"{"baseUrl":"http://127.0.0.1:1234/v1","model":"qwen2.5-7b"}"#).unwrap();
    assert_eq!(old.provider().unwrap(), Provider::OpenAiCompatible);
    assert_eq!(old.model, "qwen2.5-7b");
}

#[test]
fn key_hint_shows_only_the_last_four() {
    assert_eq!(key_hint(KEY), "WXYZ");
    assert_eq!(key_hint("short"), "");
    assert_eq!(key_hint(""), "");
}

#[test]
fn errors_lose_the_key() {
    let err = format!("HTTP 401 for x-api-key: {KEY}; header Authorization: Bearer {KEY}; other bearer abc.def-123 end");
    let s = scrub(&err, KEY);
    assert!(!s.contains(KEY), "{s}");
    assert!(!s.contains("abc.def-123"), "{s}");
    assert!(s.contains("bearer *** end") || s.contains("Bearer ***"), "{s}");
}

#[test]
fn base_url_validation_requires_https_for_remote_hosts() {
    assert!(validate_base_url("http://127.0.0.1:1234/v1").is_ok());
    assert!(validate_base_url("http://localhost:11434/v1").is_ok());
    assert!(validate_base_url("https://gateway.example.com/v1").is_ok());
    assert!(validate_base_url("http://gateway.example.com/v1").is_err());
    assert!(validate_base_url("https://user:pass@gateway.example.com/v1").is_err());
    assert!(validate_base_url("ftp://127.0.0.1/v1").is_err());
    assert!(validate_base_url("").is_err());
}

#[test]
fn request_shapes() {
    let sys = "system text";
    let user = "user text";

    let r = chat_request(Provider::Anthropic, "", KEY, "claude-opus-5-5", sys, user).unwrap();
    assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
    assert!(r.headers.contains(&("x-api-key".into(), KEY.into())));
    assert!(r.headers.contains(&("anthropic-version".into(), ANTHROPIC_VERSION.into())));
    let b = r.body.unwrap();
    assert_eq!(b["system"], sys);
    assert_eq!(b["messages"], json!([{"role": "user", "content": user}]));
    assert_eq!(b["fallbacks"], "default");
    assert!(b.get("temperature").is_none() && b.get("thinking").is_none());

    let r = chat_request(Provider::OpenAi, "", KEY, "gpt-x", sys, user).unwrap();
    assert_eq!(r.url, "https://api.openai.com/v1/chat/completions");
    assert_eq!(r.headers, vec![("Authorization".to_string(), format!("Bearer {KEY}"))]);
    assert_eq!(r.body.unwrap()["messages"][0], json!({"role": "system", "content": sys}));

    let r = chat_request(Provider::Gemini, "", KEY, "gemini-x", sys, user).unwrap();
    assert_eq!(r.url, "https://generativelanguage.googleapis.com/v1beta/models/gemini-x:generateContent");
    assert_eq!(r.headers, vec![("x-goog-api-key".to_string(), KEY.to_string())]);
    let b = r.body.unwrap();
    assert_eq!(b["systemInstruction"]["parts"][0]["text"], sys);
    assert_eq!(b["contents"][0], json!({"role": "user", "parts": [{"text": user}]}));
    assert!(!r.url.contains(KEY), "the key never goes in a URL");

    let r = chat_request(Provider::OllamaCloud, "", KEY, "gpt-oss:120b", sys, user).unwrap();
    assert_eq!(r.url, "https://ollama.com/api/chat");
    assert_eq!(r.body.unwrap()["stream"], false);

    // Local server: no key needed, URL from settings.
    let r = chat_request(Provider::OpenAiCompatible, "http://127.0.0.1:1234/v1/", "", "qwen", sys, user).unwrap();
    assert_eq!(r.url, "http://127.0.0.1:1234/v1/chat/completions");
    assert!(r.headers.is_empty());
    let mut r = r;
    assert!(r.body.as_ref().unwrap().get("max_tokens").is_none(), "no cap unless asked (import keeps working on small servers)");
    cap_output(&mut r, Provider::OpenAiCompatible, 4096);
    assert_eq!(r.body.unwrap()["max_tokens"], 4096);
    let mut o = chat_request(Provider::OpenAi, "", KEY, "gpt-x", sys, user).unwrap();
    cap_output(&mut o, Provider::OpenAi, 4096);
    assert!(o.body.unwrap().get("max_tokens").is_none(), "cloud providers keep their own limits");

    // Missing key or a bad model name fails before anything is sent.
    assert!(chat_request(Provider::Anthropic, "", "", "claude-opus-5-5", sys, user).unwrap_err().contains("No API key"));
    assert!(chat_request(Provider::Gemini, "", KEY, "x/../../evil?y", sys, user).is_err());
    assert!(chat_request(Provider::Gemini, "", KEY, "", sys, user).is_err());
}

#[test]
fn reply_shapes() {
    let claude = json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{\"a\":1}"}]});
    assert_eq!(parse_chat(Provider::Anthropic, &claude).unwrap(), "{\"a\":1}");
    assert!(parse_chat(Provider::Anthropic, &json!({"stop_reason": "refusal", "content": []})).unwrap_err().contains("declined"));
    assert!(parse_chat(Provider::Anthropic, &json!({"stop_reason": "max_tokens", "content": [{"type": "text", "text": "{"}]})).is_err());
    assert_eq!(parse_chat(Provider::OpenAi, &json!({"choices": [{"message": {"content": "hi"}, "finish_reason": "stop"}]})).unwrap(), "hi");
    assert_eq!(parse_chat(Provider::Gemini, &json!({"candidates": [{"content": {"parts": [{"text": "a"}, {"text": "b"}]}}]})).unwrap(), "ab");
    assert_eq!(parse_chat(Provider::OllamaCloud, &json!({"message": {"role": "assistant", "content": "ok"}})).unwrap(), "ok");
    assert!(parse_chat(Provider::OllamaCloud, &json!({})).is_err());

    let gem = json!({"models": [
        {"name": "models/gemini-b", "supportedGenerationMethods": ["generateContent"]},
        {"name": "models/text-embedding-x", "supportedGenerationMethods": ["embedContent"]}
    ]});
    assert_eq!(parse_models(Provider::Gemini, &gem), vec!["gemini-b"]);
    let oai = json!({"data": [{"id": "z-chat"}, {"id": "text-embedding-3"}, {"id": "a-chat"}]});
    assert_eq!(parse_models(Provider::OpenAi, &oai), vec!["a-chat", "z-chat"]);
}
