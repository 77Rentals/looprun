# looprun

Runs Claude Code on a task, checks the result with a command you choose, and
repeats until the check passes or a limit is reached. Written in Rust, one
small program, works on Windows, Linux and macOS.

The agent never decides that it is done. Your check does.

## Try it

You need to be logged in to Claude Code in the terminal (`claude`, then `/login`).

    looprun run demo/loop.toml

The demo has a small Python file with bugs and tests that fail. The loop may
spend up to $0.50.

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

Running it again continues with the same counts. Raise a limit to give it more
room, or add `--reset` to start over. `--reset` also accepts the current
version of the protected files.

State and a log of every attempt are in `.looprun/<name>/` in the work folder.

## Good to know

- Your own plugins, skills, settings and connectors are not loaded, which makes
  runs much cheaper. Set `personal_setup = true` under `[agent]` if a task needs them.
- The cost is what Claude Code reports. If an attempt dies before reporting,
  looprun counts the whole remaining budget as spent.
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
