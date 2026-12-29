// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Finds the user's own Syd rules: one file for every project, and one in any
//! folder from `/` down to the working directory.
//!
//! The nearest file comes last, so it wins.

use crate::policy;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::{env, fs};

/// The name of a rules file, with the extension Syd requires.
pub const FILE: &str = "sydnox.syd-3";

/// The variable that holds a file's own folder while its rules are read.
pub const DIR_VAR: &str = "SYDNOX_DIR";

/// Rules from one place, applied in order.
#[derive(Debug, Serialize, Deserialize)]
pub struct Layer {
    /// The file they come from; none for sydnox's own.
    pub file: Option<PathBuf>,
    pub rules: Vec<String>,
}

/// The folder with the file for every project. The command cannot write to it.
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open() -> Result<Self> {
        let config = match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            Some(path) if path.is_absolute() => path,
            _ => PathBuf::from(env::var_os("HOME").context("HOME is not set")?).join(".config"),
        };
        Ok(Self {
            dir: config.join("sydnox"),
        })
    }

    /// What must stay read-only, also where symbolic links lead.
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.dir.clone()];
        for path in [self.dir.clone(), self.dir.join(FILE)] {
            paths.extend(fs::canonicalize(path));
        }
        paths.sort();
        paths.dedup();
        paths
    }

    /// The rules that apply in `cwd`, the ones that win last.
    pub fn find(&self, cwd: &Path) -> Result<Vec<Layer>> {
        let mut paths: Vec<PathBuf> = cwd.ancestors().map(|dir| dir.join(FILE)).collect();
        paths.push(self.dir.join(FILE));
        paths.reverse();

        let mut found: Vec<Layer> = Vec::new();
        for path in paths {
            if found.iter().any(|layer| layer.file.as_ref() == Some(&path)) {
                continue;
            }
            let Some(content) = read(&path)? else {
                continue;
            };
            // Its folder becomes part of the rules, as ${SYDNOX_DIR}.
            policy::text(&path)?;
            found.push(Layer {
                file: Some(path),
                rules: parse(&content),
            });
        }
        Ok(found)
    }
}

/// One rule per line, without empty lines and comments. The folders above an
/// allowed path are opened with it.
fn parse(content: &str) -> Vec<String> {
    let mut rules = Vec::new();
    for line in content.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        rules.extend(open_parents(line));
        rules.push(line.to_string());
    }
    rules
}

/// Rules that let a program pass through the folders above the path that
/// `rule` allows. Syd checks each of them, so `/run/libvirt` cannot be reached
/// while `/run` is closed. What else is in those folders stays closed.
pub fn open_parents(rule: &str) -> Vec<String> {
    let path = rule
        .strip_prefix("allow/")
        .and_then(|rest| rest.split_once('+'))
        .map(|(_, path)| path)
        .filter(|path| path.starts_with('/') || path.starts_with("${"));
    let Some(path) = path else {
        return Vec::new();
    };
    // Only the part before the first wildcard names folders. The brace of a
    // variable is not one.
    let wildcard = |(index, c): (usize, char)| match c {
        '*' | '?' | '[' | '\\' => true,
        '{' => !path[..index].ends_with('$'),
        _ => false,
    };
    let end = path.char_indices().find(|&at| wildcard(at));
    path[..end.map_or(path.len(), |(index, _)| index)]
        .match_indices('/')
        .map(|(index, _)| &path[..index])
        .filter(|parent| !parent.is_empty())
        .map(|parent| format!("allow/walk+{parent}"))
        .collect()
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// `line` without anything that could make a terminal hide part of it.
pub fn visible(line: &str) -> String {
    line.chars()
        .map(|c| match c {
            '\t' | ' '..='~' => c.to_string(),
            c if c.is_alphanumeric() => c.to_string(),
            c => c.escape_unicode().to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_file_comes_last() {
        let guard = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(guard.path()).unwrap();
        let store = Store {
            dir: root.join("config/sydnox"),
        };
        let write = |dir: &str, content: &str| {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join(FILE), content).unwrap();
        };
        write("top/sub/deep", "c");
        write("top/sub/deep/below", "not used");
        write("top", "# comment\n\n  b\n");
        write("other", "not used");
        write("config/sydnox", "a");

        let layers = store.find(&root.join("top/sub/deep")).unwrap();
        let rules: Vec<&String> = layers.iter().flat_map(|layer| &layer.rules).collect();
        assert_eq!(rules, ["a", "b", "c"]);
        assert_eq!(layers[1].file, Some(root.join("top").join(FILE)));

        // The file for every project is not used twice.
        let layers = store.find(&root.join("config/sydnox")).unwrap();
        assert_eq!(layers.len(), 1);
    }

    #[test]
    fn folders_above_an_allowed_path_are_opened() {
        for (rule, parents) in [
            ("allow/stat+/run/a/sock", &["/run", "/run/a"][..]),
            ("allow/all-x+/run/a/***", &["/run", "/run/a"]),
            ("allow/read+/run/a*/b/c", &["/run"]),
            ("allow/read+/run/{a,b}/c", &["/run"]),
            ("allow/read+${HOME}/.ssh/x", &["${HOME}", "${HOME}/.ssh"]),
            ("allow/read+${HOME}/a/*/b", &["${HOME}", "${HOME}/a"]),
            ("deny/all-x+/run/a", &[]),
            ("allow/cnet+tcp!127.0.0.1!80", &[]),
            ("allow/net/bind+loopback!0-65535", &[]),
            ("allow/ioctl+KVM_*", &[]),
            ("include_profile kvm", &[]),
        ] {
            let expected: Vec<String> = parents
                .iter()
                .map(|parent| format!("allow/walk+{parent}"))
                .collect();
            assert_eq!(open_parents(rule), expected, "{rule}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error() {
        let guard = tempfile::tempdir().unwrap();
        let store = Store {
            dir: guard.path().join("none"),
        };
        fs::create_dir(guard.path().join(FILE)).unwrap();
        assert!(store.find(guard.path()).is_err());
    }

    #[test]
    fn nothing_is_hidden_when_printed() {
        assert_eq!(visible("allow/x+/ü a"), "allow/x+/ü a");
        assert_eq!(
            visible("a\r\u{1b}[2K\u{202e}"),
            "a\\u{d}\\u{1b}[2K\\u{202e}"
        );
    }
}
