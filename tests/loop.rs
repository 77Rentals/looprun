//! Runs the real program against a fake agent, so no test costs money.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Instant;

struct Case {
    dir: tempfile::TempDir,
}

fn fake() -> PathBuf {
    let program = PathBuf::from(env!("CARGO_BIN_EXE_looprun"));
    let name = format!("fake_agent{}", std::env::consts::EXE_SUFFIX);
    program.parent().unwrap().join("examples").join(name)
}

impl Case {
    fn new(mode: &str, limits: &str) -> Self {
        let case = Case { dir: tempfile::tempdir().unwrap() };
        fs::write(case.dir.path().join("rules.txt"), "original").unwrap();
        case.spec(mode, limits);
        case
    }

    fn spec(&self, mode: &str, limits: &str) {
        let fake = fake();
        let fake = fake.display();
        let text = format!(
            "name = 't'\nprompt = 'Write three lines'\nprotect = ['rules.txt']\n\
             [agent]\ncommand = ['{fake}', '{mode}']\n\
             [check]\ncommand = ['{fake}', 'check']\n\
             [notify]\ncommand = ['{fake}', 'notify']\n\
             [limits]\n{limits}\n"
        );
        fs::write(self.dir.path().join("loop.toml"), text).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_looprun"));
        command.arg("run").arg(self.dir.path().join("loop.toml"));
        command
    }

    fn run(&self) -> Output {
        self.command().output().unwrap()
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.dir.path().join(file)).unwrap_or_default()
    }

    fn state(&self) -> serde_json::Value {
        serde_json::from_str(&self.read(".looprun/t/state.json")).unwrap()
    }
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
fn repeats_until_the_check_passes() {
    let case = Case::new("works", "");
    let out = case.run();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(case.state()["attempts"], 3);
    assert!(case.read("last_prompt.txt").contains("2 of 3 lines"), "the failure is passed on");
    assert_eq!(case.read("notified.txt"), "", "no message when all is well");
    assert_eq!(case.read(".looprun/t/log.jsonl").lines().count(), 5);
}

#[test]
fn loads_your_personal_setup_only_when_asked() {
    let case = Case::new("works", "");
    case.run();
    let args = case.read("last_args.txt");
    assert!(args.contains("--tools Read,Edit,Write,Glob,Grep,Bash"), "{args}");
    assert!(args.contains("--setting-sources project,local --strict-mcp-config"), "{args}");

    let case = Case::new("works", "");
    let text = case
        .read("loop.toml")
        .replace("[agent]", "[agent]\npersonal_setup = true\ntools = ['default']");
    fs::write(case.dir.path().join("loop.toml"), text).unwrap();
    case.run();
    let args = case.read("last_args.txt");
    assert!(args.contains("--tools default"), "{args}");
    assert!(!args.contains("--setting-sources") && !args.contains("--strict-mcp-config"));
}

#[test]
fn costs_nothing_when_already_done() {
    let case = Case::new("works", "");
    fs::write(case.dir.path().join("work.txt"), "a\nb\nc\n").unwrap();
    assert_eq!(case.run().status.code(), Some(0));
    assert_eq!(case.state()["attempts"], 0);
}

#[test]
fn ignores_an_agent_that_only_claims_to_be_done() {
    let case = Case::new("lazy", "stuck_after = 2");
    let out = case.run();
    assert_eq!(out.status.code(), Some(2));
    assert!(said(&out).contains("same failure"), "{}", said(&out));
    assert_eq!(case.state()["attempts"], 2);
    assert!(case.read("notified.txt").contains("same failure"));
}

#[test]
fn stops_when_the_agent_changes_protected_files_even_if_the_check_passes() {
    let case = Case::new("cheats", "");
    let out = case.run();
    assert_eq!(out.status.code(), Some(2));
    assert!(said(&out).contains("rules.txt"));
    assert_eq!(case.run().status.code(), Some(2), "running again does not accept the change");
    let reset = case.command().arg("--reset").output().unwrap();
    assert_eq!(reset.status.code(), Some(0), "a person can accept it");
}

#[test]
fn stops_at_the_attempt_limit_and_continues_when_it_is_raised() {
    let case = Case::new("works", "max_attempts = 1");
    let out = case.run();
    assert_eq!(out.status.code(), Some(2));
    assert!(said(&out).contains("no attempts left"));
    case.spec("works", "max_attempts = 5");
    assert_eq!(case.run().status.code(), Some(0));
    assert_eq!(case.state()["attempts"], 3, "the first attempt still counts");
}

#[test]
fn continuing_without_a_new_attempt_is_not_a_repeated_failure() {
    let case = Case::new("lazy", "max_attempts = 1\nstuck_after = 2");
    for _ in 0..3 {
        assert!(said(&case.run()).contains("no attempts left"));
    }
    assert_eq!(case.state()["same_failure_count"], 1);
}

#[test]
fn counts_a_single_attempt_in_the_singular() {
    let case = Case::new("works", "");
    fs::write(case.dir.path().join("work.txt"), "a\nb\n").unwrap();
    let out = case.run();
    assert!(said(&out).contains("1 attempt, $0.10 spent"), "{}", said(&out));
}

#[test]
fn stops_at_the_budget() {
    let case = Case::new("lazy", "max_cost_usd = 0.15\nstuck_after = 99\nmax_attempts = 99");
    assert!(said(&case.run()).contains("budget"));
    assert_eq!(case.state()["attempts"], 2);
}

