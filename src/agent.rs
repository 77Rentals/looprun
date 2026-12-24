//! Run Claude Code once, without a person, and read its report.

use std::time::Duration;

use serde_json::Value;

use crate::process;
use crate::spec::Spec;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub summary: String,
    /// None when the run died before it could say what it spent.
    pub cost_usd: Option<f64>,
    /// Set when the agent itself failed, such as an expired login.
    pub error: Option<String>,
}

pub fn attempt(spec: &Spec, prompt: &str, budget_usd: f64, time_left: Duration) -> Report {
    let agent = &spec.agent;
    let mut command = agent.command.clone();
    let budget = format!("{budget_usd:.4}");
    command.extend(
        [
            "-p",
            "--output-format",
            "json",
            "--max-budget-usd",
            &budget,
            "--permission-mode",
            &agent.permission_mode,
            // Nobody is watching: deny what would ask instead of waiting.
            "--permission-prompts",
            "none",
        ]
        .map(String::from),
    );
    command.extend(["--tools".into(), agent.tools.join(",")]);
    if !agent.personal_setup {
        // Cheaper, and an unattended run cannot reach your mail or calendar.
        command.extend(
            ["--setting-sources", "project,local", "--strict-mcp-config"].map(String::from),
        );
    }
    if let Some(model) = &agent.model {
        command.extend(["--model".into(), model.clone()]);
    }
    if !agent.allowed_tools.is_empty() {
        command.push("--allowedTools".into());
        command.extend(agent.allowed_tools.iter().cloned());
    }

    let timeout = Duration::from_secs_f64(agent.timeout_minutes * 60.0).min(time_left);
    match process::run(&command, &spec.workdir, prompt, timeout) {
        // It never started, so it cost nothing.
        Err(e) => {
            Report { cost_usd: Some(0.0), error: Some(format!("{e:#}")), ..Report::default() }
        }
        Ok(out) if out.timed_out => {
            Report { error: Some("the agent ran out of time".into()), ..Report::default() }
        }
        Ok(out) => read_report(&out.stdout, &out.stderr, out.code),
    }
}

fn read_report(stdout: &str, stderr: &str, code: Option<i32>) -> Report {
    let json = stdout
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["type"] == "result");
    let Some(json) = json else {
        let detail = if stderr.trim().is_empty() { stdout } else { stderr };
        let detail: String = detail.trim().chars().take(300).collect();
        return Report {
            error: Some(format!("no report from the agent (exit {code:?}): {detail}")),
            ..Report::default()
        };
    };
    let summary = json["result"].as_str().unwrap_or_default().to_string();
    let subtype = json["subtype"].as_str().unwrap_or_default();
    // Trust is_error over subtype: an expired login reports subtype "success".
    // Hitting the budget is a normal way for an attempt to end.
    let failed = json["is_error"].as_bool().unwrap_or(false) && subtype != "error_max_budget_usd";
    let error =
        failed.then(|| if summary.is_empty() { subtype.to_string() } else { summary.clone() });
    Report { cost_usd: json["total_cost_usd"].as_f64(), summary, error }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_login_is_an_error_even_though_subtype_says_success() {
        let line = r#"{"type":"result","subtype":"success","is_error":true,"total_cost_usd":0,"result":"Failed to authenticate"}"#;
        let report = read_report(line, "", Some(1));
        assert_eq!(report.error.as_deref(), Some("Failed to authenticate"));
        assert_eq!(report.cost_usd, Some(0.0));
    }

    #[test]
    fn reads_cost_and_summary() {
        let line = r#"{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.12,"result":"Fixed it"}"#;
        let report = read_report(&format!("warning: noise\n{line}\n"), "", Some(0));
        let expected = Report { summary: "Fixed it".into(), cost_usd: Some(0.12), error: None };
        assert_eq!(report, expected);
    }

    #[test]
    fn running_out_of_budget_is_not_an_agent_failure() {
        let line = r#"{"type":"result","subtype":"error_max_budget_usd","is_error":true,"total_cost_usd":0.5}"#;
        assert_eq!(read_report(line, "", Some(1)).error, None);
    }

    #[test]
    fn garbage_output_is_an_error_with_unknown_cost() {
        let report = read_report("", "boom", Some(3));
        assert!(report.error.unwrap().contains("boom"));
        assert_eq!(report.cost_usd, None);
    }
}
