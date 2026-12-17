#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::process::ExitCode;

use mcp_stdio_shim::manifest::{resolve_manifest_path, FsManifestLoader};
use mcp_stdio_shim::proxy::Proxy;
use mcp_stdio_shim::shim_version;
use mcp_stdio_shim::transport::LoopbackHttpTransport;

enum CliAction {
    Run { manifest: Option<PathBuf> },
    Version,
    Help,
}

fn parse_args<I>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut iter = args.into_iter().skip(1);
    let mut manifest: Option<PathBuf> = None;
    while let Some(arg) = iter.next() {
        let Some(flag) = arg.to_str() else {
            return Err("invalid non-UTF-8 CLI flag".into());
        };
        match flag {
            "--version" | "-V" => return Ok(CliAction::Version),
            "--help" | "-h" => return Ok(CliAction::Help),
            "--manifest" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--manifest requires a file path".to_string())?;
                if val.is_empty() {
                    return Err("--manifest path must not be empty".into());
                }
                manifest = Some(PathBuf::from(val));
            }
            other => {
                if let Some(val) = other.strip_prefix("--manifest=") {
                    if val.is_empty() {
                        return Err("--manifest path must not be empty".into());
                    }
                    manifest = Some(PathBuf::from(val));
                } else {
                    return Err(format!("unknown argument: {other}"));
                }
            }
        }
    }
    Ok(CliAction::Run { manifest })
}

fn main() -> ExitCode {
    let action = match parse_args(std::env::args_os()) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("mcp-stdio-shim: {msg}");
            return ExitCode::from(2);
        }
    };

    match action {
        CliAction::Version => {
            println!("mcp-stdio-shim {}", shim_version());
            ExitCode::SUCCESS
        }
        CliAction::Help => {
            eprintln!(
                "Usage: mcp-stdio-shim [--manifest <path>] [--version]\n\
                 Proxies stdio JSON-RPC to Cartridge's local authenticated /mcp server."
            );
            ExitCode::SUCCESS
        }
        CliAction::Run { manifest } => {
            let manifest_path = match resolve_manifest_path(manifest.as_deref()) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("mcp-stdio-shim: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let loader = FsManifestLoader::new(manifest_path);
            let transport = LoopbackHttpTransport::default();
            let mut proxy = Proxy::new(loader, transport);
            let stdin = io::stdin();
            let stdout = io::stdout();
            let mut reader = stdin.lock();
            let mut writer = stdout.lock();
            match proxy.run(&mut reader, &mut writer) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) if err.kind() == ErrorKind::BrokenPipe => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("mcp-stdio-shim: stdio I/O error: {}", err.kind());
                    ExitCode::FAILURE
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_manifest_version_and_rejects_unknown_flags() {
        assert!(matches!(
            parse_args(os(&["mcp-stdio-shim", "--version"])),
            Ok(CliAction::Version)
        ));
        match parse_args(os(&["mcp-stdio-shim", "--manifest", "/tmp/m.json"])) {
            Ok(CliAction::Run { manifest }) => {
                assert_eq!(manifest, Some(PathBuf::from("/tmp/m.json")));
            }
            _ => panic!("expected Run with manifest"),
        }
        match parse_args(os(&["mcp-stdio-shim", "--manifest=/tmp/m2.json"])) {
            Ok(CliAction::Run { manifest }) => {
                assert_eq!(manifest, Some(PathBuf::from("/tmp/m2.json")));
            }
            _ => panic!("expected Run with manifest="),
        }
        assert!(parse_args(os(&["mcp-stdio-shim", "--bogus"])).is_err());
        assert!(parse_args(os(&["mcp-stdio-shim", "--manifest"])).is_err());
    }
}
