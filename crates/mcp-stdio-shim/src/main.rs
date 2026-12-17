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
    Run(Option<PathBuf>),
    Version,
    Help,
}

fn parse_args<I: IntoIterator<Item = OsString>>(args: I) -> Result<CliAction, String> {
    let mut iter = args.into_iter().skip(1);
    let mut manifest = None;
    while let Some(arg) = iter.next() {
        match arg.to_str().ok_or("invalid non-UTF-8 CLI flag")? {
            "--version" | "-V" => return Ok(CliAction::Version),
            "--help" | "-h" => return Ok(CliAction::Help),
            "--manifest" => {
                let v = iter.next().ok_or("--manifest requires a file path")?;
                if v.is_empty() {
                    return Err("--manifest path must not be empty".into());
                }
                manifest = Some(PathBuf::from(v));
            }
            other => {
                if let Some(v) = other.strip_prefix("--manifest=").filter(|s| !s.is_empty()) {
                    manifest = Some(PathBuf::from(v));
                } else {
                    return Err(format!("unknown argument: {other}"));
                }
            }
        }
    }
    Ok(CliAction::Run(manifest))
}

fn main() -> ExitCode {
    match parse_args(std::env::args_os()) {
        Err(msg) => {
            eprintln!("mcp-stdio-shim: {msg}");
            ExitCode::from(2)
        }
        Ok(CliAction::Version) => {
            println!("mcp-stdio-shim {}", shim_version());
            ExitCode::SUCCESS
        }
        Ok(CliAction::Help) => {
            eprintln!("Usage: mcp-stdio-shim [--manifest <path>] [--version]");
            ExitCode::SUCCESS
        }
        Ok(CliAction::Run(manifest)) => {
            let path = match resolve_manifest_path(manifest.as_deref()) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("mcp-stdio-shim: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let mut proxy = Proxy::new(
                FsManifestLoader::new(path),
                LoopbackHttpTransport::default(),
            );
            let (stdin, stdout) = (io::stdin(), io::stdout());
            match proxy.run(&mut stdin.lock(), &mut stdout.lock()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) if e.kind() == ErrorKind::BrokenPipe => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("mcp-stdio-shim: stdio I/O error: {}", e.kind());
                    ExitCode::FAILURE
                }
            }
        }
    }
}
