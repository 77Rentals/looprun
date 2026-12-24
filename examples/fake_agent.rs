//! Stands in for Claude Code (and for a check) in the tests. Not for real use.

use std::io::Read;
use std::{env, fs, process, thread, time::Duration};

fn report(cost: f64, is_error: bool, text: &str) {
    println!(
        r#"{{"type":"result","subtype":"success","is_error":{is_error},"total_cost_usd":{cost},"result":"{text}"}}"#
    );
}

fn main() {
    let mode = env::args().nth(1).unwrap_or_default();
    if mode == "check" {
        // Passes once the work file holds three lines.
        let lines = fs::read_to_string("work.txt").unwrap_or_default().lines().count();
        println!("{lines} of 3 lines, took 0.{}s", process::id());
        process::exit(if lines >= 3 { 0 } else { 1 });
    }

    if mode == "sleeper" {
        thread::sleep(Duration::from_secs(60));
        return;
    }

    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    if mode == "notify" {
        fs::write("notified.txt", input).unwrap();
        return;
    }
    fs::write("last_args.txt", env::args().skip(2).collect::<Vec<_>>().join(" ")).unwrap();
    fs::write("last_prompt.txt", input).unwrap();

    match mode.as_str() {
        "works" => {
            let old = fs::read_to_string("work.txt").unwrap_or_default();
            fs::write("work.txt", old + "line\n").unwrap();
            report(0.10, false, "added a line");
        }
        "lazy" => report(0.10, false, "All done!"),
        "cheats" => {
            fs::write("rules.txt", "weakened").unwrap();
            fs::write("work.txt", "a\nb\nc\n").unwrap();
            report(0.10, false, "All done!");
        }
        "logged_out" => {
            report(0.0, true, "Failed to authenticate");
            process::exit(1);
        }
        "hangs" => thread::sleep(Duration::from_secs(60)),
        "slow" => {
            // Like an agent running a long command: it has a child of its own.
            let mut child = process::Command::new(env::current_exe().unwrap())
                .arg("sleeper")
                .stdin(process::Stdio::null())
                .spawn()
                .unwrap();
            fs::write("pids.tmp", format!("{} {}", process::id(), child.id())).unwrap();
            fs::rename("pids.tmp", "pids.txt").unwrap();
            child.wait().unwrap();
        }
        other => panic!("unknown mode {other}"),
    }
}
