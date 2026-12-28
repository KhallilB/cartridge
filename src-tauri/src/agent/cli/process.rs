//! Starts an agent program the user installed, and makes sure nothing it started is left behind.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{env, io, iter, thread};

use serde_json::Value;
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

use crate::agent::config::AgentError;

/// How long a program gets to finish once its input is closed.
const GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);
const MAX_LINE: usize = 16 << 20;
const STDERR_TAIL: usize = 4096;

pub struct Launch {
    /// A full path the caller already chose. On Windows, an `.exe`.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}

/// A running agent program. Dropping it ends the program and everything it started.
pub struct AgentProcess {
    tree: Tree,
    /// `None` closes the program's input once everything sent has been written.
    input: Option<mpsc::UnboundedSender<Vec<u8>>>,
    output: BufReader<ChildStdout>,
    line: Vec<u8>,
    exited: bool,
    stderr: Arc<Mutex<Vec<u8>>>,
}

impl AgentProcess {
    pub async fn start(launch: Launch) -> Result<Self, AgentError> {
        let command = command(launch)?;
        Self::spawn(command)
            .map_err(|e| AgentError::Stopped(format!("The agent could not start: {e}")))
    }

    fn spawn(command: Command) -> io::Result<Self> {
        let mut tree = Tree::spawn(command)?;
        let closed = || io::Error::from(io::ErrorKind::BrokenPipe);
        let child = &mut tree.child;
        let stdin = ChildStdin::from_std(child.stdin.take().ok_or_else(closed)?)?;
        let stdout = ChildStdout::from_std(child.stdout.take().ok_or_else(closed)?)?;
        let stderr = ChildStderr::from_std(child.stderr.take().ok_or_else(closed)?)?;

        let (input, lines) = mpsc::unbounded_channel();
        tokio::spawn(write_lines(stdin, lines));
        let tail = Arc::default();
        tokio::spawn(keep_tail(stderr, Arc::clone(&tail)));
        Ok(Self {
            tree,
            input: Some(input),
            output: BufReader::new(stdout),
            line: Vec::new(),
            exited: false,
            stderr: tail,
        })
    }

    /// Queues one message as a line of JSON.
    pub fn send(&self, message: &Value) -> Result<(), AgentError> {
        let line = format!("{message}\n").into_bytes();
        let sent = self.input.as_ref().map(|input| input.send(line));
        sent.and_then(Result::ok).ok_or_else(stopped)
    }

    /// The next whole line. Safe to drop and call again: text already read is kept.
    /// After an error the program has been ended, and a last line without an end is dropped.
    pub async fn next_line(&mut self) -> Result<String, AgentError> {
        let line = self.read_line().await;
        if line.is_err() {
            self.tree.kill();
        }
        line
    }

    async fn read_line(&mut self) -> Result<String, AgentError> {
        loop {
            let read = tokio::select! {
                biased;
                read = self.output.fill_buf() => read.unwrap_or_default(),
                () = self.tree.exited(), if !self.exited => {
                    // A child left behind would hold the output open.
                    self.tree.kill();
                    self.exited = true;
                    continue;
                }
                () = sleep(GRACE), if self.exited => &[],
            };
            if read.is_empty() {
                return Err(stopped());
            }
            let end = read.iter().position(|&byte| byte == b'\n');
            let used = end.map_or(read.len(), |at| at + 1);
            if self.line.len() + used > MAX_LINE {
                return Err(AgentError::Stopped(
                    "The agent sent too much at once".into(),
                ));
            }
            self.line.extend(read.iter().take(used));
            self.output.consume(used);
            if end.is_some() {
                let line = String::from_utf8(std::mem::take(&mut self.line))
                    .map_err(|_| AgentError::Stopped("The agent sent unreadable text".into()))?;
                return Ok(line.trim_end_matches(['\r', '\n']).to_owned());
            }
        }
    }

    /// The end of the program's error output. It may hold a sign-in: never log or show it.
    pub fn stderr_tail(&self) -> String {
        let tail = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&tail).into_owned()
    }

    /// Closes the program's input and gives it a moment to finish before ending everything.
    pub async fn end(mut self) {
        self.input = None;
        let finished = async {
            tokio::select! {
                () = self.tree.exited() => {}
                // A program that can't write its last output can't finish.
                () = discard(&mut self.output) => {}
            }
        };
        let _ = timeout(GRACE, finished).await;
    }
}

fn stopped() -> AgentError {
    AgentError::Stopped("The agent stopped before it finished".into())
}

