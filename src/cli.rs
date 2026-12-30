// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Works out what a command line asks for.

use anyhow::{Result, bail};
use std::path::Path;

/// What to do with a command line.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Run a command in the sandbox.
    Run(Options, Vec<String>),
    /// `fnox proxy run`, with only the command in the sandbox.
    ///
    /// fnox must stay outside: it needs the secrets and the network, and
    /// whatever it can reach in there, the command can reach too.
    ProxyRun(Options, Vec<String>),
    /// Print the rules.
    Policy(Options),
    Help,
    Version,
}

/// What to leave out of the rules, and how to print them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Ignore what the fnox config says about the sandbox.
    pub no_fnox_config: bool,
    /// Do not hide the usual places for credentials.
    pub no_builtin_profiles: bool,
    /// Print every rule instead of an overview.
    pub rules: bool,
    /// fnox's options, as given. fnox's own parser checks them.
    pub fnox: Vec<String>,
}

/// Like fnox, takes options before, between and after the subcommands.
pub fn parse(args: &[String]) -> Result<Action> {
    let mut given = Vec::new();
    let Some((name, rest)) = next_word(args, &mut given) else {
        return finish(given, |_| Ok(Action::Help));
    };
    match name {
        "help" => Ok(Action::Help),
        "run" => {
            let command = command(rest, &mut given);
            finish(given, |options| {
                if is_fnox_proxy_run(command) {
                    bail!("fnox cannot run in the sandbox; use `sydnox proxy run -- COMMAND`");
                }
                if command.is_empty() {
                    bail!("no command given; try `sydnox run -- bash`");
                }
                Ok(Action::Run(options, command.to_vec()))
            })
        }
        "proxy" => match next_word(rest, &mut given) {
            Some(("run", rest)) => {
                let command = command(rest, &mut given);
                finish(given, |options| {
                    if command.is_empty() {
                        bail!("no command given; try `sydnox proxy run -- bash`");
                    }
                    Ok(Action::ProxyRun(options, command.to_vec()))
                })
            }
            Some((other, _)) => {
                bail!("only `proxy run` is available here; use `fnox proxy {other}`")
            }
            None => finish(given, |_| {
                bail!("`sydnox proxy` needs `run`; try `sydnox proxy run -- bash`")
            }),
        },
        "policy" => {
            let command = command(rest, &mut given);
            finish_policy(given, command)
        }
        _ => bail!("unknown command `{name}`; see `sydnox --help`, or use `fnox {name}`"),
    }
}

fn finish_policy(given: Vec<String>, command: &[String]) -> Result<Action> {
    let rules = given.iter().any(|option| option == "--rules");
    let given = given.into_iter().filter(|it| it != "--rules").collect();
    finish(given, |options| {
        if !command.is_empty() {
            bail!("`sydnox policy` takes no command: the rules are the same for all of them");
        }
        Ok(Action::Policy(Options { rules, ..options }))
    })
}

/// Takes the options in front of the next word, and the word.
fn next_word<'a>(args: &'a [String], given: &mut Vec<String>) -> Option<(&'a str, &'a [String])> {
    let (options, rest) = args.split_at(leading_options(args));
    given.extend_from_slice(options);
    let (word, rest) = rest.split_first()?;
    Some((word, rest))
}

/// Takes the options in front of the command, and returns the command.
fn command<'a>(args: &'a [String], given: &mut Vec<String>) -> &'a [String] {
    let (options, command) = args.split_at(leading_options(args));
    given.extend_from_slice(options);
    match command.split_first() {
        Some((first, after)) if first == "--" => after,
        _ => command,
    }
}

