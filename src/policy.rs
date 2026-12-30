// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Turns fnox's sandbox policy into Syd rules.
//!
//! fnox decides what is hidden, writable and read-only. This module says the
//! same to Syd, and adds what only Syd can express: rules by name for files
//! that do not exist yet, anywhere in the tree.
//!
//! In Syd the last matching rule wins, so the order here matters: open the
//! working directory first, then take the protected paths back out.

use crate::git::{self, GitDirs};
use crate::profiles::{self, Layer};
use anyhow::{Result, bail};
use fnox::sandbox::SandboxPolicy;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Everything that changes a file or folder.
const WRITE: &str = "wpath,cpath,tpath,spath,fattr,fown,dpath,mktemp,net/bind";

/// Everything that only looks at one.
const READ: &str = "rpath,lpath,stat";

/// Taking a folder away from its name. Syd checks a rename against the
/// folder's own path only, so without this a command could move a parent of a
/// protected file, edit the file under its new name, and move it back.
const MOVE: &str = "delete,rename,rmdir";

/// Shared folders for temporary files.
pub const TEMP: &[&str] = &["/tmp", "/var/tmp", "/dev/shm"];

/// Whether `path` is in a shared folder for temporary files.
pub fn is_temporary(path: &Path) -> bool {
    TEMP.iter().any(|dir| path.starts_with(dir))
}

/// Where X11, tmux and ssh-agent make sockets, for those started later.
const FOREIGN: &[&str] = &[
    "/tmp/.X11-unix/***",
    "/tmp/.ICE-unix/***",
    "/tmp/tmux-*/***",
    "/tmp/ssh-*/***",
];

/// A Syd protection that sydnox turns off.
pub struct Compat {
    pub rule: &'static str,
    /// What does not run with the protection on.
    pub needed_by: &'static str,
    /// What is lost without it.
    pub cost: &'static str,
}

/// Every Syd protection that is off so that common tools run.
///
/// This is the only place to relax one. Try removing entries when Syd or the
/// tools change, and keep the table in docs/security.md the same.
pub const COMPAT: &[Compat] = &[
    Compat {
        rule: "trace/allow_unsafe_filename:1",
        needed_by: "Claude Code: it uses folder names that start with `-`",
        cost: "file names can hold characters that confuse scripts and terminals",
    },
    Compat {
        rule: "trace/allow_unsafe_exec_memory:1",
        needed_by: "Node, Java, Python's ctypes: they generate code in memory",
        cost: "a bug in a program the command runs is easier to exploit",
    },
    Compat {
        rule: "trace/allow_unsafe_exec_nopie:1",
        needed_by: "Claude Code: it is not a position-independent executable",
        cost: "a bug in a program the command runs is easier to exploit",
    },
    Compat {
        rule: "trace/allow_unsafe_exec_libc:1",
        needed_by: "rustc and other relocatable programs: glibc's secure mode ignores $ORIGIN",
        cost: "LD_PRELOAD and LD_LIBRARY_PATH work inside the sandbox",
    },
    Compat {
        rule: "trace/allow_unsafe_env:1",
        needed_by: "the fnox proxy: Syd would remove its address, CA and placeholder variables",
        cost: "without fnox, the command sees the secrets in your environment",
    },
];

/// Something under the home folder that sydnox hides and fnox does not.
pub struct Hidden {
    pub holds: &'static str,
    pub paths: &'static [&'static str],
}

/// What sydnox hides on top of fnox's list.
///
/// Propose additions to fnox too. A test fails when fnox hides one of these
/// itself: remove it here then. Keep the table in docs/security.md the same.
pub const HIDDEN: &[Hidden] = &[
    Hidden {
        holds: "history, which can hold passwords and tokens",
        paths: &[
            ".bash_history",
            ".zsh_history",
            ".local/share/fish/fish_history",
            ".local/share/atuin",
            ".python_history",
            ".node_repl_history",
            ".psql_history",
            ".mysql_history",
            ".sqlite_history",
            ".viminfo",
            ".local/state/nvim/shada",
        ],
    },
    Hidden {
        holds: "logins for containers and virtual machines",
        paths: &[".docker", ".config/containers/auth.json", ".config/incus"],
    },
    Hidden {
        holds: "browser cookies and passwords",
        paths: &[
            ".mozilla",
            ".config/chromium",
            ".config/google-chrome",
            ".config/BraveSoftware",
        ],
    },
    Hidden {
        holds: "other logins",
        paths: &[
            ".config/.wrangler",
            ".config/github-copilot",
            ".config/keepassxc",
            ".cargo/credentials",
            ".cargo/credentials.toml",
        ],
    },
];