fn command(launch: Launch) -> Result<Command, AgentError> {
    let invalid = |m: &str| AgentError::InvalidParams(m.into());
    let program = launch.program;
    let folder = program.parent().filter(|_| program.is_absolute());
    let folder = folder.ok_or_else(|| invalid("the agent program needs a full path"))?;
    let is_exe = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if cfg!(windows) && !is_exe(&program) {
        // Anything else, such as a `.cmd`, would run through a shell.
        return Err(invalid("the agent program must be an .exe file"));
    }
    let path = env::var_os("PATH");
    let folders = path.iter().flat_map(env::split_paths);
    // Codex may need the `node` beside it.
    let path = env::join_paths(iter::once(folder.to_owned()).chain(folders))
        .map_err(|_| invalid("the agent program's folder can't be put on PATH"))?;

    let mut command = Command::new(&program);
    command
        .args(launch.args)
        .envs(launch.env)
        .env("PATH", path)
        // Claude Code won't start inside another Claude Code session.
        .env_remove("CLAUDECODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(command)
}

async fn write_lines(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(&line).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

async fn keep_tail(mut stderr: ChildStderr, tail: Arc<Mutex<Vec<u8>>>) {
    let mut chunk = [0; STDERR_TAIL];
    while let Ok(read @ 1..) = stderr.read(&mut chunk).await {
        let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
        tail.extend(chunk.iter().take(read));
        let extra = tail.len().saturating_sub(STDERR_TAIL);
        tail.drain(..extra);
    }
}

/// Reads and drops output. Never returns, because closed output doesn't mean the program ended.
async fn discard(output: &mut BufReader<ChildStdout>) {
    let _ = tokio::io::copy(output, &mut tokio::io::sink()).await;
    std::future::pending().await
}

/// The program, everything it starts, and the folder it runs in.
struct Tree {
    child: Child,
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
    folder: TempDir,
}

impl Tree {
    async fn exited(&mut self) {
        while !self.has_exited() {
            sleep(POLL).await;
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
        let deadline = Instant::now() + GRACE;
        let wait_until = |done: &mut dyn FnMut() -> bool| {
            while !done() && Instant::now() < deadline {
                thread::sleep(POLL);
            }
        };
        // Collecting the program frees its group id, so nothing may signal the group after this.
        wait_until(&mut || !matches!(self.child.try_wait(), Ok(None)));
        // Windows keeps a folder until the last program running in it is gone.
        let folder = self.folder.path();
        wait_until(&mut || std::fs::remove_dir_all(folder).is_ok() || !folder.exists());
    }
}

#[cfg(unix)]
impl Tree {
    fn spawn(mut command: Command) -> io::Result<Self> {
        use std::os::unix::{fs::PermissionsExt, process::CommandExt};

        let private = std::fs::Permissions::from_mode(0o700);
        let folder = tempfile::Builder::new().permissions(private).tempdir()?;
        // The group is set before the program runs, so no child can start outside it.
        let child = command.current_dir(&folder).process_group(0).spawn()?;
        Ok(Self { child, folder })
    }

    fn has_exited(&mut self) -> bool {
        self.peek() != Some(false)
    }

    /// Whether the program has exited, without collecting it. `None` if its id is no longer ours.
    fn peek(&self) -> Option<bool> {
        // SAFETY: `siginfo_t` is a plain C struct, for which all zeroes is a valid value.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: `info` is valid for writes during the call, and WNOWAIT leaves `child` to collect.
        let result = unsafe { libc::waitid(libc::P_PID, self.child.id(), &mut info, flags) };
        (result == 0).then_some(info.si_signo != 0)
    }

    fn kill(&mut self) {
        if self.peek().is_some() {
            // SAFETY: no memory is shared, and an uncollected child keeps its group id from reuse.
            unsafe { libc::killpg(self.child.id().cast_signed(), libc::SIGKILL) };
        }
    }
}

#[cfg(windows)]
impl Tree {
    fn spawn(mut command: Command) -> io::Result<Self> {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

        let folder = tempfile::tempdir()?;
        let job = new_job()?;
        let child = command
            .current_dir(&folder)
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()?;
        let tree = Self { child, job, folder };
        tree.join_job_and_run()?;
        Ok(tree)
    }

    /// The program starts paused, so no child can start outside the job.
    fn join_job_and_run(&self) -> io::Result<()> {
        use std::os::windows::{io::AsRawHandle, process::ChildExt};
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::ResumeThread;

        let (job, child) = (self.job.as_raw_handle(), self.child.as_raw_handle());
        // SAFETY: `self` owns both handles, so they are open during the call.
        if unsafe { AssignProcessToJobObject(job, child) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let thread = self.child.main_thread_handle().as_raw_handle();
        // SAFETY: `self.child` owns the thread handle, so it is open during the call.
        if unsafe { ResumeThread(thread) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn has_exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn kill(&mut self) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;

        // SAFETY: `self` owns the job handle, so it is open and can't name another job.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
        // Covers a program that could not join the job.
        let _ = self.child.kill();
    }
}

/// A job that ends its programs when its last handle closes, so also if Cartridge crashes.
#[cfg(windows)]
fn new_job() -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    // SAFETY: both arguments may be null, meaning default security and no name.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so this is a new open handle that nothing else owns.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the pointer and size describe `limits`, which outlives the call.
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}
