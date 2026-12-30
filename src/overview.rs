// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! What `sydnox policy` prints: what the command can do, in a page.
//!
//! It is made from the same policy as the rules, but it is not the rules.
//! `sydnox policy --rules` prints those.

use crate::policy::{HIDDEN, TEMP};
use crate::profiles::{self, Layer};
use fnox::sandbox::SandboxPolicy;
use std::path::{Path, PathBuf};

/// Where text starts, after the headings.
const INDENT: usize = 11;
const WIDTH: usize = 80;

/// What an overview is made from.
pub struct Overview<'a> {
    pub policy: &'a SandboxPolicy,
    pub layers: &'a [Layer],
    pub home: &'a Path,
    /// Whether the command runs behind the fnox proxy.
    pub proxy: bool,
    /// Whether [`HIDDEN`] is hidden.
    pub builtin: bool,
}

impl Overview<'_> {
    pub fn text(&self) -> String {
        let policy = self.policy;
        let mut out = String::new();

        let mut writable = self.paths(&policy.writable);
        writable.extend(TEMP.iter().map(ToString::to_string));
        section(&mut out, "Write", &writable);

        match &policy.readable {
            Some(paths) => section(&mut out, "Read", &self.paths(paths)),
            None => section(&mut out, "Read", &["everything that is not hidden".into()]),
        }

        let mut connect = Vec::new();
        if self.proxy {
            connect.push("the fnox proxy".to_string());
        }
        let ports = policy.loopback_ports.iter();
        connect.extend(ports.map(|port| format!("127.0.0.1:{port}")));
        if policy.loopback {
            connect.push("ports it listens on itself".into());
        }
        if connect.is_empty() {
            connect.push("nothing".into());
        }
        section(&mut out, "Connect", &connect);

        if !policy.devices.is_empty() {
            section(&mut out, "Devices", &self.paths(&policy.devices));
        }

        // Only what is there: the full list is long, and mostly about programs
        // that are not installed.
        let mut hidden: Vec<PathBuf> = policy.hide.iter().map(|it| it.path.clone()).collect();
        if self.builtin {
            let extra = HIDDEN.iter().flat_map(|hidden| hidden.paths);
            hidden.extend(extra.map(|path| self.home.join(path)));
        }
        hidden.retain(|path| path.symlink_metadata().is_ok());
        let mut hidden = self.paths(&hidden);
        hidden.extend(["/run".into(), "other devices".into()]);
        section(&mut out, "Hidden", &hidden);

        let files = self.layers.iter().filter(|layer| layer.file.is_some());
        for (index, layer) in files.enumerate() {
            if index == 0 {
                out += "\nYour rules. They can change all of the above, and the last one wins:\n";
            }
            let file = layer.file.as_deref().unwrap_or(Path::new(""));
            out += &format!("\n  {}\n", self.short(file));
            for (index, rule) in layer.rules.iter().enumerate() {
                // Leave out what sydnox added to make a later rule work.
                let mut later = layer.rules[index + 1..].iter();
                if !later.any(|later| profiles::open_parents(later).contains(rule)) {
                    out += &format!("    {}\n", profiles::visible(rule));
                }
            }
        }

        out += "\nAlways protected, whatever your rules say:\n\n";
        section(&mut out, "Hidden", &["fnox*.toml".into()]);
        let read_only = [
            "Git hooks and config",
            "mise config",
            profiles::FILE,
            "~/.config/sydnox",
        ];
        section(&mut out, "Read-only", &read_only.map(String::from));
        out += "\nFor every rule: sydnox policy --rules\n";
        out
    }

    fn paths<'p>(&self, paths: impl IntoIterator<Item = &'p PathBuf>) -> Vec<String> {
        paths.into_iter().map(|path| self.short(path)).collect()
    }

    /// `path` with `~` for the home folder, safe to print.
    fn short(&self, path: &Path) -> String {
        let path = match path.strip_prefix(self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        };
        profiles::visible(&path)
    }
}

/// A heading and its items, separated by commas and wrapped.
fn section(out: &mut String, heading: &str, items: &[String]) {
    let mut line = format!("{heading:INDENT$}");
    let mut empty = true;
    for (index, item) in items.iter().enumerate() {
        let comma = if index + 1 < items.len() { "," } else { "" };
        let length = line.chars().count() + item.chars().count() + comma.len();
        if !empty && length + 1 > WIDTH {
            *out += line.trim_end();
            out.push('\n');
            line = " ".repeat(INDENT);
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        line += item;
        line += comma;
        empty = false;
    }
    if !empty {
        *out += &line;
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnox::config::ProxyConfig;
    use fnox::sandbox::PolicyInputs;

    fn overview(config: &ProxyConfig, layers: &[Layer], proxy: bool) -> String {
        let guard = tempfile::tempdir().unwrap();
        let home = &std::fs::canonicalize(guard.path()).unwrap();
        for dir in ["project", ".ssh", ".docker"] {
            std::fs::create_dir(home.join(dir)).unwrap();
        }
        let policy = SandboxPolicy::build(PolicyInputs {
            cwd: home.join("project"),
            cwd_writable: true,
            home: home.into(),
            account_home: None,
            fnox_dirs: Vec::new(),
            fnox_files: Vec::new(),
            environment: Vec::new(),
            system_paths: Vec::new(),
            config,
        });
        Overview {
            policy: &policy,
            layers,
            home,
            proxy,
            builtin: true,
        }
        .text()
    }

    #[test]
    fn says_what_the_command_can_do() {
        let text = overview(&ProxyConfig::default(), &[], false);
        assert!(text.contains("Write      ~/project, /tmp,"), "{text}");
        assert!(text.contains("Connect    nothing\n"), "{text}");
        assert!(text.contains("~/.ssh"), "{text}");
        assert!(text.contains("~/.docker"), "{text}");
        // Not there.
        assert!(!text.contains("~/.bash_history"), "{text}");
        assert!(!text.contains("Your rules"), "{text}");
        assert!(text.lines().all(|line| line.len() <= WIDTH), "{text}");

        let config = ProxyConfig {
            sandbox_allow_loopback_ports: vec![5432],
            ..ProxyConfig::default()
        };
        let text = overview(&config, &[], true);
        let expected = "Connect    the fnox proxy, 127.0.0.1:5432\n";
        assert!(text.contains(expected), "{text}");
    }

    #[test]
    fn shows_your_rules_without_the_ones_added_for_them() {
        let rule = "allow/net/connect+/run/a/sock";
        let mut rules = profiles::open_parents(rule);
        assert!(!rules.is_empty());
        rules.push(rule.into());
        rules.push("deny/read+/b\u{1b}[2K".into());
        let layer = Layer {
            file: Some("/work/sydnox.syd-3".into()),
            rules,
        };
        let text = overview(&ProxyConfig::default(), &[layer], false);
        let expected = "\n  /work/sydnox.syd-3\n    allow/net/connect+/run/a/sock\n    \
                        deny/read+/b\\u{1b}[2K\n";
        assert!(text.contains(expected), "{text}");
    }
}
