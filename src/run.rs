// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Runs outside the sandbox: builds the rules, and starts fnox if asked to.

use crate::cli::{self, FnoxRun, Options};
use crate::launch::{self, Plan};
use crate::overview::Overview;
use crate::policy::{self, Extras};
use crate::profiles::{Layer, Store};
use crate::{git, outside};
use anyhow::{Context, Result, anyhow};
use fnox::commands::Cli;
use fnox::config::{Config, ProxyConfig};
use fnox::error::FnoxError;
use fnox::sandbox::{HiddenPath, PolicyInputs, SandboxBackend, SandboxPolicy};
use fnox::settings::Settings;
use std::convert::Infallible;
use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// Starts `command` in the sandbox, or what `fnox proxy run` would start.
pub fn run(options: &Options, command: &[String]) -> Result<Infallible> {
    let fnox = cli::fnox_run(command)?;
    let plan = Plan {
        layers: prepare(options, fnox.as_ref())?.layers,
        proxy: fnox.is_some(),
    };
    // Quiet otherwise: the command may draw on the whole terminal.
    if env::var("SYDNOX_LOG").is_ok_and(|level| level != "error") {
        for file in plan.layers.iter().filter_map(|layer| layer.file.as_ref()) {
            eprintln!("sydnox: using {}", file.display());
        }
    }

    let sydnox = env::current_exe().context("cannot find sydnox's own path")?;
    let (mut start, command) = match &fnox {
        // The environment goes along, with settings such as FNOX_PROFILE.
        Some(fnox) => {
            let mut start = Command::new(&fnox.program);
            start
                .args(&fnox.options)
                .args(["proxy", "run", "--no-sandbox", "--"])
                .arg(sydnox);
            if env::var_os("RUST_LOG").is_none() {
                // fnox warns that it is not sandboxing the command. sydnox is.
                start.env(
                    "RUST_LOG",
                    "fnox=info,fnox::commands::proxy=error,fnox_core=info",
                );
            }
            (start, fnox.command.as_slice())
        }
        None => (Command::new(sydnox), command),
    };
    start
        .arg(launch::SUBCOMMAND)
        .args(command)
        .env(launch::PLAN_ENV, serde_json::to_string(&plan)?);
    // Only returns if it fails.
    let error = start.exec();
    let program = start.get_program().display();
    Err(anyhow!(error)).with_context(|| format!("cannot start {program}; is it installed?"))
}

/// What `sydnox policy` prints.
pub fn describe(options: &Options, fnox: Option<&FnoxRun>) -> Result<String> {
    let sandbox = prepare(options, fnox)?;
    if options.rules {
        return Ok(policy::describe(&sandbox.layers));
    }
    let overview = Overview {
        policy: &sandbox.policy,
        layers: &sandbox.layers,
        home: &sandbox.home,
        proxy: fnox.is_some(),
        builtin: !options.no_builtin_profiles,
    };
    Ok(overview.text())
}

/// The sandbox for the current directory.
struct Sandbox {
    policy: SandboxPolicy,
    home: PathBuf,
    /// All rules, in order.
    layers: Vec<Layer>,
}

fn prepare(options: &Options, fnox: Option<&FnoxRun>) -> Result<Sandbox> {
    // fnox parses its own options, so that profiles and config files are
    // chosen exactly as it chooses them.
    let given = fnox.map(|fnox| fnox.options.as_slice()).unwrap_or_default();
    let argv: Vec<&OsStr> = given
        .iter()
        .map(String::as_str)
        .chain(["proxy", "rules"])
        .map(OsStr::new)
        .collect();
    let (cli, layer) = Cli::parse_from_with_settings(&argv)
        .map_err(|error| anyhow!("fnox does not accept these options: {error:?}"))?;
    Settings::set_cli_layer(layer);

    let config = if options.no_fnox_config {
        Config::new()
    } else {
        load_config(&cli, fnox.is_some())?
    };
    let proxy = config.proxy.clone().unwrap_or_default();
    let build = |proxy: &ProxyConfig| {
        SandboxPolicy::from_environment(&cli, &config, proxy, SandboxBackend::Bwrap)
            .context("fnox cannot work out the sandbox policy")
    };
    let home = PathBuf::from(env::var_os("HOME").context("HOME is not set")?);
    let mut policy = build(&proxy)?;
    if options.no_builtin_profiles {
        show_credentials(&mut policy, &proxy, &home, build)?;
    }

    let extras = Extras {
        allow_read: proxy
            .sandbox_allow_read
            .iter()
            .map(|entry| resolve(entry, &home, &policy.cwd))
            .collect(),
        git: git::discover(&policy.cwd),
        home: (!options.no_builtin_profiles).then(|| home.clone()),
        foreign: outside::sockets_and_terminals()?,
    };

    let store = Store::open()?;
    let user = store.find(&env::current_dir()?)?;
    let files: Vec<PathBuf> = user.iter().filter_map(|layer| layer.file.clone()).collect();
    let mut last = policy::protect(&policy, &extras, &store.paths(), &files)?;
    let level = env::var("SYDNOX_LOG").unwrap_or_else(|_| "error".into());
    last.push(format!("log/level:{level}"));

    let own = |rules| Layer { file: None, rules };
    let mut layers = vec![own(policy::build(&policy, &extras)?)];
    layers.extend(user);
    layers.push(own(last));
    Ok(Sandbox {
        policy,
        home,
        layers,
    })
}

