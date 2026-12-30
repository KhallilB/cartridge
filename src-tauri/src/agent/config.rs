use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::agent::cli::{CliKind, Effort};
use crate::runtime::registry::ErrorPayload;

pub const AGENT_CONFIG_FILENAME: &str = "agent-config.json";
const AGENT_PROGRAMS_FILENAME: &str = "agent-programs.json";
const DAMAGED_PROGRAMS_FILENAME: &str = "agent-programs.damaged.json";
const KEYCHAIN_SERVICE: &str = "dev.cartridge.workbench.agent";
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
/// Held from reading the list of programs to writing it, or two picks at once lose one.
static SAVING_PROGRAMS: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    OpenAi,
    Gemini,
    OpenAiCompatible,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "open_ai",
            Self::Gemini => "gemini",
            Self::OpenAiCompatible => "open_ai_compatible",
        }
    }
    pub fn requires_api_key(self) -> bool {
        !matches!(self, Self::OpenAiCompatible)
    }
    pub fn default_base_url(self) -> Option<&'static str> {
        match self {
            Self::Anthropic => Some("https://api.anthropic.com"),
            Self::OpenAi => Some("https://api.openai.com/v1"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com"),
            Self::OpenAiCompatible => None,
        }
    }
    pub fn keychain_account(self, base_url: Option<&str>) -> String {
        let endpoint = base_url.or_else(|| self.default_base_url()).unwrap_or("");
        format!("provider:{}:{endpoint}", self.as_str())
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentError {
    InvalidParams(String),
    NotConfigured,
    /// `agent-config.json` is there but can't be understood.
    DamagedSettings,
    /// `agent-programs.json` can't be read, nor moved out of the way.
    DamagedPrograms,
    Cancelled,
    Provider(String),
    /// HTTP 400 or 413: the provider refused this request, often for its size.
    Rejected(String),
    /// Why a provider's models can't be listed, in words to show as they are.
    NoModelList(String),
    /// The agent program ended, or had to be ended. Its chat is over.
    Stopped(String),
    SignedOut,
    /// Cartridge could not confirm that this agent program is kept to Cartridge's tools.
    NotLimited(CliKind),
    Keychain(String),
    Internal(String),
}

impl AgentError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidParams(_) => "INVALID_PARAMS",
            Self::NotConfigured => "AGENT_NOT_CONFIGURED",
            Self::DamagedSettings | Self::DamagedPrograms => "AGENT_SETTINGS_DAMAGED",
            Self::Cancelled => "TURN_CANCELLED",
            Self::Provider(_) | Self::Rejected(_) | Self::NoModelList(_) => "PROVIDER_ERROR",
            Self::Stopped(_) => "AGENT_STOPPED",
            Self::SignedOut => "AGENT_SIGNED_OUT",
            Self::NotLimited(_) => "AGENT_NOT_LIMITED",
            Self::Keychain(_) => "KEYCHAIN_ERROR",
            Self::Internal(_) => "INTERNAL",
        }
    }
    pub fn to_payload(&self) -> ErrorPayload {
        ErrorPayload {
            code: self.code().into(),
            message: self.to_string(),
        }
    }
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParams(m) | Self::NoModelList(m) | Self::Stopped(m) => f.write_str(m),
            Self::NotConfigured => f.write_str("agent provider is not configured"),
            Self::DamagedSettings => f.write_str(
                "Cartridge can't read its saved agent settings. Set up your agent again.",
            ),
            Self::DamagedPrograms => write!(
                f,
                "Cartridge can't read its list of agent programs ({AGENT_PROGRAMS_FILENAME})."
            ),
            Self::Cancelled => f.write_str("agent turn cancelled"),
            Self::SignedOut => f.write_str("Your agent is signed out. Sign in again."),
            Self::NotLimited(cli) => write!(
                f,
                "Cartridge can't limit this version of {} to its own tools.",
                cli.name()
            ),
            Self::Provider(m) | Self::Rejected(m) => write!(f, "provider error: {m}"),
            Self::Keychain(m) => write!(f, "keychain error: {m}"),
            Self::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}

impl std::error::Error for AgentError {}

