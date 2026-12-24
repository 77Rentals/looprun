//! What the loop remembers between attempts, and after a crash.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::guard::Snapshot;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    pub attempts: u32,
    pub spent_usd: f64,
    /// The most the attempt in progress may cost. If we crash during it, the
    /// next run counts this as spent, so a crash can never hide a cost.
    pub reserved_usd: f64,
    pub last_failure: String,
    pub same_failure_count: u32,
    pub protected: Option<Snapshot>,
    /// "running", or why the last run ended.
    pub status: String,
}

impl State {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("state.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path)?;
        let mut state: State = serde_json::from_str(&text)
            .with_context(|| format!("{} is damaged; run with --reset", path.display()))?;
        state.spent_usd += std::mem::take(&mut state.reserved_usd);
        Ok(state)
    }

    /// Write to a second file, then swap: a crash never leaves half a file.
    pub fn save(&self, home: &Path) -> Result<()> {
        let temp = home.join("state.json.tmp");
        fs::write(&temp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&temp, home.join("state.json"))?;
        Ok(())
    }
}

/// Add one line to the log: what happened and when (Unix time).
pub fn log(home: &Path, event: &str, mut details: Value) -> Result<()> {
    details["event"] = json!(event);
    details["time"] = json!(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs());
    let mut file = OpenOptions::new().create(true).append(true).open(home.join("log.jsonl"))?;
    writeln!(file, "{details}")?;
    Ok(())
}

/// Hold this while running. The system releases it if the program dies.
pub fn lock(home: &Path) -> Result<File> {
    fs::create_dir_all(home)?;
    if let Some(parent) = home.parent() {
        fs::write(parent.join(".gitignore"), "*\n")?; // keep logs out of git
    }
    let file = File::create(home.join("lock"))?;
    if file.try_lock().is_err() {
        bail!("this loop is already running");
    }
    Ok(file)
}
