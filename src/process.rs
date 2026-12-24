//! Run a program with a time limit and capture what it prints.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

/// The program running now, so that a signal can stop it. Its pid is also its
/// group. Windows needs none of this: Ctrl+C reaches the whole console.
#[cfg(unix)]
static RUNNING: Mutex<Option<u32>> = Mutex::new(None);

#[cfg(unix)]
fn running() -> std::sync::MutexGuard<'static, Option<u32>> {
    RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Clears the record when `run` ends. While a signal is being handled this
/// waits for good, so the rest of the program cannot carry on past it.
#[cfg(unix)]
struct Recorded;

#[cfg(unix)]
impl Drop for Recorded {
    fn drop(&mut self) {
        *running() = None;
    }
}

/// A program in its own group does not get our Ctrl+C. So on SIGINT, SIGTERM or
/// SIGHUP, stop its group and exit with 128 plus the signal number.
#[cfg(unix)]
pub fn stop_on_signals() -> Result<()> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

    // A signal that was ignored when we started, as under nohup, stays ignored.
    let wanted = [SIGHUP, SIGINT, SIGTERM].into_iter().filter(|&signal| !is_ignored(signal));
    let mut signals = signal_hook::iterator::Signals::new(wanted)?;
    thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            let running = running(); // held until we are gone
            if let Some(pid) = *running
                && let Err(e) = kill_group(pid)
            {
                // Not eprintln, which panics if the terminal is already gone.
                let _ = writeln!(std::io::stderr(), "warning: the agent may still be running: {e}");
            }
            std::process::exit(128 + signal);
        }
    });
    Ok(())
}

#[cfg(unix)]
fn is_ignored(signal: i32) -> bool {
    // SAFETY: all zeroes is a valid sigaction, and with no new action given,
    // sigaction only writes the current one into it.
    unsafe {
        let mut current: libc::sigaction = std::mem::zeroed();
        libc::sigaction(signal, std::ptr::null(), &mut current) == 0
            && current.sa_sigaction == libc::SIG_IGN
    }
}

#[derive(Debug)]
pub struct Output {
    /// None when the program was killed by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0) && !self.timed_out
    }
}

pub fn run(command: &[String], dir: &Path, input: &str, timeout: Duration) -> Result<Output> {
    let (program, args) = command.split_first().context("empty command")?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // On Linux and macOS, give it its own group so a timeout or a signal can
    // stop its children too. Windows does that through taskkill, below.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);

    // Held while it starts, so a signal cannot arrive before it is recorded.
    #[cfg(unix)]
    let mut record = running();
    let mut child = cmd.spawn().with_context(|| format!("could not start '{program}'"))?;
    #[cfg(unix)]
    let _recorded = {
        *record = Some(child.id());
        drop(record);
        Recorded
    };

    let mut stdin = child.stdin.take().expect("stdin was piped");
    let input = input.as_bytes().to_vec();
    thread::spawn(move || {
        let _ = stdin.write_all(&input); // the program may not read its input
    });
    // Read both pipes while it runs: a full pipe would block it forever.
    let (out, out_reader) = collect(child.stdout.take().expect("stdout was piped"));
    let (err, err_reader) = collect(child.stderr.take().expect("stderr was piped"));

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            kill_tree(&mut child);
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(50));
    };

    // Something it left running in the background can hold the pipes open,
    // so wait only briefly for the last of the output.
    let grace = Instant::now();
    while !(out_reader.is_finished() && err_reader.is_finished())
        && grace.elapsed() < Duration::from_secs(2)
    {
        thread::sleep(Duration::from_millis(10));
    }

    Ok(Output { code: status.code(), stdout: text(&out), stderr: text(&err), timed_out })
}

type Buffer = Arc<Mutex<Vec<u8>>>;

fn collect(mut pipe: impl Read + Send + 'static) -> (Buffer, JoinHandle<()>) {
    let buffer = Buffer::default();
    let shared = Arc::clone(&buffer);
    let reader = thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = pipe.read(&mut chunk) {
            if n == 0 {
                break;
            }
            shared.lock().unwrap().extend_from_slice(&chunk[..n]);
        }
    });
    (buffer, reader)
}

fn text(buffer: &Buffer) -> String {
    String::from_utf8_lossy(&buffer.lock().unwrap()).into_owned()
}

fn kill_tree(child: &mut Child) {
    let _ = kill_group(child.id());
    let _ = child.kill(); // in case the tree kill was not available
}

#[cfg(windows)]
fn kill_group(pid: u32) -> std::io::Result<()> {
    let mut killer = Command::new("taskkill");
    killer.args(["/T", "/F", "/PID", &pid.to_string()]);
    killer.stdout(Stdio::null()).stderr(Stdio::null()).status().map(|_| ())
}

#[cfg(unix)]
fn kill_group(pid: u32) -> std::io::Result<()> {
    // A negative id means a whole group, but -0 is our own group and -1 is
    // every process we may signal, so neither must ever be sent.
    let group = libc::pid_t::try_from(pid).ok().filter(|&id| id > 1);
    let Some(group) = group else {
        return Err(std::io::Error::other(format!("{pid} is not a process group")));
    };
    // SAFETY: kill takes two integers and touches no memory of ours. It is
    // called directly so that stopping needs no other program.
    if unsafe { libc::kill(-group, libc::SIGKILL) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    // No such process: the group is already gone.
    if error.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(error) }
}
