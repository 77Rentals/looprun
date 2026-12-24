//! The loop: check, decide whether to go again, attempt, repeat.

use std::fmt;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::json;

use crate::spec::Spec;
use crate::state::{self, State};
use crate::{agent, guard, process};

/// Why the loop ended. Only Done means success; the rest need a person.
#[derive(Debug, Clone, PartialEq)]
pub enum Ending {
    Done,
    OutOfAttempts,
    OutOfMoney,
    OutOfTime,
    Stuck,
    ProtectedFilesChanged(Vec<String>),
    AgentFailing(String),
}

impl fmt::Display for Ending {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Ending::Done => write!(f, "done: the check passes"),
            Ending::OutOfAttempts => write!(f, "stopped: no attempts left"),
            Ending::OutOfMoney => write!(f, "stopped: the budget is used up"),
            Ending::OutOfTime => write!(f, "stopped: out of time"),
            Ending::Stuck => write!(f, "stopped: the same failure keeps coming back"),
            Ending::ProtectedFilesChanged(files) => {
                write!(f, "stopped: protected files were changed: {}", files.join(", "))
            }
            Ending::AgentFailing(why) => write!(f, "stopped: the agent is not working: {why}"),
        }
    }
}

const AGENT_ERRORS_ALLOWED: u32 = 2;
/// Less than this is not enough for a useful attempt.
const SMALLEST_BUDGET_USD: f64 = 0.01;

pub fn run(spec: &Spec, state: &mut State) -> Result<Ending> {
    let home = spec.home();
    let started = Instant::now();
    let max_time = Duration::from_secs_f64(spec.limits.max_minutes * 60.0);
    let time_left = || max_time.saturating_sub(started.elapsed());

    let baseline = match &state.protected {
        Some(saved) => saved.clone(),
        None => guard::snapshot(&spec.workdir, &spec.protect)?,
    };
    state.protected = Some(baseline.clone());
    state.status = "running".into();
    state.save(&home)?;
    state::log(&home, "start", json!({"attempts": state.attempts, "spent_usd": state.spent_usd}))?;

    let mut just_attempted = false;
    let mut agent_errors = 0;

    let ending = loop {
        // 1. Were the rules broken? Look before trusting the check.
        let changed = guard::changed(&baseline, &guard::snapshot(&spec.workdir, &spec.protect)?);
        if !changed.is_empty() {
            break Ending::ProtectedFilesChanged(changed);
        }
        if time_left().is_zero() {
            break Ending::OutOfTime;
        }

        // 2. Is it done? Asked before the first attempt too: it may be free.
        let Some(failure) = check(spec, time_left())? else {
            break Ending::Done;
        };
        println!("  check: not yet");

        // 3. Is there a reason to stop?
        let same = same_failure(&failure, &state.last_failure);
        state.same_failure_count = match (just_attempted, same) {
            (true, true) => state.same_failure_count + 1,
            (true, false) => 1,
            (false, true) => state.same_failure_count, // no new attempt to count
            (false, false) => 0,
        };
        state.last_failure = failure;
        if state.same_failure_count >= spec.limits.stuck_after {
            break Ending::Stuck;
        }
        if state.attempts >= spec.limits.max_attempts {
            break Ending::OutOfAttempts;
        }
        let budget = spec.limits.max_cost_usd - state.spent_usd;
        if budget < SMALLEST_BUDGET_USD {
            break Ending::OutOfMoney;
        }
        if time_left().is_zero() {
            break Ending::OutOfTime;
        }

        // 4. Try again. Save first, so a crash still counts this attempt.
        state.attempts += 1;
        state.reserved_usd = budget;
        state.save(&home)?;
        println!("attempt {} of {} (${budget:.2} left)", state.attempts, spec.limits.max_attempts);

        let report = agent::attempt(spec, &prompt(spec, state), budget, time_left());

        // An unknown cost counts as the whole budget we allowed it.
        let cost = report.cost_usd.unwrap_or(budget);
        state.spent_usd += cost;
        state.reserved_usd = 0.0;
        state.save(&home)?;
        state::log(
            &home,
            "attempt",
            json!({
                "attempt": state.attempts, "cost_usd": cost,
                "cost_known": report.cost_usd.is_some(),
                "summary": report.summary, "error": report.error,
            }),
        )?;

        // A broken agent says nothing about whether the task is stuck.
        just_attempted = report.error.is_none();
        if let Some(why) = report.error {
            println!("  agent error: {why}");
            agent_errors += 1;
            if agent_errors >= AGENT_ERRORS_ALLOWED {
                break Ending::AgentFailing(why);
            }
        } else {
            agent_errors = 0;
        }
    };

    state.status = ending.to_string();
    state.save(&home)?;
    state::log(
        &home,
        "end",
        json!({"status": state.status, "attempts": state.attempts, "spent_usd": state.spent_usd}),
    )?;
    Ok(ending)
}