/// The fnox config. Without the proxy it is fine to have none.
fn load_config(cli: &Cli, needed: bool) -> Result<Config> {
    let config = match Config::load_smart(&cli.config) {
        Err(FnoxError::ConfigNotFound { .. }) if !needed => return Ok(Config::new()),
        config => config.context("cannot load the fnox config")?,
    };
    if needed {
        config.validate_profiles(&Config::get_profiles(&cli.profile), None)?;
    }
    Ok(config)
}

/// Takes fnox's list of credential paths out of `policy.hide`, and nothing
/// else. `build` makes fnox's policy from other settings.
pub fn show_credentials(
    policy: &mut SandboxPolicy,
    config: &ProxyConfig,
    home: &Path,
    build: impl Fn(&ProxyConfig) -> Result<SandboxPolicy>,
) -> Result<()> {
    // With nothing else to hide, that list is all there is.
    let only_writable = ProxyConfig {
        sandbox_allow_write: config.sandbox_allow_write.clone(),
        ..ProxyConfig::default()
    };
    let listed: Vec<PathBuf> = SandboxPolicy::build(PolicyInputs {
        cwd: policy.cwd.clone(),
        cwd_writable: true,
        home: home.to_path_buf(),
        account_home: None,
        fnox_dirs: Vec::new(),
        fnox_files: Vec::new(),
        environment: Vec::new(),
        system_paths: Vec::new(),
        config: &only_writable,
    })
    .hide
    .into_iter()
    .map(|hidden| hidden.path)
    .collect();

    // fnox drops a path from the list if its folder is there too, such as a
    // key file in ~/.ssh. It reports those paths as read-only when the folder
    // can be read and written.
    let names: Vec<String> = listed
        .iter()
        .map(|path| policy::text(path).map(String::from))
        .collect::<Result<_>>()?;
    let opened = ProxyConfig {
        sandbox_allow_read: names.clone(),
        sandbox_allow_write: names,
        sandbox_readable: None,
        ..config.clone()
    };
    let resolved = |entries: &[String]| -> Vec<PathBuf> {
        let paths = entries.iter();
        paths
            .map(|entry| resolve(entry, home, &policy.cwd))
            .collect()
    };
    let denied = resolved(&config.sandbox_deny_read);
    let allowed = resolved(&config.sandbox_allow_read);
    let inside = build(&opened)?.read_only.into_iter().filter(|path| {
        let in_listed = |dir: &PathBuf| path != dir && path.starts_with(dir);
        listed.iter().any(in_listed) && !allowed.iter().any(|dir| path.starts_with(dir))
    });

    policy
        .hide
        .retain(|hidden| !listed.contains(&hidden.path) || denied.contains(&hidden.path));
    policy.hide.extend(inside.map(|path| HiddenPath {
        is_dir: path.is_dir(),
        path,
    }));
    Ok(())
}

/// Resolves a path from the config as fnox does.
fn resolve(entry: &str, home: &Path, cwd: &Path) -> PathBuf {
    let path = match entry.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => cwd.join(entry),
    };
    fs::canonicalize(&path).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_paths_as_fnox_does() {
        let (home, cwd) = (Path::new("/no/home"), Path::new("/no/cwd"));
        for (entry, path) in [
            ("~", "/no/home"),
            ("~/x", "/no/home/x"),
            ("x", "/no/cwd/x"),
            ("/x-missing", "/x-missing"),
            ("~x", "/no/cwd/~x"),
        ] {
            assert_eq!(resolve(entry, home, cwd), Path::new(path));
        }
    }
}