pub trait SecretStore: Send + Sync {
    fn get_secret(&self, account: &str) -> Result<Option<String>, AgentError>;
    fn set_secret(&self, account: &str, secret: &str) -> Result<(), AgentError>;
    fn delete_secret(&self, account: &str) -> Result<(), AgentError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeychainSecretStore;

impl OsKeychainSecretStore {
    fn entry(account: &str) -> Result<keyring::Entry, AgentError> {
        keyring::Entry::new(KEYCHAIN_SERVICE, account).map_err(kc_err)
    }
}

fn kc_err(e: keyring::Error) -> AgentError {
    AgentError::Keychain(e.to_string())
}

impl SecretStore for OsKeychainSecretStore {
    fn get_secret(&self, account: &str) -> Result<Option<String>, AgentError> {
        match Self::entry(account)?.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(kc_err(e)),
        }
    }
    fn set_secret(&self, account: &str, secret: &str) -> Result<(), AgentError> {
        Self::entry(account)?.set_password(secret).map_err(kc_err)
    }
    fn delete_secret(&self, account: &str) -> Result<(), AgentError> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(kc_err(e)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentConfig {
    pub provider: ProviderKind,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl AgentConfig {
    pub fn effective_base_url(&self) -> Result<&str, AgentError> {
        self.base_url
            .as_deref()
            .or_else(|| self.provider.default_base_url())
            .ok_or_else(|| AgentError::InvalidParams("base_url is required for provider".into()))
    }
}

/// What `agent-config.json` holds. A file from before agent programs is an `Api` choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SavedAgent {
    Cli {
        cli: CliKind,
        /// `None` means the agent's own default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// `None` means the agent's own default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<Effort>,
    },
    Api(AgentConfig),
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfigureInput {
    pub provider: ProviderKind,
    pub model: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

impl fmt::Debug for AgentConfigureInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentConfigureInput")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

/// What it takes to list models. No `Debug`, so the key can't be logged.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelListInput {
    pub provider: ProviderKind,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub configured: bool,
    pub provider: Option<ProviderKind>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub has_key: bool,
    /// The agent program the chat uses, instead of a provider.
    #[serde(default)]
    pub cli: Option<CliKind>,
    #[serde(default)]
    pub effort: Option<Effort>,
}

#[derive(Clone)]
pub struct AgentConfigStore {
    config_path: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl AgentConfigStore {
    pub fn new(data_dir: impl AsRef<Path>, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            config_path: data_dir.as_ref().join(AGENT_CONFIG_FILENAME),
            secrets,
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn configure(&self, input: AgentConfigureInput) -> Result<AgentStatus, AgentError> {
        let cfg = parse_config(&input)?;
        let account = cfg.provider.keychain_account(cfg.base_url.as_deref());
        let needs_key = cfg.provider.requires_api_key();
        let has_key = match input.api_key.as_deref().map(str::trim) {
            Some("") if needs_key => {
                return Err(AgentError::InvalidParams(
                    "api_key must be non-empty".into(),
                ));
            }
            Some("") => {
                self.secrets.delete_secret(&account)?;
                false
            }
            Some(secret) => {
                self.secrets.set_secret(&account, secret)?;
                true
            }
            None => {
                let existing = self.secrets.get_secret(&account)?.is_some();
                if needs_key && !existing {
                    return Err(AgentError::InvalidParams("api_key is required".into()));
                }
                existing
            }
        };
        self.save(&SavedAgent::Api(cfg.clone()))?;
        Ok(status_from(cfg, has_key))
    }

    pub fn save(&self, agent: &SavedAgent) -> Result<(), AgentError> {
        write_json_atomic(&self.config_path, agent)
    }

    /// Where the person said this agent's program is. A list that can't be read says nothing.
    pub fn program(&self, cli: CliKind) -> Option<PathBuf> {
        self.programs().ok()?.remove(&cli)
    }

    /// A list that can't be read is set aside, never erased.
    pub fn save_program(&self, cli: CliKind, path: &Path) -> Result<(), AgentError> {
        let _saving = SAVING_PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
        let file = self.config_path.with_file_name(AGENT_PROGRAMS_FILENAME);
        let mut programs = match self.programs() {
            Ok(programs) => programs,
            Err(damaged) => {
                let aside = file.with_file_name(DAMAGED_PROGRAMS_FILENAME);
                fs::rename(&file, aside).map_err(|_| damaged)?;
                BTreeMap::new()
            }
        };
        programs.insert(cli, path.to_owned());
        write_json_atomic(&file, &programs)
    }

    fn programs(&self) -> Result<BTreeMap<CliKind, PathBuf>, AgentError> {
        let file = self.config_path.with_file_name(AGENT_PROGRAMS_FILENAME);
        match fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| AgentError::DamagedPrograms),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(AgentError::DamagedPrograms),
        }
    }

    /// Reads settings without saving them; a missing key falls back to the endpoint's saved one.
    pub fn load_draft(
        &self,
        input: &AgentConfigureInput,
    ) -> Result<(AgentConfig, Option<SecretString>), AgentError> {
        let cfg = parse_config(input)?;
        let key = self.draft_key(&cfg, input.api_key.as_deref())?;
        Ok((cfg, key))
    }

    /// `load_draft` for before a model is chosen: the config's model is empty.
    pub fn load_endpoint(
        &self,
        input: &ModelListInput,
    ) -> Result<(AgentConfig, Option<SecretString>), AgentError> {
        let cfg = AgentConfig {
            provider: input.provider,
            model: String::new(),
            base_url: validate_base_url(input.provider, input.base_url.as_deref())?,
        };
        let key = self.draft_key(&cfg, input.api_key.as_deref())?;
        Ok((cfg, key))
    }

    fn draft_key(
        &self,
        cfg: &AgentConfig,
        typed: Option<&str>,
    ) -> Result<Option<SecretString>, AgentError> {
        let key = match typed.map(str::trim) {
            Some(key) => Some(key.to_owned()).filter(|k| !k.is_empty()),
            None => self
                .secrets
                .get_secret(&cfg.provider.keychain_account(cfg.base_url.as_deref()))?,
        };
        if cfg.provider.requires_api_key() && key.is_none() {
            return Err(AgentError::InvalidParams("api_key is required".into()));
        }
        Ok(key.map(SecretString::new))
    }

    pub fn status(&self) -> Result<AgentStatus, AgentError> {
        let cfg = match self.saved()? {
            None => return Ok(AgentStatus::default()),
            Some(SavedAgent::Cli { cli, model, effort }) => {
                return Ok(AgentStatus {
                    configured: true,
                    model,
                    cli: Some(cli),
                    effort,
                    ..AgentStatus::default()
                });
            }
            Some(SavedAgent::Api(cfg)) => cfg,
        };
        let has_key = self
            .secrets
            .get_secret(&cfg.provider.keychain_account(cfg.base_url.as_deref()))?
            .is_some();
        Ok(status_from(cfg, has_key))
    }

    /// The saved choice, with its key if it uses one.
    pub fn load_active(&self) -> Result<(SavedAgent, Option<SecretString>), AgentError> {
        let agent = self.saved()?.ok_or(AgentError::NotConfigured)?;
        let SavedAgent::Api(cfg) = &agent else {
            return Ok((agent, None));
        };
        let secret = self
            .secrets
            .get_secret(&cfg.provider.keychain_account(cfg.base_url.as_deref()))?
            .map(SecretString::new);
        if cfg.provider.requires_api_key() && secret.is_none() {
            return Err(AgentError::NotConfigured);
        }
        Ok((agent, secret))
    }

    pub fn saved(&self) -> Result<Option<SavedAgent>, AgentError> {
        match fs::read(&self.config_path) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|_| AgentError::DamagedSettings),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(AgentError::Internal(e.to_string())),
        }
    }
}

fn parse_config(input: &AgentConfigureInput) -> Result<AgentConfig, AgentError> {
    let model = input.model.trim();
    if model.is_empty() {
        return Err(AgentError::InvalidParams("model must be non-empty".into()));
    }
    Ok(AgentConfig {
        provider: input.provider,
        model: model.into(),
        base_url: validate_base_url(input.provider, input.base_url.as_deref())?,
    })
}

fn status_from(cfg: AgentConfig, has_key: bool) -> AgentStatus {
    AgentStatus {
        configured: true,
        provider: Some(cfg.provider),
        model: Some(cfg.model),
        base_url: cfg.base_url,
        has_key,
        cli: None,
        effort: None,
    }
}

pub fn validate_base_url(
    provider: ProviderKind,
    raw: Option<&str>,
) -> Result<Option<String>, AgentError> {
    let invalid = |m: &str| AgentError::InvalidParams(m.into());
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return if matches!(provider, ProviderKind::OpenAiCompatible) {
            Err(invalid("base_url is required for open_ai_compatible"))
        } else {
            Ok(None)
        };
    };
    let parsed = Url::parse(value).map_err(|_| invalid("invalid base_url"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid("base_url must not contain credentials"));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| invalid("base_url must include a host"))?;
    let loopback = matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1");
    if !(parsed.scheme() == "https" || (parsed.scheme() == "http" && loopback)) {
        return Err(invalid(
            "base_url must use https (or http only for localhost/127.0.0.1)",
        ));
    }
    Ok(Some(parsed.as_str().trim_end_matches('/').into()))
}

pub fn redact_secrets(text: &str, secret: Option<&str>) -> String {
    match secret.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => text.replace(s, "[REDACTED]"),
        None => text.to_owned(),
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), AgentError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| AgentError::Internal(e.to_string()))?;
    }
    let bytes =
        serde_json::to_vec_pretty(value).map_err(|e| AgentError::Internal(e.to_string()))?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    res.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        AgentError::Internal(e.to_string())
    })
}