/// None when the check passes, else what it printed.
fn check(spec: &Spec, time_left: Duration) -> Result<Option<String>> {
    let limit = Duration::from_secs_f64(spec.check.timeout_minutes * 60.0).min(time_left);
    let out = process::run(&spec.check.command, &spec.workdir, "", limit)?;
    if out.ok() {
        return Ok(None);
    }
    let mut text = format!("{}\n{}", out.stdout.trim(), out.stderr.trim()).trim().to_string();
    if out.timed_out {
        text.push_str("\n(the check ran out of time)");
    } else if text.is_empty() {
        text = format!("(the check printed nothing; exit code {:?})", out.code);
    }
    Ok(Some(last_chars(&text, 4000)))
}

/// Each attempt starts fresh, so it must be told everything it needs.
fn prompt(spec: &Spec, state: &State) -> String {
    let mut text = format!(
        "{}\n\nYou are one attempt in an automated loop. Nobody can answer questions. \
         When you finish, this command decides whether the work is done:\n{}\n\n",
        spec.prompt.trim(),
        spec.check.command.join(" ")
    );
    if !spec.protect.is_empty() {
        let names: Vec<_> = spec.protect.iter().map(|f| f.display().to_string()).collect();
        text += &format!("Do not change these, or the loop stops: {}\n\n", names.join(", "));
    }
    if state.attempts > 1 {
        text += &format!(
            "This is attempt {}. Earlier attempts may have changed files here, so look at \
             the current state first, and try a different idea if the last one failed.\n\n",
            state.attempts
        );
    }
    text + &format!("The check currently fails with this output:\n{}\n", state.last_failure)
}

fn same_failure(a: &str, b: &str) -> bool {
    without_timings(a) == without_timings(b)
}

/// Test tools print timings such as "0.002s" or "12:30:05" that change every
/// run. Blank those numbers, but keep whole ones: 3 failures is not 2 failures.
fn without_timings(text: &str) -> String {
    let in_number = |c: char| c.is_ascii_digit() || c == '.' || c == ':';
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        result.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !in_number(c)).unwrap_or(rest.len());
        let number = rest[..end].trim_end_matches(['.', ':']);
        result.push_str(if number.contains(['.', ':']) { "#" } else { number });
        rest = &rest[number.len()..];
    }
    result + rest
}

fn last_chars(text: &str, max: usize) -> String {
    let skip = text.chars().count().saturating_sub(max);
    text.chars().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timings_do_not_hide_a_repeated_failure() {
        assert!(same_failure("Ran 3 tests in 0.002s", "Ran 3 tests in 0.117s"));
        assert!(same_failure("[12:30:05] boom.", "[12:31:59] boom."));
    }

    #[test]
    fn fewer_failures_counts_as_progress() {
        assert!(!same_failure("failures=3", "failures=2"));
    }

    #[test]
    fn cutting_text_is_safe_with_accents() {
        assert_eq!(last_chars("canción", 3), "ión");
    }
}
