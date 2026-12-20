use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::agent::config::{
    redact_secrets, AgentConfigStore, AgentConfigureInput, AgentError, ProviderKind, SecretStore,
};
use crate::runtime::events::StudioEventKind;

#[derive(Default)]
pub(crate) struct MemorySecretStore(Mutex<BTreeMap<String, String>>);

impl MemorySecretStore {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn get_secret(&self, account: &str) -> Result<Option<String>, AgentError> {
        Ok(self.0.lock().expect("lock").get(account).cloned())
    }
    fn set_secret(&self, account: &str, secret: &str) -> Result<(), AgentError> {
        self.0
            .lock()
            .expect("lock")
            .insert(account.into(), secret.into());
        Ok(())
    }
    fn delete_secret(&self, account: &str) -> Result<(), AgentError> {
        self.0.lock().expect("lock").remove(account);
        Ok(())
    }
}

#[test]
fn studio_event_kind_round_trips_agent_variants() {
    for (wire, expected) in [
        ("agent.prompt", StudioEventKind::AgentPrompt),
        ("agent.message", StudioEventKind::AgentMessage),
        ("agent.tool_call", StudioEventKind::AgentToolCall),
        ("agent.error", StudioEventKind::AgentError),
        ("agent.chat_cleared", StudioEventKind::AgentChatCleared),
    ] {
        let encoded = serde_json::to_string(&expected).expect("serialize");
        assert_eq!(encoded, format!("\"{wire}\""));
        let decoded: StudioEventKind = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, expected);
    }
}

#[test]
fn configure_persists_secret_only_in_keychain_and_never_in_disk_status_or_debug() {
    let dir = std::env::temp_dir().join(format!("cartridge-agent-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");

    let secrets = Arc::new(MemorySecretStore::new());
    let store = AgentConfigStore::new(&dir, secrets);
    let initial = store.status().expect("unconfigured status");
    assert!(!initial.configured);
    assert!(!initial.has_key);

    let secret = "sk-ant-super-secret-value-999";
    let input = AgentConfigureInput {
        provider: ProviderKind::Anthropic,
        model: "claude-sonnet-4-5".into(),
        base_url: None,
        api_key: Some(secret.into()),
    };
    assert!(!format!("{input:?}").contains(secret));

    let status = store.configure(input).expect("configure anthropic");
    assert!(status.configured);
    assert_eq!(status.provider, Some(ProviderKind::Anthropic));
    assert_eq!(status.model.as_deref(), Some("claude-sonnet-4-5"));
    assert!(status.has_key);

    let status_json = serde_json::to_string(&status).expect("serialize status");
    assert!(!status_json.contains(secret));

    let on_disk = std::fs::read_to_string(store.config_path()).expect("read config file");
    assert!(!on_disk.contains(secret));

    let (cfg, loaded_secret) = store.load_active().expect("load active");
    assert_eq!(cfg.provider, ProviderKind::Anthropic);
    let loaded_secret = loaded_secret.expect("secret present");
    assert_eq!(loaded_secret.expose(), secret);
    assert!(!format!("{loaded_secret:?}").contains(secret));

    // Updating model without resending api_key preserves stored cloud key.
    let updated = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::Anthropic,
            model: "claude-opus-4-5".into(),
            base_url: None,
            api_key: None,
        })
        .expect("update model keeping key");
    assert_eq!(updated.model.as_deref(), Some("claude-opus-4-5"));
    assert!(updated.has_key);

    assert_eq!(
        redact_secrets(&format!("Bearer {secret} failed"), Some(secret)),
        "Bearer [REDACTED] failed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn switching_base_url_does_not_reuse_previous_endpoint_secret() {
    let dir = std::env::temp_dir().join(format!("cartridge-agent-endpoint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));

    // Cloud provider: switching base_url with api_key: None must fail closed instead of leaking key.
    store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAi,
            model: "gpt-4.1".into(),
            base_url: None,
            api_key: Some("sk-official-openai-key".into()),
        })
        .expect("configure official openai");
    let switched_cloud = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAi,
            model: "gpt-4.1".into(),
            base_url: Some("https://proxy.example.com/v1".into()),
            api_key: None,
        })
        .expect_err("switching cloud base_url without api_key must not reuse old endpoint secret");
    assert_eq!(switched_cloud.code(), "INVALID_PARAMS");

    // OpenAiCompatible: switching base_url with api_key: None must not leak the previous host's key.
    store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5".into(),
            base_url: Some("http://127.0.0.1:11434/v1".into()),
            api_key: Some("local-key-a".into()),
        })
        .expect("configure host a");
    let switched_local = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5".into(),
            base_url: Some("http://127.0.0.1:8080/v1".into()),
            api_key: None,
        })
        .expect("configure host b without key");
    assert!(!switched_local.has_key);
    let (_, loaded) = store.load_active().expect("load host b");
    assert!(loaded.is_none(), "host b must not inherit host a secret");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn configure_rejects_invalid_urls_empty_models_and_missing_cloud_keys() {
    let dir = std::env::temp_dir().join(format!("cartridge-agent-invalid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));

    let empty_model = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAi,
            model: "   ".into(),
            base_url: None,
            api_key: Some("sk-test".into()),
        })
        .expect_err("empty model must fail");
    assert_eq!(empty_model.code(), "INVALID_PARAMS");

    let missing_key = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::Gemini,
            model: "gemini-2.5-pro".into(),
            base_url: None,
            api_key: None,
        })
        .expect_err("missing cloud key must fail");
    assert_eq!(missing_key.code(), "INVALID_PARAMS");

    let empty_key = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAi,
            model: "gpt-4.1".into(),
            base_url: None,
            api_key: Some("   ".into()),
        })
        .expect_err("empty cloud key must fail");
    assert_eq!(empty_key.code(), "INVALID_PARAMS");

    let remote_http = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5".into(),
            base_url: Some("http://example.com/v1".into()),
            api_key: None,
        })
        .expect_err("non-loopback http must fail");
    assert_eq!(remote_http.code(), "INVALID_PARAMS");

    let missing_url = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5".into(),
            base_url: None,
            api_key: None,
        })
        .expect_err("openai_compatible requires base_url");
    assert_eq!(missing_url.code(), "INVALID_PARAMS");

    let creds_url = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5".into(),
            base_url: Some("https://user:pass@api.example.com/v1".into()),
            api_key: None,
        })
        .expect_err("embedded credentials must fail");
    assert_eq!(creds_url.code(), "INVALID_PARAMS");

    // Loopback HTTP without API key is allowed for OpenAiCompatible.
    let local_ok = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5-coder".into(),
            base_url: Some("http://127.0.0.1:11434/v1".into()),
            api_key: None,
        })
        .expect("loopback http allowed");
    assert!(local_ok.configured);
    assert!(!local_ok.has_key);

    let localhost_ok = store
        .configure(AgentConfigureInput {
            provider: ProviderKind::OpenAiCompatible,
            model: "qwen2.5-coder".into(),
            base_url: Some("http://localhost:8080/v1".into()),
            api_key: None,
        })
        .expect("localhost http allowed");
    assert_eq!(
        localhost_ok.base_url.as_deref(),
        Some("http://localhost:8080/v1")
    );

    let _ = std::fs::remove_dir_all(&dir);
}
