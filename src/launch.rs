// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only
//
// The start-up order follows Syd's own src/syd.rs (version 3.60.0),
// Copyright (c) 2023-2026 Ali Polatel <alip@chesswob.org>, GPL-3.0.
// Compare the two whenever Syd is updated.

//! Runs inside `fnox proxy run`: turns this process into Syd and starts the
//! command under it.
//!
//! This is a hidden subcommand. The rules were built before fnox started and
//! arrive in the environment; only the proxy's address and CA file, which fnox
//! picks at start, are added here.

use crate::policy;
use crate::profiles::{DIR_VAR, Layer};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::env;
use std::ffi::OsString;
use std::path::Path;
use syd::IgnoreSignalOpts;
use syd::compat::{set_name, set_no_new_privs};
use syd::config::UNSAFE_CAPS;
use syd::confine::safe_drop_cap;
use syd::hook::Supervisor;
use syd::sandbox::{LockState, Sandbox};
use syd::syslog::LogLevel;

/// The name of the hidden subcommand.
pub const SUBCOMMAND: &str = "__launch";

/// Carries the plan, as JSON, from `run` to `launch`.
pub const PLAN_ENV: &str = "SYDNOX_RULES";

/// What `launch` needs to know.
#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub layers: Vec<Layer>,
    /// Whether the command may connect to the fnox proxy that started us.
    pub proxy: bool,
}

/// Syd's exit code when it cannot run the command.
const FAILED: i32 = 127;

/// Replaces this process with Syd running `command`. Only returns on failure,
/// before the command has started.
pub fn launch(command: Vec<OsString>) -> Result<()> {
    set_no_new_privs().context("cannot set no_new_privs")?;
    for cap in UNSAFE_CAPS {
        safe_drop_cap(*cap).context("cannot drop capabilities")?;
    }
    // Syd reads its own settings from SYD_*. Whoever started us may be a
    // sandboxed command, and some of these turn protections off.
    for (name, _) in env::vars_os() {
        if name.to_string_lossy().starts_with("SYD_") {
            // SAFETY: nothing has started a thread yet.
            unsafe { env::remove_var(name) };
        }
    }
    syd::log::log_init(LogLevel::Warn, Some(libc::STDERR_FILENO))
        .context("cannot start logging")?;
    let _ = set_name(c"sydnox");
    Sandbox::clear_env();

    // Continue from a sealed copy in memory, so that the command cannot
    // change this program through /proc. Starts over from the top.
    syd::seal::ensure_sealed().context("cannot re-execute from a sealed copy")?;

    let plan = env::var(PLAN_ENV).with_context(|| {
        format!("{SUBCOMMAND} is internal; use `sydnox run` or `sydnox proxy run`")
    })?;
    let mut plan: Plan = serde_json::from_str(&plan).context("cannot read the rules")?;
    if plan.proxy {
        plan.layers.push(Layer {
            file: None,
            rules: proxy_rules(|name| env::var(name).ok())?,
        });
    }

    let mut sandbox = Sandbox::default();
    for layer in &plan.layers {
        apply_layer(&mut sandbox, layer)?;
    }
    // Whatever the files say, the command cannot change the rules.
    sandbox
        .lock(LockState::Set)
        .context("cannot lock the sandbox")?;

    // fnox only removes these for its own sandbox.
    // SAFETY: nothing has started a thread yet.
    unsafe {
        env::remove_var(PLAN_ENV);
        for name in fnox::sandbox::UNSET_ENV {
            env::remove_var(name);
        }
    }

    let mut signals = IgnoreSignalOpts::Fsize | IgnoreSignalOpts::NoAlarm;
    if sandbox.options.allow_unsafe_prlimit() {
        signals.insert(IgnoreSignalOpts::NoCore);
    }
    syd::ignore_signals(signals).context("cannot set up signals")?;

    let mut command = command.into_iter();
    let program = command.next().context("no command given")?;
    let code = match Supervisor::run(sandbox, &program, command.collect(), None) {
        Ok(code) => i32::from(code),
        Err(error) => {
            eprintln!(
                "sydnox: cannot run {}: {error}",
                Path::new(&program).display()
            );
            error
                .errno()
                .and_then(|errno| u8::try_from(errno as i32).ok())
                .map_or(FAILED, i32::from)
        }
    };
    syd::cookie::safe_exit_group(code)
}

/// Applies the rules from one place, with ${SYDNOX_DIR} as their folder.
pub fn apply_layer(sandbox: &mut Sandbox, layer: &Layer) -> Result<()> {
    let Some(file) = &layer.file else {
        return apply(sandbox, &layer.rules);
    };
    // SAFETY: nothing has started a thread yet.
    unsafe { env::set_var(DIR_VAR, file.parent().unwrap_or(file)) };
    let result = apply(sandbox, &layer.rules);
    // SAFETY: as above.
    unsafe { env::remove_var(DIR_VAR) };
    result.with_context(|| format!("cannot use {}", file.display()))?;
    if sandbox.is_locked() {
        bail!(
            "{} locks the sandbox; remove that line, sydnox does it at the end",
            file.display()
        );
    }
    Ok(())
}

/// Feeds the rules to Syd, which rejects any it does not understand.
pub fn apply(sandbox: &mut Sandbox, rules: &[String]) -> Result<()> {
    for rule in rules.iter().filter(|rule| !rule.starts_with('#')) {
        sandbox
            .config(rule)
            .map_err(|errno| anyhow!("Syd rejected the rule `{rule}`: {errno}"))?;
    }
    Ok(())
}

/// Opens the proxy's port, and keeps the command from replacing the CA file.
fn proxy_rules(var: impl Fn(&str) -> Option<String>) -> Result<Vec<String>> {
    let url = var("HTTPS_PROXY").context("fnox did not set HTTPS_PROXY")?;
    let port = proxy_port(&url)?;
    let mut rules = vec![format!("allow/cnet+tcp!127.0.0.1!{port}")];
    if let Some(ca) = var("SSL_CERT_FILE") {
        let ca = std::fs::canonicalize(&ca).with_context(|| format!("cannot find {ca}"))?;
        rules.extend(policy::read_only_file(&ca)?);
    }
    Ok(rules)
}

/// The port in `http://user:password@127.0.0.1:port`.
fn proxy_port(url: &str) -> Result<u16> {
    let host = url
        .strip_prefix("http://")
        .and_then(|rest| rest.split('/').next())
        .map(|authority| authority.rsplit('@').next().unwrap_or(authority));
    match host.and_then(|host| host.split_once(':')) {
        Some(("127.0.0.1", port)) => port.parse().context("the proxy's port is not a number"),
        // Not printing the URL: it can hold the proxy's password.
        _ => bail!("fnox's proxy is not at http://127.0.0.1:PORT; is this version supported?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_proxy_port() {
        for url in [
            "http://127.0.0.1:4321",
            "http://127.0.0.1:4321/",
            "http://user:p%40ss@127.0.0.1:4321/",
        ] {
            assert_eq!(proxy_port(url).unwrap(), 4321, "{url}");
        }
        for url in [
            "http://10.0.0.1:4321",
            "http://127.0.0.1@evil.example:80",
            "http://127.0.0.1",
            "127.0.0.1:4321",
            "",
        ] {
            assert!(proxy_port(url).is_err(), "{url}");
        }
    }

    #[test]
    fn needs_a_proxy() {
        assert!(proxy_rules(|_| None).is_err());
    }
}
