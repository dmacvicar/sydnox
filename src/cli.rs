// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Works out what a command line asks for.
//!
//! sydnox takes fnox's own arguments. It only needs to recognise
//! `proxy run` and split off the command to sandbox; fnox parses the rest.

use anyhow::{Result, bail};

/// What to do with a command line.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// `fnox [globals] proxy run -- command`, sandboxed by sydnox.
    Run {
        /// fnox's global options, as given.
        globals: Vec<String>,
        command: Vec<String>,
    },
    /// Print the rules `Run` would use.
    Policy {
        globals: Vec<String>,
    },
    /// Anything else goes to fnox unchanged.
    Fnox(Vec<String>),
    Help,
    Version,
}

/// fnox's global options that take a value.
const GLOBALS_WITH_VALUE: &[&str] = &[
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
        index += if GLOBALS_WITH_VALUE.contains(&arg.as_str()) {
            2
        } else {
            1
        };
    }
    index.min(args.len())
}

pub fn parse(args: &[String]) -> Result<Action> {
    // `sydnox fnox proxy run ...` is the same as `sydnox proxy run ...`.
    let args = match args.first().map(String::as_str) {
        Some("fnox") => &args[1..],
        None | Some("help" | "-h" | "--help") => return Ok(Action::Help),
        Some("-V" | "--version") => return Ok(Action::Version),
        _ => args,
    };

    let split = leading_options(args);
    let (globals, rest) = args.split_at(split);
    match rest.first().map(String::as_str) {
        Some("policy") => {
            if rest.len() > 1 {
                bail!("`sydnox policy` takes no arguments; put fnox options before `policy`");
            }
            Ok(Action::Policy {
                globals: globals.to_vec(),
            })
        }
        Some("proxy") => parse_proxy(args, globals, &rest[1..]),
        _ => Ok(Action::Fnox(args.to_vec())),
    }
}

fn parse_proxy(args: &[String], globals: &[String], rest: &[String]) -> Result<Action> {
    let split = leading_options(rest);
    if rest.get(split).map(String::as_str) != Some("run") {
        return Ok(Action::Fnox(args.to_vec()));
    }
    let mut globals = globals.to_vec();
    globals.extend_from_slice(&rest[..split]);

    let rest = &rest[split + 1..];
    let split = leading_options(rest);
    let (options, command) = rest.split_at(split);
    if options.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(Action::Fnox(args.to_vec()));
    }
    for option in options {
        match option.as_str() {
            // sydnox always passes this itself.
            "--no-sandbox" => {}
            option if option == "--sandbox" || option.starts_with("--sandbox-backend") => {
                bail!(
                    "{option} asks for fnox's own sandbox, which cannot be combined with \
                     sydnox's; run fnox directly to use it"
                )
            }
            _ => globals.push(option.to_string()),
        }
    }
    let command = match command.first().map(String::as_str) {
        Some("--") => &command[1..],
        _ => command,
    };
    if command.is_empty() {
        bail!("no command given; try `sydnox proxy run -- bash`");
    }
    Ok(Action::Run {
        globals,
        command: command.to_vec(),
    })
}

pub const HELP: &str = "\
sydnox: run a command behind the fnox credential proxy, sandboxed by Syd

Usage:
  sydnox [FNOX OPTIONS] proxy run [--] COMMAND [ARGS]...
  sydnox [FNOX OPTIONS] policy
  sydnox FNOX COMMAND...

  proxy run   Start the fnox proxy and run COMMAND in the Syd sandbox
  policy      Print the sandbox rules for the current directory and exit

Any other command is passed to fnox and is NOT sandboxed by sydnox.
A leading `fnox` is ignored: `sydnox fnox proxy run -- claude` also works.

Settings come from [proxy] in your fnox config, as for fnox's own sandbox.
Extra Syd rules are read from ~/.config/sydnox/rules.syd, if it exists.

Environment:
  SYDNOX_LOG   Syd's log level (default: error; `warn` shows what was denied)
";

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    fn run(line: &str) -> (String, String) {
        match parse(&args(line)).unwrap() {
            Action::Run { globals, command } => (globals.join(" "), command.join(" ")),
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn finds_the_command() {
        for line in [
            "proxy run -- claude -c",
            "proxy run claude -c",
            "fnox proxy run -- claude -c",
            "proxy run --no-sandbox -- claude -c",
        ] {
            assert_eq!(run(line), (String::new(), "claude -c".into()), "{line}");
        }
    }

    #[test]
    fn keeps_global_options_wherever_fnox_takes_them() {
        for line in [
            "-P vibe proxy run -- pi",
            "proxy -P vibe run -- pi",
            "proxy run -P vibe -- pi",
        ] {
            assert_eq!(run(line), ("-P vibe".into(), "pi".into()), "{line}");
        }
        // A value that looks like a command is still a value.
        assert_eq!(run("-P proxy proxy run pi").0, "-P proxy");
    }

    #[test]
    fn options_of_the_command_are_not_ours() {
        assert_eq!(run("proxy run -- pi --sandbox").1, "pi --sandbox");
        assert_eq!(run("proxy run pi --sandbox").1, "pi --sandbox");
    }

    #[test]
    fn refuses_the_native_sandbox() {
        for line in [
            "proxy run --sandbox -- pi",
            "proxy run --sandbox-backend landlock -- pi",
            "proxy run --sandbox-backend=bwrap -- pi",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }

    #[test]
    fn refuses_an_empty_command() {
        assert!(parse(&args("proxy run")).is_err());
        assert!(parse(&args("proxy run --")).is_err());
    }

    #[test]
    fn everything_else_goes_to_fnox() {
        for line in ["get FOO", "proxy rules", "exec -- env", "-P x list"] {
            assert_eq!(parse(&args(line)).unwrap(), Action::Fnox(args(line)));
        }
        assert_eq!(
            parse(&args("fnox get FOO")).unwrap(),
            Action::Fnox(args("get FOO"))
        );
    }
}
