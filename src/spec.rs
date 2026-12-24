//! The loop spec: a TOML file that says what to do and when to stop.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)] // a typo in a limit must be an error, not ignored
pub struct Spec {
    pub name: String,
    /// Folder the agent works in, relative to the spec file.
    #[serde(default = "this_folder")]
    pub workdir: PathBuf,
    pub prompt: String,
    /// Files or folders the agent must not change, such as the tests.
    #[serde(default)]
    pub protect: Vec<PathBuf>,
    #[serde(default)]
    pub agent: AgentSpec,
    pub check: CheckSpec,
    #[serde(default)]
    pub limits: Limits,
    pub notify: Option<NotifySpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentSpec {
    /// Program and leading arguments. Claude Code's flags are added after it.
    pub command: Vec<String>,
    pub model: Option<String>,
    pub permission_mode: String,
    /// The built-in tools Claude gets. Each one adds to the cost of a run.
    pub tools: Vec<String>,
    /// Commands it may run without asking, such as "Bash(npm test)".
    pub allowed_tools: Vec<String>,
    /// Also load your own plugins, skills, settings and connectors.
    pub personal_setup: bool,
    pub timeout_minutes: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    /// Exit code 0 means the work is done. Anything else means keep going.
    pub command: Vec<String>,
    #[serde(default = "five")]
    pub timeout_minutes: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_attempts: u32,
    pub max_cost_usd: f64,
    pub max_minutes: f64,
    /// Stop after this many attempts in a row end in the same failure.
    pub stuck_after: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotifySpec {
    /// Receives the message on standard input.
    pub command: Vec<String>,
    #[serde(default)]
    pub on_done: bool,
}

fn this_folder() -> PathBuf {
    PathBuf::from(".")
}

fn five() -> f64 {
    5.0
}

impl Default for AgentSpec {
    fn default() -> Self {
        Self {
            command: vec!["claude".into()],
            model: None,
            permission_mode: "acceptEdits".into(),
            tools: ["Read", "Edit", "Write", "Glob", "Grep", "Bash"].map(String::from).to_vec(),
            allowed_tools: vec![],
            personal_setup: false,
            timeout_minutes: 15.0,
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_attempts: 5, max_cost_usd: 2.0, max_minutes: 60.0, stuck_after: 3 }
    }
}

impl Spec {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("could not read {}", path.display()))?;
        let mut spec: Spec =
            toml::from_str(&text).with_context(|| format!("problem in {}", path.display()))?;
        let full = std::path::absolute(path)?;
        let base = full.parent().context("the spec has no parent folder")?;
        spec.workdir = base.join(&spec.workdir);
        spec.validate()?;
        Ok(spec)
    }

    fn validate(&self) -> Result<()> {
        let name_ok = !self.name.is_empty()
            && self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !name_ok {
            bail!("name may only use letters, digits, - and _ (it becomes a folder name)");
        }
        if self.prompt.trim().is_empty() {
            bail!("prompt is empty");
        }
        if !self.workdir.is_dir() {
            bail!("workdir does not exist: {}", self.workdir.display());
        }
        for (what, command) in [
            ("agent.command", Some(&self.agent.command)),
            ("check.command", Some(&self.check.command)),
            ("notify.command", self.notify.as_ref().map(|n| &n.command)),
        ] {
            if command.is_some_and(|c| c.is_empty()) {
                bail!("{what} is empty");
            }
        }
        if self.agent.tools.is_empty() {
            bail!("agent.tools is empty; use [\"default\"] for all of Claude's tools");
        }
        let limits = &self.limits;
        if limits.max_attempts == 0 || limits.stuck_after == 0 {
            bail!("max_attempts and stuck_after must be at least 1");
        }
        // The upper bound also rejects infinity and NaN, which TOML allows.
        for (what, value) in [
            ("limits.max_cost_usd", limits.max_cost_usd),
            ("limits.max_minutes", limits.max_minutes),
            ("agent.timeout_minutes", self.agent.timeout_minutes),
            ("check.timeout_minutes", self.check.timeout_minutes),
        ] {
            if !(value > 0.0 && value <= 100_000.0) {
                bail!("{what} must be more than 0 and at most 100000");
            }
        }
        Ok(())
    }

    /// Where this loop keeps its state and log.
    pub fn home(&self) -> PathBuf {
        self.workdir.join(".looprun").join(&self.name)
    }
}
