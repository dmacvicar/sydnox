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
    /// Print the rules `Run` would use. The command may be empty.
    Policy(Options, Vec<String>),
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
}

/// `fnox [options] proxy run [options] -- command`.
///
/// fnox must stay outside the sandbox: it needs the secrets and the network,
/// and whatever it can reach in there, the command can reach too.
#[derive(Debug, PartialEq, Eq)]
pub struct FnoxRun {
    /// `fnox`, as given.
    pub program: String,
    /// fnox's options, as given.
    pub options: Vec<String>,
    pub command: Vec<String>,
}

pub fn parse(args: &[String]) -> Result<Action> {
    let Some((name, rest)) = args.split_first() else {
        return Ok(Action::Help);
    };
    match name.as_str() {
        "help" | "-h" | "--help" => Ok(Action::Help),
        "-V" | "--version" => Ok(Action::Version),
        "run" | "policy" => {
            let Some((options, command)) = parse_options(rest)? else {
                return Ok(Action::Help);
            };
            if name == "policy" {
                return Ok(Action::Policy(options, command));
            }
            if options.rules {
                bail!("--rules is for `sydnox policy`");
            }
            if command.is_empty() {
                bail!("no command given; try `sydnox run -- bash`");
            }
            Ok(Action::Run(options, command))
        }
        _ => bail!("unknown command `{name}`; see `sydnox --help`"),
    }
}

/// Splits sydnox's options from the command. None if they ask for help.
fn parse_options(args: &[String]) -> Result<Option<(Options, Vec<String>)>> {
    let mut options = Options::default();
    let mut args = args.iter();
    let command = loop {
        let rest = args.as_slice();
        match args.next().map(String::as_str) {
            Some("--no-fnox-config") => options.no_fnox_config = true,
            Some("--no-builtin-profiles") => options.no_builtin_profiles = true,
            Some("--rules") => options.rules = true,
            Some("-h" | "--help") => return Ok(None),
            Some("--") => break args.as_slice(),
            Some(option) if option.starts_with('-') => {
                bail!("unknown option `{option}`; see `sydnox --help`")
            }
            _ => break rest,
        }
    };
    Ok(Some((options, command.to_vec())))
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

/// The number of leading arguments that are fnox's options (and their values).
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

/// Recognises `fnox proxy run`. None for any other command.
pub fn fnox_run(command: &[String]) -> Result<Option<FnoxRun>> {
    let Some((program, args)) = command.split_first() else {
        return Ok(None);
    };
    if Path::new(program).file_name() != Some("fnox".as_ref()) {
        return Ok(None);
    }
    let mut given = Vec::new();
    let mut rest = args;
    for name in ["proxy", "run"] {
        let (options, after) = rest.split_at(leading_options(rest));
        given.extend_from_slice(options);
        match after.split_first() {
            Some((first, after)) if first == name => rest = after,
            _ => return Ok(None),
        }
    }
    let (options, command) = rest.split_at(leading_options(rest));
    given.extend_from_slice(options);
    if given.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(None);
    }
    for option in &given {
        if option == "--sandbox" || option.starts_with("--sandbox-backend") {
            bail!(
                "{option} asks for fnox's own sandbox, which cannot be combined with sydnox's; \
                 leave out one of them"
            );
        }
    }
    // sydnox always passes this itself.
    given.retain(|option| option != "--no-sandbox");
    let command = match command.split_first() {
        Some((first, after)) if first == "--" => after,
        _ => command,
    };
    if command.is_empty() {
        bail!("no command given; try `sydnox run -- fnox proxy run -- bash`");
    }
    Ok(Some(FnoxRun {
        program: program.clone(),
        options: given,
        command: command.to_vec(),
    }))
}

pub const HELP: &str = "\
sydnox: run a command in a Syd sandbox, with or without the fnox credential proxy

Usage:
  sydnox run [OPTIONS] [--] COMMAND [ARGS]...
  sydnox run [OPTIONS] [--] fnox [FNOX OPTIONS] proxy run [--] COMMAND [ARGS]...
  sydnox policy [OPTIONS] [[--] COMMAND [ARGS]...]

  run      Run COMMAND in the sandbox. It has no network. With `fnox proxy run`,
           fnox runs outside the sandbox, and COMMAND inside can reach its proxy.
  policy   Print what a command in the current directory could do, and which
           sydnox.syd-3 files are used. Give the same command as for `run`.