#[test]
fn stops_quickly_when_the_agent_is_logged_out() {
    let case = Case::new("logged_out", "max_attempts = 50");
    let out = case.run();
    assert_eq!(out.status.code(), Some(2));
    assert!(said(&out).contains("Failed to authenticate"));
    assert_eq!(case.state()["attempts"], 2);
}

#[test]
fn kills_an_agent_that_hangs_and_assumes_the_worst_about_its_cost() {
    let case = Case::new("hangs", "max_minutes = 0.05\nmax_cost_usd = 1.0");
    let started = Instant::now();
    assert!(said(&case.run()).contains("out of time"));
    assert!(started.elapsed().as_secs() < 20);
    assert_eq!(case.state()["spent_usd"], 1.0);
}

#[test]
fn a_crash_during_an_attempt_still_counts_its_cost() {
    let case = Case::new("works", "max_cost_usd = 1.0");
    let home = case.dir.path().join(".looprun/t");
    fs::create_dir_all(&home).unwrap();
    let crashed = r#"{"attempts":1,"spent_usd":0.2,"reserved_usd":0.8,"last_failure":"","same_failure_count":0,"protected":null,"status":"running"}"#;
    fs::write(home.join("state.json"), crashed).unwrap();
    assert!(said(&case.run()).contains("budget"));
}

#[test]
fn refuses_to_run_twice_at_once() {
    let case = Case::new("hangs", "max_minutes = 0.1");
    let mut first = case.command().spawn().unwrap();
    while case.read("last_prompt.txt").is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(said(&case.run()).contains("already running"));
    first.wait().unwrap();
}

#[test]
fn rejects_a_misspelled_limit() {
    let case = Case::new("works", "max_cost = 1.0");
    let out = case.run();
    assert_eq!(out.status.code(), Some(1));
    assert!(said(&out).contains("max_cost"));
}

#[test]
fn the_starter_spec_is_valid() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("loop.toml");
    let looprun = || Command::new(env!("CARGO_BIN_EXE_looprun"));
    assert!(looprun().arg("init").arg(&file).status().unwrap().success());
    let out = looprun().arg("status").arg(&file).output().unwrap();
    assert!(said(&out).contains("never run"), "{}", said(&out));
    assert!(!looprun().arg("init").arg(&file).status().unwrap().success(), "never overwrites");
}

#[cfg(unix)]
mod signals {
    use std::process::{Child, Command, Stdio};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use super::{Case, said};

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(10), "timed out waiting until {what}");
            sleep(Duration::from_millis(50));
        }
    }

    /// A zombie is already dead, it is only waiting to be collected.
    fn alive(pid: &str) -> bool {
        let out = Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
        let stat = String::from_utf8_lossy(&out.stdout);
        !stat.trim().is_empty() && !stat.trim().starts_with('Z')
    }

    fn send(signal: &str, looprun: &Child) {
        let pid = looprun.id().to_string();
        assert!(Command::new("kill").args([signal, &pid]).status().unwrap().success());
    }

    /// The agent's pid and its child's.
    fn agent_pids(case: &Case) -> Vec<String> {
        wait_for("the agent started", || !case.read("pids.txt").is_empty());
        case.read("pids.txt").split_whitespace().map(String::from).collect()
    }

    fn assert_stops(mut looprun: Child, agent: &[String], code: i32) {
        let mut status = None;
        wait_for("looprun exited", || {
            status = looprun.try_wait().unwrap();
            status.is_some()
        });
        assert_eq!(status.unwrap().code(), Some(code));
        for pid in agent {
            wait_for("the agent was gone", || !alive(pid));
        }
    }

    #[test]
    fn ctrl_c_stops_the_agent_and_still_counts_its_cost() {
        let case = Case::new("slow", "max_cost_usd = 1.0");
        let looprun = case.command().stdout(Stdio::null()).spawn().unwrap();
        let agent = agent_pids(&case);
        assert!(agent.iter().all(|pid| alive(pid)));
        send("-INT", &looprun);
        assert_stops(looprun, &agent, 130);

        let out = case.run();
        assert!(said(&out).contains("budget"), "{}", said(&out));
        assert_eq!(case.state()["spent_usd"], 1.0);
        assert_eq!(case.state()["attempts"], 1);
    }

    /// Stopping the agent must not depend on a program such as `kill` being there.
    #[test]
    fn ctrl_c_stops_the_agent_with_an_empty_path() {
        let case = Case::new("slow", "");
        let looprun = case.command().env("PATH", "").stdout(Stdio::null()).spawn().unwrap();
        let agent = agent_pids(&case);
        send("-INT", &looprun);
        assert_stops(looprun, &agent, 130);
    }

    #[test]
    fn an_ignored_hangup_stays_ignored_and_terminate_stops_the_agent() {
        let case = Case::new("slow", "");
        // What nohup does: ignore the hangup, then become the program.
        let looprun = Command::new("sh")
            .args(["-c", "trap '' HUP; exec \"$0\" run \"$1\""])
            .arg(env!("CARGO_BIN_EXE_looprun"))
            .arg(case.dir.path().join("loop.toml"))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let agent = agent_pids(&case);
        send("-HUP", &looprun);
        sleep(Duration::from_millis(500));
        assert!(agent.iter().all(|pid| alive(pid)), "the hangup was ignored");
        send("-TERM", &looprun);
        assert_stops(looprun, &agent, 143);
    }
}
