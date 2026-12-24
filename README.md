# looprun

[![test](https://github.com/77Rentals/looprun/actions/workflows/test.yml/badge.svg)](https://github.com/77Rentals/looprun/actions/workflows/test.yml)

Runs Claude Code on a task, checks the result with a command you choose, and
repeats until the check passes or a limit is reached. Written in Rust, one
small program, works on Windows, Linux and macOS.

The agent never decides that it is done. Your check does.

An example run. The agent here is a stand-in that the tests use
(`examples/fake_agent.rs`), not Claude, so it made up the dollar amounts. The
folder path is shortened to `...`.

    $ looprun run loop.toml
    loop 'stand-in' in ...
      check: not yet
    attempt 1 of 3 ($0.50 left)
      check: not yet
    attempt 2 of 3 ($0.40 left)
    done: the check passes
    2 attempts, $0.20 spent

## How it works

The check runs before the first attempt, so a finished job costs nothing. Then:

1. Run the agent once, with the last failure in its prompt, and save the cost.
2. Stop if a protected file was changed.
3. Run your check. If it passes, stop.
4. Stop at a limit, a repeated failure or a broken agent. Otherwise go again.

## Try it

Install it from a clone of this repo (Rust 1.89 or newer):

    cargo install --path .

You need to be logged in to Claude Code in the terminal (`claude`, then `/login`).

    looprun run demo/loop.toml

The demo has a small Python file with bugs and tests that fail. The loop may
spend up to $0.50.

The demo needs `python` on your PATH. If yours is called `python3`, change it in
`demo/loop.toml`.

## Your own loop

    looprun init my-loop.toml
    looprun run my-loop.toml
    looprun status my-loop.toml

The starter file explains every setting. The important ones:

| Setting | What it does |
|---|---|
| `check.command` | The finish line. Exit code 0 means done. |
| `protect` | Files the agent may not change. If it does, the loop stops. |
| `agent.tools` | What Claude can use. Fewer tools make every run cheaper. |
| `limits` | Attempts, dollars, minutes, and how often the same failure may repeat. |
| `notify.command` | Any program that can reach you. It gets the message on stdin. |

## When it stops

| Exit code | Meaning |
|---|---|
| 0 | The check passes. |
| 1 | Something is set up wrong. |
| 2 | It stopped and needs you. The message says why. |

A mistyped command or flag also exits with 2. On Linux and macOS, a signal that
stops looprun exits with 129 (hangup), 130 (Ctrl+C) or 143 (terminate).

Running a stopped loop again continues with the same counts. Raise a limit to
give it more room, or add `--reset` to start over. `--reset` also accepts the
current version of the protected files.

State and a log of every finished attempt are in `.looprun/<name>/` in the work
folder.

## Good to know

- Your own plugins, skills, settings and connectors are not loaded, which makes
  runs much cheaper. Set `personal_setup = true` under `[agent]` if a task needs them.
- The cost is what Claude Code reports. If an attempt dies before reporting,
  looprun counts the whole remaining budget as spent. Stopping looprun with
  Ctrl+C stops the agent too, and an attempt cut short that way counts the same.
- On Windows, npm installs programs as `.cmd` files, which need their full name.
  If you installed Claude Code with npm, set `command = ["claude.cmd"]` under
  `[agent]`. In your check, write `npm.cmd`, not `npm`.
- Claude Code can go slightly over the budget it is given.
- `protect` notices changes after an attempt. It does not prevent them, so keep
  your work in git.
- The check runs with your permissions, on code the agent just wrote. Only use
  it in folders you trust.

## Develop

    cargo test
    cargo clippy --all-targets
    cargo install --path .

The tests use a fake agent, so they cost nothing.

Made by [Sebastian Ruiz](https://sebastianruiz.online).