/// Sorts the options into sydnox's and fnox's, then makes the action.
fn finish(given: Vec<String>, action: impl FnOnce(Options) -> Result<Action>) -> Result<Action> {
    let mut options = Options::default();
    let mut given = given.into_iter();
    while let Some(option) = given.next() {
        match option.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--no-fnox-config" => options.no_fnox_config = true,
            "--no-builtin-profiles" => options.no_builtin_profiles = true,
            "--rules" => bail!("--rules is for `sydnox policy`"),
            // sydnox always passes this itself.
            "--no-sandbox" => {}
            name if name == "--sandbox" || name.starts_with("--sandbox-backend") => bail!(
                "{name} asks for fnox's own sandbox, which cannot be combined with sydnox's; \
                 leave it out, or use `fnox proxy run`"
            ),
            name => {
                let value = FNOX_OPTIONS_WITH_VALUE.contains(&name);
                options.fnox.push(option);
                if value {
                    options.fnox.extend(given.next());
                }
            }
        }
    }
    action(options)
}

/// Whether a command starts fnox's proxy. It would fail in the sandbox, where
/// fnox cannot read its config.
fn is_fnox_proxy_run(command: &[String]) -> bool {
    let Some((program, args)) = command.split_first() else {
        return false;
    };
    let mut ignored = Vec::new();
    Path::new(program).file_name() == Some("fnox".as_ref())
        && next_word(args, &mut ignored)
            .filter(|(word, _)| *word == "proxy")
            .and_then(|(_, rest)| next_word(rest, &mut ignored))
            .is_some_and(|(word, _)| word == "run")
}

/// fnox's options that take a value.
const FNOX_OPTIONS_WITH_VALUE: &[&str] = &[
    "-c",
    "--config",
    "-P",
    "--profile",
    "--age-key-file",
    "--if-missing",
    "--write-profile",
];

/// The number of leading arguments that are options (and their values).
fn leading_options(args: &[String]) -> usize {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if arg == "--" || !arg.starts_with('-') || arg == "-" {
            break;
        }
        index += if FNOX_OPTIONS_WITH_VALUE.contains(&arg.as_str()) {
            2
        } else {
            1
        };
    }
    index.min(args.len())
}

pub const HELP: &str = "\
sydnox: run a command in a Syd sandbox, with or without the fnox credential proxy

Usage:
  sydnox [OPTIONS] proxy run [--] COMMAND [ARGS]...
  sydnox [OPTIONS] run [--] COMMAND [ARGS]...
  sydnox [OPTIONS] policy [--rules]

  proxy run   Like `fnox proxy run`, with COMMAND in sydnox's sandbox. fnox runs
              outside it. COMMAND can reach fnox's proxy, and no other network.
  run         Run COMMAND in the sandbox without fnox. It has no network.
  policy      Print what a command in the current directory could do, and which
              sydnox.syd-3 files are used.

For everything else, such as `get` and `set`, use fnox itself.

Options:
  --no-fnox-config        Ignore the sandbox_* settings in the fnox config, and do
                          not hide the key files it names. fnox still reads it.
  --no-builtin-profiles   Do not hide the usual places for credentials and history,
                          such as ~/.ssh and ~/.bash_history. Still protected: fnox's own files,
                          /run, Git hooks and config, and mise config.
  --rules                 For `policy`: print every Syd rule, in order.
  -h, --help              Print this help.
  -V, --version           Print sydnox's version.

fnox's global options work too, such as `-P work`. See `fnox --help`.

Rules, where the last one that matches wins:
  1. sydnox's own, with the sandbox_* settings from [proxy] in the fnox config
  2. ~/.config/sydnox/sydnox.syd-3
  3. sydnox.syd-3 in each folder, from / down to the current one
  4. what a command could escape with: sydnox.syd-3, Git hooks and config, mise
     config and fnox*.toml stay protected

Environment:
  SYDNOX_LOG   Syd's log level (default: error). `warn` shows what was denied,
               and which sydnox.syd-3 files are used.
