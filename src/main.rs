use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use looprun::engine::{self, Ending};
use looprun::process;
use looprun::spec::Spec;
use looprun::state::{self, State};

/// Run an AI agent until a check you trust says the work is done.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write a starter spec file
    Init { file: PathBuf },
    /// Run a loop, or continue one that stopped
    Run {
        spec: PathBuf,
        /// Forget earlier attempts, costs and protected-file fingerprints
        #[arg(long)]
        reset: bool,
    },
    /// Show where a loop stands
    Status { spec: PathBuf },
}

fn main() -> ExitCode {
    // Exit codes: 0 done, 1 something is set up wrong, 2 stopped and needs you.
    match dispatch() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

fn dispatch() -> Result<ExitCode> {
    match Cli::parse().command {
        Cmd::Init { file } => init(&file),
        Cmd::Run { spec, reset } => run(&Spec::load(&spec)?, reset),
        Cmd::Status { spec } => status(&Spec::load(&spec)?),
    }
}

fn init(file: &Path) -> Result<ExitCode> {
    if file.exists() {
        bail!("{} already exists", file.display());
    }
    std::fs::write(file, include_str!("starter.toml"))?;
    println!("Wrote {}. Edit it, then: looprun run {}", file.display(), file.display());
    Ok(ExitCode::SUCCESS)
}

fn run(spec: &Spec, reset: bool) -> Result<ExitCode> {
    #[cfg(unix)]
    process::stop_on_signals()?;
    let home = spec.home();
    let _lock = state::lock(&home)?; // released when this function ends
    let mut state = if reset { State::default() } else { State::load(&home)? };
    if state.status == Ending::Done.to_string() {
        state = State::default(); // the last job finished, so this is a new one
    }

    println!("loop '{}' in {}", spec.name, spec.workdir.display());
    let result = engine::run(spec, &mut state);
    let (message, done) = match &result {
        Ok(ending) => (ending.to_string(), *ending == Ending::Done),
        Err(e) => (format!("stopped: {e:#}"), false),
    };
    let plural = if state.attempts == 1 { "" } else { "s" };
    println!("{message}\n{} attempt{plural}, ${:.2} spent", state.attempts, state.spent_usd);

    if let Some(notify) = &spec.notify
        && (!done || notify.on_done)
    {
        let text = format!(
            "Loop '{}' {message}\nAttempts: {}, spent: ${:.2}\n",
            spec.name, state.attempts, state.spent_usd
        );
        match process::run(&notify.command, &spec.workdir, &text, Duration::from_secs(60)) {
            Ok(out) if out.ok() => {}
            Ok(out) => eprintln!("warning: the notification failed: {}", out.stderr.trim()),
            Err(e) => eprintln!("warning: the notification failed: {e:#}"),
        }
    }
    result?;
    Ok(if done { ExitCode::SUCCESS } else { ExitCode::from(2) })
}

fn status(spec: &Spec) -> Result<ExitCode> {
    let state = State::load(&spec.home())?;
    let status = if state.status.is_empty() { "never run" } else { &state.status };
    println!("{}: {status}", spec.name);
    println!("attempts: {} of {}", state.attempts, spec.limits.max_attempts);
    println!("spent:    ${:.2} of ${:.2}", state.spent_usd, spec.limits.max_cost_usd);
    if !state.last_failure.is_empty() && state.status != Ending::Done.to_string() {
        println!("last failure:\n{}", state.last_failure);
    }
    Ok(ExitCode::SUCCESS)
}
