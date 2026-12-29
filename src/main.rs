// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Runs commands behind the fnox credential proxy in a Syd sandbox.
//!
//! `sydnox proxy run -- claude` starts three things, each from the one before:
//!
//! 1. sydnox reads the fnox config and builds the sandbox rules (`run`).
//! 2. `fnox proxy run --no-sandbox` starts the proxy, outside the sandbox.
//! 3. sydnox again, which becomes Syd and runs the command (`launch`).

#[cfg(not(target_os = "linux"))]
compile_error!("sydnox needs Linux: Syd is built on seccomp and Landlock");

mod cli;
mod git;
mod launch;
mod outside;
mod policy;
mod run;

use anyhow::{Context, Result};
use cli::Action;
use std::env;
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

#[cfg(target_arch = "x86_64")]
#[global_allocator]
static ALLOCATOR: hardened_malloc::HardenedMalloc = hardened_malloc::HardenedMalloc;

fn main() -> ExitCode {
    match start(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sydnox: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn start(args: Vec<OsString>) -> Result<()> {
    if args.first().is_some_and(|arg| arg == launch::SUBCOMMAND) {
        return launch::launch(args.into_iter().skip(1).collect());
    }
    let args = args
        .into_iter()
        .map(|arg| arg.into_string().ok())
        .collect::<Option<Vec<_>>>()
        .context("arguments must be valid UTF-8")?;
    let output = match cli::parse(&args)? {
        Action::Run { globals, command } => match run::run(&globals, &command)? {},
        Action::Fnox(args) => match run::fnox(&args)? {},
        Action::Policy { globals } => policy::describe(&run::rules(&globals)?),
        Action::Help => cli::HELP.to_string(),
        Action::Version => format!("sydnox {}\n", env!("CARGO_PKG_VERSION")),
    };
    // Unlike `print!`, no panic when the reader closes the pipe early.
    let _ = std::io::stdout().write_all(output.as_bytes());
    Ok(())
}
