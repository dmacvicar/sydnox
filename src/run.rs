// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Runs outside the sandbox: builds the rules and starts fnox.

use crate::launch;
use crate::policy::{self, Extras};
use crate::{git, outside};
use anyhow::{Context, Result, anyhow};
use fnox::commands::Cli;
use fnox::config::Config;
use fnox::sandbox::{SandboxBackend, SandboxPolicy};
use fnox::settings::Settings;
use std::convert::Infallible;
use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// The user's own Syd rules, in the config directory.
const RULES_FILE: &str = "sydnox/rules.syd";

/// Starts `command` behind the fnox proxy, in the sandbox.
pub fn run(globals: &[String], command: &[String]) -> Result<Infallible> {
    let rules = serde_json::to_string(&rules(globals)?)?;
    let sydnox = env::current_exe().context("cannot find sydnox's own path")?;
    let mut fnox = Command::new("fnox");
    fnox.args(globals)
        .args(["proxy", "run", "--no-sandbox", "--"])
        .arg(sydnox)
        .arg(launch::SUBCOMMAND)
        .args(command)
        .env(launch::RULES_ENV, rules);
    if env::var_os("RUST_LOG").is_none() {
        // fnox warns that it is not sandboxing the command. sydnox is.
        fnox.env(
            "RUST_LOG",
            "fnox=info,fnox::commands::proxy=error,fnox_core=info",
        );
    }
    exec(fnox)
}

/// Hands the command line to fnox unchanged.
pub fn fnox(args: &[String]) -> Result<Infallible> {
    let mut fnox = Command::new("fnox");
    fnox.args(args);
    exec(fnox)
}

fn exec(mut command: Command) -> Result<Infallible> {
    // Only returns if it fails.
    let error = command.exec();
    Err(anyhow!(error)).context("cannot start fnox; is it installed and in PATH?")
}

/// The Syd rules for the current directory and fnox configuration.
pub fn rules(globals: &[String]) -> Result<Vec<String>> {
    // fnox parses its own options, so that profiles and config files are
    // chosen exactly as it chooses them.
    let argv: Vec<&OsStr> = globals
        .iter()
        .map(String::as_str)
        .chain(["proxy", "rules"])
        .map(OsStr::new)
        .collect();
    let (cli, layer) = Cli::parse_from_with_settings(&argv)
        .map_err(|error| anyhow!("fnox does not accept these options: {error:?}"))?;
    Settings::set_cli_layer(layer);

    let config = Config::load_smart(&cli.config).context("cannot load the fnox config")?;
    config.validate_profiles(&Config::get_profiles(&cli.profile), None)?;
    let proxy = config
        .proxy
        .as_ref()
        .context("your fnox config has no [proxy] section")?;
    let policy = SandboxPolicy::from_environment(&cli, &config, proxy, SandboxBackend::Bwrap)
        .context("fnox cannot work out the sandbox policy")?;

    let home = PathBuf::from(env::var_os("HOME").context("HOME is not set")?);
    let rules_file = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join(RULES_FILE);
    let mut user_rules = read_rules(&rules_file)?;
    let level = env::var("SYDNOX_LOG").unwrap_or_else(|_| "error".into());
    user_rules.push(format!("log/level:{level}"));

    let extras = Extras {
        allow_read: proxy
            .sandbox_allow_read
            .iter()
            .map(|entry| resolve(entry, &home, &policy.cwd))
            .collect(),
        git: git::discover(&policy.cwd),
        foreign: outside::sockets_and_terminals()?,
        own_files: vec![fs::canonicalize(&rules_file).unwrap_or(rules_file)],
        rules: user_rules,
    };
    policy::build(&policy, &extras)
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

/// One rule per line; empty lines and lines starting with `#` are skipped.
fn read_rules(path: &Path) -> Result<Vec<String>> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", path.display()));
        }
    };
    Ok(content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(String::from)
        .collect())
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

    #[test]
    fn reads_the_rules_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rules.syd");
        assert!(read_rules(&file).unwrap().is_empty());
        fs::write(&file, "# comment\n\n  trace/allow_unsafe_filename:1\n").unwrap();
        assert_eq!(
            read_rules(&file).unwrap(),
            ["trace/allow_unsafe_filename:1"]
        );
    }
}