Options:
  --no-fnox-config        Ignore the sandbox_* settings in the fnox config, and do
                          not hide the key files it names. fnox still reads it.
  --no-builtin-profiles   Do not hide the usual places for credentials and history,
                          such as ~/.ssh and ~/.bash_history. Still protected: fnox's own files,
                          /run, Git hooks and config, and mise config.
  --rules                 For `policy`: print every Syd rule, in order.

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

    fn fnox(line: &str) -> (String, String) {
        let run = fnox_run(&args(line)).unwrap().expect(line);
        assert!(run.program.ends_with("fnox"));
        (run.options.join(" "), run.command.join(" "))
    }

    #[test]
    fn finds_the_command() {
        for line in ["run -- make -j", "run make -j"] {
            let expected = Action::Run(Options::default(), args("make -j"));
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
        let expected = Action::Policy(Options::default(), Vec::new());
        assert_eq!(parse(&args("policy")).unwrap(), expected);
        assert!(parse(&args("run")).is_err());
        assert!(parse(&args("run --")).is_err());
        let options = Options {
            rules: true,
            ..Options::default()
        };
        let expected = Action::Policy(options, args("pi"));
        assert_eq!(parse(&args("policy --rules -- pi")).unwrap(), expected);
        assert!(parse(&args("run --rules -- pi")).is_err());
    }

    #[test]
    fn options_come_before_the_command() {
        let line = "run --no-fnox-config --no-builtin-profiles pi --no-fnox-config";
        let options = Options {
            no_fnox_config: true,
            no_builtin_profiles: true,
            rules: false,
        };
        let expected = Action::Run(options, args("pi --no-fnox-config"));
        assert_eq!(parse(&args(line)).unwrap(), expected);
        assert_eq!(parse(&args("run --help")).unwrap(), Action::Help);
        assert!(parse(&args("run --no-fnox-confg -- pi")).is_err());
    }

    #[test]
    fn other_commands_are_errors() {
        for line in ["proxy run -- pi", "get FOO", "-P x run -- pi"] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }

    #[test]
    fn finds_the_command_behind_fnox() {
        for line in [
            "fnox proxy run -- claude -c",
            "fnox proxy run claude -c",
            "/usr/bin/fnox proxy run -- claude -c",
            "fnox proxy run --no-sandbox -- claude -c",
        ] {
            assert_eq!(fnox(line), (String::new(), "claude -c".into()), "{line}");
        }
    }

    #[test]
    fn keeps_fnox_options_wherever_fnox_takes_them() {
        for line in [
            "fnox -P vibe proxy run -- pi",
            "fnox proxy -P vibe run -- pi",
            "fnox proxy run -P vibe -- pi",
        ] {
            assert_eq!(fnox(line), ("-P vibe".into(), "pi".into()), "{line}");
        }
        // A value that looks like a command is still a value.
        assert_eq!(fnox("fnox -P proxy proxy run pi").0, "-P proxy");
    }

    #[test]
    fn options_of_the_command_are_not_fnox_options() {
        assert_eq!(fnox("fnox proxy run -- pi --sandbox").1, "pi --sandbox");
        assert_eq!(fnox("fnox proxy run pi --sandbox").1, "pi --sandbox");
    }

    #[test]
    fn other_programs_stay_in_the_sandbox() {
        for line in [
            "make",
            "fnox",
            "fnox get FOO",
            "fnox proxy rules",
            "fnox proxy run --help",
            "myfnox proxy run -- pi",
            "sh -c fnox proxy run",
        ] {
            assert_eq!(fnox_run(&args(line)).unwrap(), None, "{line}");
        }
    }

    #[test]
    fn refuses_fnox_with_its_own_sandbox_or_no_command() {
        for line in [
            "fnox proxy run --sandbox -- pi",
            "fnox proxy run --sandbox-backend landlock -- pi",
            "fnox proxy run --sandbox-backend=bwrap -- pi",
            "fnox proxy run",
            "fnox proxy run --",
        ] {
            assert!(fnox_run(&args(line)).is_err(), "{line}");
        }
    }
}