/// Marks rules in `sydnox policy` that fnox's own sandbox does not have.
const NOT_IN_FNOX: &str = "# Not in fnox: ";

/// Marks rules in `sydnox policy` that allow more than fnox's own sandbox.
const LOOSER: &str = "# Looser than fnox: ";

/// Devices every program may use, as in fnox's bwrap sandbox.
const DEVICES: &[&str] = &[
    "/dev/null",
    "/dev/zero",
    "/dev/full",
    "/dev/random",
    "/dev/urandom",
    "/dev/tty",
    "/dev/ptmx",
    "/dev/pts/***",
    "/dev/shm/***",
    "/dev/fd",
    "/dev/stdin",
    "/dev/stdout",
    "/dev/stderr",
];

/// Kernel objects that are not files. curl, Node and Bun need them.
const OBJECTS: &[&str] = &[
    "!pipe",
    "!fifo",
    "!eventpoll",
    "!eventfd",
    "!signalfd",
    "!timerfd",
    "!inotify",
    "!pidfd",
    "!secretmem",
    "!memfd:**",
    "!memfd-hugetlb:**",
    "!notification_pipe",
];

/// fnox config files, anywhere. They cannot be read or created.
const FNOX_FILES: &[&str] = &["/**/fnox*.toml", "/**/.fnox*.toml"];

/// mise config files, anywhere. They can be read, but not created or changed:
/// mise runs tasks and hooks from them outside the sandbox.
const MISE_FILES: &[&str] = &[
    "/**/mise.toml",
    "/**/mise.*.toml",
    "/**/.mise.toml",
    "/**/.mise.*.toml",
    "/**/mise/config.toml",
    "/**/mise/config.*.toml",
    "/**/mise/conf.d/***",
    "/**/.mise/***",
];

/// Folders whose name makes the files in them mise config.
const MISE_DIRS: &[&str] = &["/**/mise", "/**/.mise"];

/// Files in a Git folder that make Git run programs, or that send it to
/// another config that does.
const GIT_FILES: &[&str] = &[
    "hooks/***",
    "config",
    "config.worktree",
    "commondir",
    "worktrees/*/config.worktree",
    "modules/**/hooks/***",
    "modules/**/config",
    "modules/**/config.worktree",
];

/// What the rules are built from, besides fnox's policy.
#[derive(Debug, Default)]
pub struct Extras {
    /// `sandbox_allow_read`, resolved.
    pub allow_read: Vec<PathBuf>,
    pub git: Option<GitDirs>,
    /// The home folder, to hide [`HIDDEN`] in it. None to leave it out.
    pub home: Option<PathBuf>,
    /// Sockets and terminals that belong to programs outside the sandbox.
    pub foreign: Vec<PathBuf>,
}

