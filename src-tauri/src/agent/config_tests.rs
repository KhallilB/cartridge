use std::collections::BTreeMap;
use std::sync::{Arc, Barrier, Mutex};

use serde_json::{json, Value};

use crate::agent::cli::{CliKind, Effort};
use crate::agent::config::{
    redact_secrets, AgentConfig, AgentConfigStore, AgentConfigureInput, AgentError, ProviderKind,
    SavedAgent, SecretStore,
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
    assert!(matches!(cfg, SavedAgent::Api(cfg) if cfg.provider == ProviderKind::Anthropic));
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
fn todays_settings_file_still_loads() {
    let dir = tempfile::tempdir().expect("folder");
    let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    let file = r#"{
  "provider": "open_ai_compatible",
  "model": "made-up-model",
  "base_url": "http://127.0.0.1:11434/v1"
}"#;
    std::fs::write(store.config_path(), file).expect("write");

    let saved = store.saved().expect("load").expect("a saved choice");

    let expected = AgentConfig {
        provider: ProviderKind::OpenAiCompatible,
        model: "made-up-model".into(),
        base_url: Some("http://127.0.0.1:11434/v1".into()),
    };
    assert_eq!(saved, SavedAgent::Api(expected));
    // An older Cartridge must be able to read what this one writes.
    store.save(&saved).expect("save");
    let written = std::fs::read_to_string(store.config_path()).expect("read");
    assert_eq!(written, file);
}

#[test]
fn a_cli_choice_survives_a_restart_and_holds_no_secret() {
    let dir = tempfile::tempdir().expect("folder");
    let secrets = Arc::new(MemorySecretStore::new());
    let store = AgentConfigStore::new(&dir, secrets.clone());
    store
        .configure(AgentConfigureInput {
            provider: ProviderKind::Anthropic,
            model: "made-up-model".into(),
            base_url: None,
            api_key: Some("made-up-key".into()),
        })
        .expect("configure");
    for (model, effort, file) in [
        (
            Some("opus"),
            Some(Effort::Off),
            json!({ "cli": "claude_code", "model": "opus", "effort": "none" }),
        ),
        // Files from before efforts look like these two.
        (
            Some("opus"),
            None,
            json!({ "cli": "claude_code", "model": "opus" }),
        ),
        (None, None, json!({ "cli": "claude_code" })),
    ] {
        let choice = SavedAgent::Cli {
            cli: CliKind::ClaudeCode,
            model: model.map(str::to_owned),
            effort,
        };
        store.save(&choice).expect("save");

        let restarted = AgentConfigStore::new(&dir, secrets.clone());
        // No key goes along, so nothing can pass one on to the program.
        assert_eq!(restarted.load_active(), Ok((choice, None)));
        let status = restarted.status().expect("status");
        assert!(status.configured && !status.has_key);
        assert_eq!(status.cli, Some(CliKind::ClaudeCode));
        assert_eq!((status.model.as_deref(), status.effort), (model, effort));
        // The key stays, for switching back.
        let account = ProviderKind::Anthropic.keychain_account(None);
        let key = secrets.get_secret(&account).expect("keychain");
        assert_eq!(key.as_deref(), Some("made-up-key"));
        let written = std::fs::read(store.config_path()).expect("read");
        let written: Value = serde_json::from_slice(&written).expect("JSON");
        assert_eq!(written, file);
    }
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

#[test]
fn a_damaged_settings_file_is_named_in_plain_words() {
    let dir = tempfile::tempdir().expect("folder");
    let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    std::fs::write(store.config_path(), r#"{ "cli": "#).expect("write");

    let error = store.status().expect_err("damaged");

    assert_eq!(
        error.to_string(),
        "Cartridge can't read its saved agent settings. Set up your agent again."
    );
}

#[test]
fn a_damaged_list_of_programs_is_set_aside_by_the_next_pick() {
    let dir = tempfile::tempdir().expect("folder");
    let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    let file = dir.path().join("agent-programs.json");
    let aside = dir.path().join("agent-programs.damaged.json");

    for damaged in ["{ ", "[ "] {
        std::fs::write(&file, damaged).expect("write");
        assert_eq!(store.program(CliKind::Codex), None);
        assert_eq!(std::fs::read_to_string(&file).expect("untouched"), damaged);

        store
            .save_program(CliKind::Codex, dir.path())
            .expect("saved");
        assert_eq!(store.program(CliKind::Codex).as_deref(), Some(dir.path()));
        // The newer damaged list replaces the older one.
        assert_eq!(std::fs::read_to_string(&aside).expect("kept"), damaged);
    }
}

#[test]
fn two_programs_picked_at_the_same_moment_are_both_kept() {
    for _ in 0..20 {
        let dir = tempfile::tempdir().expect("folder");
        let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
        let together = Barrier::new(2);

        std::thread::scope(|scope| {
            for cli in [CliKind::ClaudeCode, CliKind::Codex] {
                let (store, together, path) = (store.clone(), &together, dir.path());
                scope.spawn(move || {
                    together.wait();
                    store.save_program(cli, path).expect("saved");
                });
            }
        });

        for cli in [CliKind::ClaudeCode, CliKind::Codex] {
            assert_eq!(store.program(cli).as_deref(), Some(dir.path()), "{cli:?}");
        }
    }
}

#[test]
fn a_damaged_list_that_cant_be_set_aside_is_left_alone() {
    let dir = tempfile::tempdir().expect("folder");
    let store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    let file = dir.path().join("agent-programs.json");
    std::fs::write(&file, "{ ").expect("write");
    // A file can't be renamed onto a folder.
    std::fs::create_dir_all(dir.path().join("agent-programs.damaged.json/in-the-way"))
        .expect("folder");

    let error = store.save_program(CliKind::Codex, dir.path());

    assert_eq!(
        error.expect_err("not saved").to_string(),
        "Cartridge can't read its list of agent programs (agent-programs.json)."
    );
    assert_eq!(std::fs::read_to_string(&file).expect("kept"), "{ ");
}
