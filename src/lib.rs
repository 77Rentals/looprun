//! looprun: run an AI agent until a check you trust says the work is done.
//!
//! To learn the code, read the files in this order:
//! spec (what you ask for), engine (the loop), agent and process (running
//! things), guard (files the agent may not touch), state (memory on disk).

pub mod agent;
pub mod engine;
pub mod guard;
pub mod process;
pub mod spec;
pub mod state;