pub fn build(policy: &SandboxPolicy, extras: &Extras) -> Result<Vec<String>> {
    let mut rules = Rules::default();
    // Turns everything off, not only what is turned on again below.
    rules.0.push("include_profile off".into());
    rules.not_in_fnox("no io_uring, which gets around the rules for files and the network");
    // Without this, programs could use io_uring to get around all rules for
    // files and the network. Linux 7.0 can limit it to files that are already
    // open, but an empty list refuses it on every kernel.
    rules.0.push("sandbox/uring:on".into());
    rules.0.push("allow/uring/op^".into());
    for compat in COMPAT {
        rules.0.push(format!("# Needed by {}.", compat.needed_by));
        rules.0.push(format!("# Cost: {}.", compat.cost));
        rules.0.push(compat.rule.into());
    }
    rules.0.push("#".into());
    // Check everything but exec, which fnox does not restrict either.
    rules.0.push("sandbox/all-x:on".into());

    // Read everything, write nothing.
    rules.allow("all-x", "/***");
    if let Some(readable) = &policy.readable {
        rules.deny("all-x", "/***");
        for path in readable {
            rules.allow(READ, &tree(path)?);
            parents(&mut rules, path)?;
        }
        for (link, _) in &policy.links {
            follow(&mut rules, link)?;
            parents(&mut rules, link)?;
        }
        rules.allow(READ, "/proc/***");
    }
    rules.deny(WRITE, "/***");
    rules.not_in_fnox("sockets of programs outside, such as ibus in ~/.cache");
    rules.deny("net/connect", "/***");
    rules.0.push("#".into());
    rules.looser_than_fnox("the machine's own temporary folders, not empty ones");
    for dir in TEMP {
        rules.allow("all-x", &format!("{dir}/***"));
    }
    rules.0.push("#".into());
    rules.allow("wpath", "/proc/self/***");
    rules.allow("wpath", "/proc/thread-self/***");

    rules.deny("all-x", "/dev/***");
    rules.allow(READ, "/dev");
    for device in DEVICES {
        rules.allow("all-x", device);
    }
    // A link to /proc/self/fd, for `<(command)` in bash.
    follow(&mut rules, Path::new("/dev/fd"))?;
    for device in &policy.devices {
        rules.allow("all-x", &tree(device)?);
        device_folders(&mut rules, device)?;
    }
    for (link, _) in &policy.device_links {
        follow(&mut rules, link)?;
        device_folders(&mut rules, link)?;
    }
    for object in OBJECTS {
        rules.allow("all-x", object);
    }

    // D-Bus, gpg-agent, Docker, the fnox daemon.
    rules.deny("all-x", "/run/***");

    for path in &policy.writable {
        rules.allow("all-x", &tree(path)?);
        if path.is_file() {
            // Programs save a file by renaming a temporary one over it, such
            // as ~/.claude.json.tmp.1234.
            rules.looser_than_fnox("the same name with a suffix, to save the file");
            rules.allow("all-x", &format!("{}.*", text(path)?));
            rules.0.push("#".into());
        }
        // It can be in a closed folder, such as /run.
        parents(&mut rules, path)?;
    }

    for hidden in HIDDEN {
        let Some(home) = &extras.home else { break };
        rules.not_in_fnox(hidden.holds);
        for path in resolved(home, hidden.paths) {
            rules.deny("all-x", &tree(&path)?);
        }
    }
    rules.0.push("#".into());
    for path in &extras.allow_read {
        rules.allow(READ, &tree(path)?);
    }
    for hidden in &policy.hide {
        rules.deny("all-x", &tree(&hidden.path)?);
    }
    rules.not_in_fnox("programs outside: X11, tmux, their sockets in /tmp, other terminals");
    for pattern in FOREIGN {
        rules.deny("all-x", pattern);
    }
    for path in &extras.foreign {
        rules.deny("all-x", &pattern(path));
    }

    rules.0.push("#".into());
    if let Some(git) = &extras.git {
        rules.looser_than_fnox("the Git folder, also when it is outside the current folder");
        for dir in BTreeSet::from([&git.dir, &git.common]) {
            rules.allow("all-x", &tree(dir)?);
        }
        rules.0.push("#".into());
    }

    network(&mut rules, policy);
    Ok(rules.0)
}