";

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    fn fnox(options: &str) -> Options {
        Options {
            fnox: args(options),
            ..Options::default()
        }
    }

    #[test]
    fn finds_the_command() {
        for line in ["run -- make -j", "run make -j"] {
            let expected = Action::Run(Options::default(), args("make -j"));
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
        for line in [
            "proxy run -- claude -c",
            "proxy run claude -c",
            "proxy run --no-sandbox -- claude -c",
        ] {
            let expected = Action::ProxyRun(Options::default(), args("claude -c"));
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
        for line in ["run", "run --", "proxy", "proxy run", "proxy run --"] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }

    #[test]
    fn policy_takes_no_command() {
        let expected = Action::Policy(Options::default());
        assert_eq!(parse(&args("policy")).unwrap(), expected);
        let options = Options {
            rules: true,
            ..fnox("-P vibe")
        };
        let expected = Action::Policy(options);
        assert_eq!(parse(&args("-P vibe policy --rules")).unwrap(), expected);
        assert!(parse(&args("policy -- pi")).is_err());
        assert!(parse(&args("run --rules -- pi")).is_err());
        assert!(parse(&args("proxy run --rules -- pi")).is_err());
    }

    #[test]
    fn takes_options_wherever_fnox_does() {
        for line in [
            "-P vibe proxy run -- pi",
            "proxy -P vibe run -- pi",
            "proxy run -P vibe -- pi",
        ] {
            let expected = Action::ProxyRun(fnox("-P vibe"), args("pi"));
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
        // A value that looks like a command or an option is still a value.
        for value in ["proxy", "--help"] {
            let options = format!("-P {value}");
            let expected = Action::ProxyRun(fnox(&options), args("pi"));
            let line = format!("{options} proxy run pi");
            assert_eq!(parse(&args(&line)).unwrap(), expected, "{line}");
        }
        for line in [
            "--no-fnox-config run --no-builtin-profiles pi --no-fnox-config",
            "run --no-fnox-config --no-builtin-profiles pi --no-fnox-config",
        ] {
            let options = Options {
                no_fnox_config: true,
                no_builtin_profiles: true,
                ..Options::default()
            };
            let expected = Action::Run(options, args("pi --no-fnox-config"));
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
    }

    #[test]
    fn options_of_the_command_are_left_alone() {
        for line in ["proxy run -- pi --sandbox -h", "proxy run pi --sandbox -h"] {
            let expected = Action::ProxyRun(Options::default(), args("pi --sandbox -h"));
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
    }

    #[test]
    fn prints_help_and_version() {
        for line in [
            "",
            "help",
            "--help",
            "run --help",
            "proxy -h",
            "proxy run -h",
        ] {
            assert_eq!(parse(&args(line)).unwrap(), Action::Help, "{line}");
        }
        assert_eq!(parse(&args("--version")).unwrap(), Action::Version);
    }

    #[test]
    fn points_to_fnox_for_its_other_commands() {
        for (line, hint) in [
            ("get FOO", "`fnox get`"),
            ("exec -- pi", "`fnox exec`"),
            ("proxy rules", "`fnox proxy rules`"),
            ("-P vibe proxy ssh host", "`fnox proxy ssh`"),
        ] {
            let error = parse(&args(line)).unwrap_err().to_string();
            assert!(error.contains(hint), "{line}: {error}");
        }
    }

    #[test]
    fn refuses_fnox_in_the_sandbox() {
        for line in [
            "run -- fnox proxy run -- pi",
            "run -- /usr/bin/fnox -P vibe proxy run -- pi",
        ] {
            let error = parse(&args(line)).unwrap_err().to_string();
            assert!(error.contains("sydnox proxy run"), "{line}: {error}");
        }
        for line in ["run -- fnox --version", "run -- myfnox proxy run -- pi"] {
            assert!(parse(&args(line)).is_ok(), "{line}");
        }
    }

    #[test]
    fn refuses_fnox_with_its_own_sandbox() {
        for line in [
            "proxy run --sandbox -- pi",
            "proxy run --sandbox-backend landlock -- pi",
            "proxy run --sandbox-backend=bwrap -- pi",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }
}
