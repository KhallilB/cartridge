use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tokio::process::Command;

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutsideKind {
    ClaudeCode,
    Codex,
}

impl OutsideKind {
    pub fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
    }
}

/// An agent program that reaches Cartridge the way a user's own copy does.
#[derive(Clone)]
pub struct Outside {
    pub kind: OutsideKind,
    pub program: PathBuf,
    /// The `mcp-stdio-shim` program that ships beside the app.
    pub connector: PathBuf,
    pub model: String,
    pub time_limit: Duration,
}

impl Outside {
    /// Runs the program once in an empty folder under `dir` and returns its last message.
    pub async fn ask(&self, dir: &Path, manifest: &Path, prompt: &str) -> Result<String> {
        let folder = dir.join("agent");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let request = dir.join("request.txt");
        std::fs::write(&request, prompt).map_err(|e| e.to_string())?;

        let mut command = Command::new(&self.program);
        command
            .args(self.options(manifest))
            .current_dir(&folder)
            .stdin(File::open(&request).map_err(|e| e.to_string())?)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (name, _) in std::env::vars_os() {
            let private = name.to_string_lossy().starts_with("CARTRIDGE_EVAL_");
            // Claude Code will not start inside another Claude Code session.
            if private || name == "CLAUDECODE" {
                command.env_remove(name);
            }
        }
        let out = command
            .output()
            .await
            .map_err(|e| format!("{}: {e}", self.program.display()))?;
        let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
        if !out.status.success() {
            let log = said(&out.stderr);
            let end = log.char_indices().rev().nth(999).map_or(0, |(at, _)| at);
            let reply = said(&out.stdout);
            return Err(format!("{}: {reply} {}", out.status, &log[end..]));
        }
        Ok(said(&out.stdout))
    }

    /// Turns off tools that reach beyond Cartridge, and never changes the user's own settings.
    /// Codex still reads the user's global AGENTS.md; it has no option to skip that file.
    fn options(&self, manifest: &Path) -> Vec<String> {
        let connector = json!(self.connector.to_string_lossy());
        let args = json!(["--manifest", manifest.to_string_lossy()]);
        let options = match self.kind {
            OutsideKind::ClaudeCode => {
                let server = json!({ "type": "stdio", "command": connector, "args": args });
                let servers = json!({ "mcpServers": { "cartridge": server } });
                vec![
                    "--print".to_owned(),
                    "--no-session-persistence".into(),
                    "--disable-slash-commands".into(),
                    "--strict-mcp-config".into(),
                    format!("--mcp-config={servers}"),
                    "--allowedTools=mcp__cartridge".into(),
                    "--tools=".into(),
                    "--setting-sources=".into(),
                ]
            }
            OutsideKind::Codex => {
                let mut options = vec![
                    "exec".to_owned(),
                    "--ephemeral".into(),
                    "--ignore-user-config".into(),
                    "--ignore-rules".into(),
                    "--no-subagents".into(),
                    "--skip-git-repo-check".into(),
                    "--sandbox=read-only".into(),
                    format!("--config=mcp_servers.cartridge.command={connector}"),
                    format!("--config=mcp_servers.cartridge.args={args}"),
                    "--config=mcp_servers.cartridge.default_tools_approval_mode=\"approve\"".into(),
                    "--config=web_search=\"disabled\"".into(),
                ];
                options.extend(CODEX_EXTRAS.map(|feature| format!("--disable={feature}")));
                options
            }
        };
        let model = format!("--model={}", self.model);
        options.into_iter().chain([model]).collect()
    }
}

/// Codex tools that could reach the user's files, screen, browser or accounts.
const CODEX_EXTRAS: [&str; 13] = [
    "shell_tool",
    "unified_exec",
    "apps",
    "plugins",
    "hooks",
    "browser_use",
    "in_app_browser",
    "computer_use",
    "multi_agent",
    "multi_agent_v2",
    "view_image",
    "image_generation",
    "goals",
];