/// Rules that come after the user's own files. Without them, a broad rule in
/// such a file would also open files that let a command escape later: those
/// that run code outside the sandbox, and the rules themselves.
pub fn protect(
    policy: &SandboxPolicy,
    extras: &Extras,
    store: &[PathBuf],
    files: &[PathBuf],
) -> Result<Vec<String>> {
    let mut rules = Rules::default();
    rules.not_in_fnox("fnox config files in any folder, not only the ones in use");
    for pattern in FNOX_FILES {
        rules.deny("all-x", pattern);
    }
    // Except where the settings ask to read them.
    for path in &extras.allow_read {
        if is_fnox_file(path) {
            rules.allow(READ, text(path)?);
        }
        for pattern in FNOX_FILES {
            let folder = text(path)?.trim_end_matches('/');
            rules.allow(READ, &format!("{folder}{pattern}"));
        }
    }
    rules.not_in_fnox("the files with your own rules cannot be changed");
    rules.deny(WRITE, &format!("/**/{}", profiles::FILE));
    for path in store {
        rules.deny(WRITE, &tree(path)?);
    }
    rules.not_in_fnox("Git hooks and config, also of repositories created while the command runs");
    git_rules(&mut rules, policy, extras.git.as_ref())?;
    rules.not_in_fnox("mise config cannot be changed: it runs commands");
    for pattern in MISE_FILES {
        rules.deny(WRITE, pattern);
    }
    for pattern in MISE_DIRS {
        rules.deny(MOVE, pattern);
    }
    for path in &policy.read_only {
        rules.deny(WRITE, &tree(path)?);
    }

    // The folders that lead to a protected path must stay where they are.
    rules.not_in_fnox("folders with something protected in them cannot be moved");
    let git = extras.git.iter();
    let home = extras.home.iter();
    let hidden: Vec<PathBuf> = home
        .flat_map(|home| {
            HIDDEN
                .iter()
                .flat_map(|hidden| resolved(home, hidden.paths))
        })
        .collect();
    let protected = policy
        .hide
        .iter()
        .map(|hidden| &hidden.path)
        .chain(&policy.read_only)
        .chain(git.flat_map(|git| [&git.common, &git.dir]))
        .chain(&hidden)
        .chain(store)
        .chain(files)
        .chain(&policy.writable);
    let mut fixed = BTreeSet::new();
    for path in protected {
        fixed.extend(
            path.ancestors()
                .skip(1)
                .filter(|path| *path != Path::new("/")),
        );
    }
    let folders = policy.writable.iter().filter(|path| path.is_dir());
    fixed.extend(folders.map(PathBuf::as_path));
    for path in fixed {
        rules.deny(MOVE, text(path)?);
    }

    Ok(rules.0)
}

/// The rules as text, with where they come from.
pub fn describe(layers: &[Layer]) -> String {
    let mut text = String::new();
    for layer in layers {
        match &layer.file {
            Some(file) => text += &format!("\n# From {}:\n", file.display()),
            None => text += "\n# From sydnox:\n",
        }
        for rule in &layer.rules {
            // A lone `#` ends what the comment before it is about.
            if rule != "#" {
                text += &profiles::visible(rule);
            }
            text.push('\n');
        }
    }
    text
}

fn is_fnox_file(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.strip_prefix('.').unwrap_or(&name);
    name.starts_with("fnox") && name.ends_with(".toml")
}

/// The rules that make one file read-only.
pub fn read_only_file(path: &Path) -> Result<[String; 2]> {
    let path = text(path)?;
    Ok([
        format!("allow/{READ}+{path}"),
        format!("deny/{WRITE}+{path}"),
    ])
}

fn git_rules(rules: &mut Rules, policy: &SandboxPolicy, git: Option<&GitDirs>) -> Result<()> {
    // Every repository anywhere, including ones made later.
    git_files(rules, Rules::deny, "/**/.git");
    // Except temporary ones, so that programs can clone there.
    for dir in TEMP {
        git_files(rules, Rules::allow, &format!("{dir}/**/.git"));
    }
    // Unless that is where the work is.
    let folders = policy.writable.iter().filter(|path| path.is_dir());
    for path in folders.filter(|path| is_temporary(path)) {
        git_files(rules, Rules::deny, &format!("{}/**/.git", text(path)?));
    }
    let Some(git) = git else { return Ok(()) };
    let mut dirs = vec![git.common.clone(), git.dir.clone()];
    dirs.extend(git::submodules(&git.common));
    dirs.sort();
    dirs.dedup();
    for dir in &dirs {
        git_files(rules, Rules::deny, text(dir)?);
        // A submodule named `a/b` is moved along with `a`.
        for parent in dir.ancestors().skip(1) {
            if parent.starts_with(&git.common) {
                rules.deny(MOVE, text(parent)?);
            }
        }
    }
    if git.dir != git.common {
        // Where Git reads that this is a worktree of that repository.
        rules.deny(WRITE, &format!("{}/gitdir", text(&git.dir)?));
    }
    if git.dot_git != git.dir {
        rules.deny(WRITE, text(&git.dot_git)?);
    }
    Ok(())
}

/// Rules for the files in the Git folder `name` that make Git run programs,
/// and for moving them away with their folder.
fn git_files(rules: &mut Rules, rule: fn(&mut Rules, &str, &str), name: &str) {
    for file in GIT_FILES {
        rule(rules, WRITE, &format!("{name}/{file}"));
    }
    for dir in ["", "/modules", "/worktrees"] {
        rule(rules, MOVE, &format!("{name}{dir}"));
    }
}

