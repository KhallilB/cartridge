use std::io::{self, BufRead, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::time::Duration;
use std::{env, fs, thread};

use serde::Deserialize;
use serde_json::{json, Map, Value};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    /// Skips input until a line contains this text. Closed input ends the program.
    Expect(String),
    /// Waits until input is closed.
    Closed,
    /// Prints each item as one line: text as it is, anything else as JSON.
    Print(Vec<Value>),
    /// Writes each piece on its own, with no line end.
    Write(Vec<Piece>),
    /// Writes this many bytes with no line end.
    Flood {
        stream: Stream,
        bytes: usize,
    },
    SleepMs(u64),
    Exit(i32),
    /// Starts this program again with another script. The child keeps our output open.
    Child(PathBuf),
    /// Connects and stays connected, so a test sees this program end.
    Connect(String),
    /// Waits until the test closes the newest connection.
    HungUp,
    /// Moves to a new process group. Does nothing on Windows, like the next one.
    LeaveGroup,
    /// Moves to a new session.
    LeaveSession,
    /// Prints the process id, the current folder and these environment variables as JSON.
    Report(Vec<String>),
    /// Adds the arguments and these environment variables to a file, as one line of JSON.
    Record {
        to: PathBuf,
        env: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Piece {
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stream {
    Stdout,
    Stderr,
}

/// Plays every step, then waits for input to close, as a real agent does between messages.
pub fn play(script: &Path) {
    let steps = fs::read(script).expect("script file");
    let steps: Vec<Step> = serde_json::from_slice(&steps).expect("a list of steps");
    let (mut children, mut connections) = (Vec::new(), Vec::new());
    for step in steps {
        match step {
            Step::Expect(text) => {
                let found = io::stdin().lock().lines().map_while(Result::ok);
                if !found.into_iter().any(|line| line.contains(&text)) {
                    process::exit(0);
                }
            }
            Step::Closed => wait_for_close(),
            Step::Print(lines) => {
                for line in lines {
                    let line = line
                        .as_str()
                        .map_or_else(|| line.to_string(), str::to_owned);
                    write(&Stream::Stdout, format!("{line}\n").as_bytes());
                }
            }
            Step::Write(pieces) => {
                for piece in pieces {
                    match piece {
                        Piece::Text(text) => write(&Stream::Stdout, text.as_bytes()),
                        Piece::Bytes(bytes) => write(&Stream::Stdout, &bytes),
                    }
                }
            }
            Step::Flood { stream, bytes } => write(&stream, &vec![b'x'; bytes]),
            Step::SleepMs(ms) => thread::sleep(Duration::from_millis(ms)),
            Step::Exit(code) => process::exit(code),
            Step::Child(script) => {
                let mut child = Command::new(env::current_exe().expect("this program"));
                child.env("SCRIPTED_AGENT", script).stdin(Stdio::null());
                children.push(child.spawn().expect("child"));
            }
            Step::Connect(address) => {
                connections.push(TcpStream::connect(address).expect("connect"));
            }
            Step::HungUp => {
                let connection: &mut TcpStream = connections.last_mut().expect("a connection");
                let _ = io::copy(connection, &mut io::sink());
            }
            Step::LeaveGroup => {
                // SAFETY: takes no pointers and only moves this process.
                #[cfg(unix)]
                assert_eq!(unsafe { libc::setpgid(0, 0) }, 0);
            }
            Step::LeaveSession => {
                // SAFETY: takes no pointers and only moves this process.
                #[cfg(unix)]
                assert_ne!(unsafe { libc::setsid() }, -1);
            }
            Step::Report(names) => {
                let folder = env::current_dir().expect("folder");
                let report =
                    json!({ "id": process::id(), "folder": folder, "env": variables(names) });
                write(&Stream::Stdout, format!("{report}\n").as_bytes());
            }
            Step::Record { to, env } => {
                let args: Vec<String> = env::args().skip(1).collect();
                let record = json!({ "args": args, "env": variables(env) });
                let file = fs::OpenOptions::new().create(true).append(true).open(to);
                writeln!(file.expect("record file"), "{record}").expect("record");
            }
        }
    }
    wait_for_close();
}

fn variables(names: Vec<String>) -> Map<String, Value> {
    names
        .into_iter()
        .map(|name| (name.clone(), env::var(name).ok().into()))
        .collect()
}

fn wait_for_close() {
    io::copy(&mut io::stdin().lock(), &mut io::sink()).expect("input");
}

fn write(stream: &Stream, bytes: &[u8]) {
    let mut out: Box<dyn Write> = match stream {
        Stream::Stdout => Box::new(io::stdout()),
        Stream::Stderr => Box::new(io::stderr()),
    };
    // The reader may be gone already, which is not this program's failure.
    if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
        process::exit(1);
    }
}
