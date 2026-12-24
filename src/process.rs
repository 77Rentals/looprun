//! Run a program with a time limit and capture what it prints.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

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
    // On Linux and macOS, give it its own group so a timeout can stop its
    // children too. Windows does that through taskkill, below.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);

    let mut child = cmd.spawn().with_context(|| format!("could not start '{program}'"))?;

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
    let pid = child.id();
    #[cfg(windows)]
    let mut killer = {
        let mut k = Command::new("taskkill");
        k.args(["/T", "/F", "/PID", &pid.to_string()]);
        k
    };
    #[cfg(unix)]
    let mut killer = {
        let mut k = Command::new("kill");
        k.args(["-KILL", "--", &format!("-{pid}")]);
        k
    };
    let _ = killer.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill(); // in case the tree kill was not available
}