/// Nothing but the proxy, whose port is added once fnox has chosen it.
fn network(rules: &mut Rules, policy: &SandboxPolicy) {
    // socketpair(2), which works like a pipe.
    rules.allow("net/bind,net/connect", "!unnamed");
    if policy.loopback {
        // The command may connect to ports it listens on itself, and not to
        // others: unlike bwrap, Syd shares the machine's own loopback.
        rules.0.push("trace/allow_safe_bind:1".into());
        rules.allow("net/bind", "loopback!0-65535");
    }
    for port in &policy.loopback_ports {
        rules.allow("cnet", &format!("tcp!127.0.0.1!{port}"));
    }
}

/// Lets a program walk down to `path` through folders that are closed.
/// realpath(3) asks of each folder whether it is a link, and fails if it may
/// not. cargo and mise do not work without it.
fn parents(rules: &mut Rules, path: &Path) -> Result<()> {
    for parent in path.ancestors().skip(1) {
        rules.allow("walk,stat,chdir,readlink", text(parent)?);
    }
    Ok(())
}

/// Lets a program use `link`. Syd checks a path as it is written before it
/// follows links, so `/bin/sh` needs a rule even if `/bin` is a link to
/// `/usr/bin`. What the path leads to is checked by its own rules.
fn follow(rules: &mut Rules, link: &Path) -> Result<()> {
    rules.allow(READ, text(link)?);
    rules.allow("walk", &tree(link)?);
    Ok(())
}

/// Like [`parents`], and lets a program list the folders in /dev that lead to
/// `device`: some look for a GPU that way. Closed devices are left out.
fn device_folders(rules: &mut Rules, device: &Path) -> Result<()> {
    parents(rules, device)?;
    let dev = Path::new("/dev");
    let folders = device.ancestors().skip(1);
    for folder in folders.filter(|path| *path != dev && path.starts_with(dev)) {
        rules.allow(READ, text(folder)?);
    }
    Ok(())
}

/// `paths` in `home`, and where they lead if they are links.
fn resolved(home: &Path, paths: &[&str]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = paths
        .iter()
        .map(|path| home.join(path))
        .flat_map(|path| [std::fs::canonicalize(&path).unwrap_or(path.clone()), path])
        .collect();
    found.dedup();
    found
}

/// Rules in order. Lines that start with `#` explain the ones after them.
#[derive(Default)]
struct Rules(Vec<String>);

impl Rules {
    /// Says what the next rules add to fnox's own sandbox.
    fn not_in_fnox(&mut self, what: &str) {
        self.0.push(format!("{NOT_IN_FNOX}{what}."));
    }

    /// Says what the next rules allow that fnox's own sandbox does not.
    fn looser_than_fnox(&mut self, what: &str) {
        self.0.push(format!("{LOOSER}{what}."));
    }

    fn allow(&mut self, access: &str, target: &str) {
        self.push("allow", access, target);
    }

    fn deny(&mut self, access: &str, target: &str) {
        self.push("deny", access, target);
    }

    fn push(&mut self, action: &str, access: &str, target: &str) {
        self.0.push(format!("{action}/{access}+{target}"));
    }
}

/// `path` and everything in it.
fn tree(path: &Path) -> Result<String> {
    let path = text(path)?;
    Ok(format!("{}/***", path.trim_end_matches('/')))
}

/// `path` as it can be written in a rule. A path with characters that mean
/// something else there is an error, not a rule that matches something else.
pub fn text(path: &Path) -> Result<&str> {
    let special = |c: char| "*?[]{}\\$".contains(c) || c.is_control();
    match path.to_str() {
        Some(text) if path.is_absolute() && !text.contains(special) && text.trim() == text => {
            Ok(text)
        }
        _ => bail!(
            "cannot write a sandbox rule for {}: rename it without special characters \
             (* ? [ ] {{ }} \\ $)",
            path.display()
        ),
    }
}

/// `path` for a deny rule, with `?` for characters [`text`] refuses. Any
/// program can put a socket with an odd name in /tmp, and that must not keep
/// sydnox from starting. The rule may match a little more than `path`.
fn pattern(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let plain = |byte: u8| byte.is_ascii_graphic() && !b"*?[]{}\\$".contains(&byte);
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|&byte| if plain(byte) { byte as char } else { '?' })
        .collect()
}

#[cfg(test)]
mod tests;
