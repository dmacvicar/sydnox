// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Checks what the rules decide, using Syd's own parser and wildcard matcher.
//! `tests/sandbox.sh` checks the same with a real sandbox.

use super::*;
use fnox::config::ProxyConfig;
use fnox::sandbox::PolicyInputs;
use std::fs;
use syd::path::XPathBuf;
use syd::wildmatch::{MatchMethod, get_match_method, globmatch};

/// The single accesses behind Syd's shorthands.
fn expand(access: &str) -> Vec<&str> {
    let all = [
        "read",
        "readdir",
        "walk",
        "list",
        "stat",
        "chdir",
        "readlink",
        "write",
        "truncate",
        "create",
        "delete",
        "rename",
        "mkdir",
        "rmdir",
        "mkfifo",
        "symlink",
        "chmod",
        "chattr",
        "utime",
        "chown",
        "chgrp",
        "mkbdev",
        "mkcdev",
        "mktemp",
        "net/bind",
        "net/connect",
    ];
    access
        .split(',')
        .flat_map(|name| match name {
            "all-x" => all.to_vec(),
            "rpath" => vec!["read", "readdir"],
            "lpath" => vec!["walk", "list", "chdir", "readlink"],
            "wpath" => vec!["write", "truncate"],
            "cpath" => vec!["create", "delete", "rename"],
            "tpath" => vec!["mkdir", "rmdir"],
            "spath" => vec!["mkfifo", "symlink"],
            "fattr" => vec!["chmod", "chattr", "utime"],
            "fown" => vec!["chown", "chgrp"],
            "dpath" => vec!["mkbdev", "mkcdev"],
            "cnet" => vec!["net/connect"],
            name => {
                assert!(all.contains(&name), "unknown access {name}");
                vec![name]
            }
        })
        .collect()
}

fn matches(pattern: &str, path: &str) -> bool {
    let mut pattern = XPathBuf::from(pattern.to_string());
    let (method, split) = get_match_method(&mut pattern).unwrap();
    globmatch(pattern.as_bytes(), path.as_bytes(), method)
        || split
            .is_some_and(|split| globmatch(split.as_bytes(), path.as_bytes(), MatchMethod::Glob))
}

struct Fixture {
    _guard: tempfile::TempDir,
    root: PathBuf,
    policy: SandboxPolicy,
    extras: Extras,
    rules: Vec<String>,
}

impl Fixture {
    /// A home with a project in it, and fnox's own policy for them.
    fn new(prepare: impl FnOnce(&Path, &mut ProxyConfig, &mut Extras)) -> Self {
        Self::with_credentials(true, prepare)
    }

    fn with_credentials(
        hidden: bool,
        prepare: impl FnOnce(&Path, &mut ProxyConfig, &mut Extras),
    ) -> Self {
        // Not in /tmp, which is writable anyway.
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let base = fs::canonicalize(base).unwrap();
        assert!(
            !is_temporary(&base),
            "run the tests from a folder outside /tmp"
        );
        let guard = tempfile::tempdir_in(base).unwrap();
        let root = guard.path().to_path_buf();
        for dir in ["project/.git/hooks", "project/src", ".ssh", ".config/fnox"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".ssh/named-in-config"), "").unwrap();
        let mut config = ProxyConfig::default();
        let mut extras = Extras::default();
        prepare(&root, &mut config, &mut extras);
        let cwd = root.join("project");
        extras.git = git::discover(&cwd);
        extras.home = hidden.then(|| root.clone());
        let fnox_policy = |config: &ProxyConfig| {
            SandboxPolicy::build(PolicyInputs {
                cwd: cwd.clone(),
                cwd_writable: true,
                home: root.clone(),
                account_home: None,
                fnox_dirs: vec![root.join(".config/fnox")],
                fnox_files: vec![
                    root.join("project/keys/age.txt"),
                    root.join(".ssh/named-in-config"),
                ],
                environment: Vec::new(),
                system_paths: vec!["/usr".into()],
                config,
            })
        };
        let mut policy = fnox_policy(&config);
        if !hidden {
            let build = |config: &ProxyConfig| Ok(fnox_policy(config));
            crate::run::show_credentials(&mut policy, &config, &root, build).unwrap();
        }
        let mut fixture = Self {
            _guard: guard,
            root,
            policy,
            extras,
            rules: Vec::new(),
        };
        fixture.use_files(&[]);
        fixture
    }

    /// Sets the rules for `files`: folders and what the file in each says.
    fn use_files(&mut self, files: &[(&str, &[&str])]) {
        self.rules = build(&self.policy, &self.extras).unwrap();
        let mut paths = Vec::new();
        for (dir, rules) in files {
            let dir = self.root.join(dir);
            let name = dir.to_str().unwrap().trim_end_matches('/');
            let rules = rules.iter().map(|rule| rule.replace("${SYDNOX_DIR}", name));
            for rule in rules {
                self.rules.extend(profiles::open_parents(&rule));
                self.rules.push(rule);
            }
            paths.push(dir.join(profiles::FILE));
        }
        let store = [self.root.join(".config/sydnox")];
        let last = protect(&self.policy, &self.extras, &store, &paths).unwrap();
        self.rules.extend(last);
    }

    fn plain() -> Self {
        Self::new(|_, _, _| {})
    }

    /// Whether Syd would allow `access` to `path`: the last rule that matches
    /// decides. A relative path is in the fixture's home.
    fn allows(&self, access: &str, path: &str) -> bool {
        let path = self.root.join(path);
        // Syd drops a trailing slash too.
        let path = path.to_str().unwrap();
        let path = path
            .strip_suffix('/')
            .filter(|path| !path.is_empty())
            .unwrap_or(path);
        self.rules
            .iter()
            .rev()
            .find_map(|rule| {
                let (action, rest) = rule.split_once('/')?;
                let (accesses, pattern) = rest.split_once('+')?;
                let fits = pattern.starts_with('/')
                    && expand(accesses).contains(&access)
                    && matches(pattern, path);
                fits.then_some(action == "allow")
            })
            .unwrap_or(false)
    }

    #[track_caller]
    fn check(&self, expected: bool, accesses: &[&str], paths: &[&str]) {
        for path in paths {
            for access in accesses {
                assert_eq!(self.allows(access, path), expected, "{access} {path}");
            }
            // Syd also checks every folder on the way.
            for step in self.root.join(path).ancestors().filter(|_| expected) {
                let step = step.to_str().unwrap();
                assert!(step == "/" || self.allows("walk", step), "{path}: {step}");
            }
        }
    }
}

const CHANGE: &[&str] = &["write", "truncate", "create", "delete", "rename", "chmod"];

#[test]
fn syd_accepts_every_rule() {
    let fixture = Fixture::new(|root, config, extras| {
        config.sandbox_allow_loopback = true;
        config.sandbox_allow_loopback_ports = vec![5432];
        config.sandbox_readable = Some(vec!["~/project".into()]);
        config.sandbox_allow_read = vec!["~/.ssh".into()];
        extras.allow_read = vec![root.join(".ssh")];
        extras.foreign = vec!["/tmp/a b/[1]*$x".into(), "/dev/pts/3".into()];
    });
    let mut sandbox = syd::sandbox::Sandbox::default();
    crate::launch::apply(&mut sandbox, &fixture.rules).unwrap();
}

#[test]
fn a_bad_rule_is_an_error() {
    let mut sandbox = syd::sandbox::Sandbox::default();
    assert!(crate::launch::apply(&mut sandbox, &["allow/nonsense+/***".into()]).is_err());
}

#[test]
fn only_the_compat_list_relaxes_syd() {
    let rules = Fixture::plain().rules;
    let relaxed: Vec<&str> = rules
        .iter()
        .map(String::as_str)
        .filter(|rule| !rule.starts_with('#'))
        .filter(|rule| rule.contains("allow_unsafe") || rule.ends_with(":off"))
        .collect();
    let listed: Vec<&str> = COMPAT.iter().map(|compat| compat.rule).collect();
    assert_eq!(relaxed, listed);
    // Claude Code does not start without this one.
    assert!(listed.contains(&"trace/allow_unsafe_filename:1"));
}

#[test]
fn io_uring_is_refused() {
    let rules = Fixture::plain().rules;
    let position = |rule: &str| rules.iter().position(|other| other == rule);
    assert!(position("include_profile off") < position("sandbox/uring:on"));
    // Syd allows some operations unless the list is emptied.
    let uring: Vec<_> = rules
        .iter()
        .filter(|rule| rule.contains("allow/uring"))
        .collect();
    assert_eq!(uring, ["allow/uring/op^"]);
}

#[test]
fn the_compat_list_is_documented() {
    let docs = include_str!("../../docs/security.md");
    for compat in COMPAT {
        let name = compat
            .rule
            .trim_start_matches("trace/")
            .trim_end_matches(":1");
        let row = format!("| `{name}` | {} | {} |", compat.needed_by, compat.cost);
        assert!(
            docs.contains(&row),
            "docs/security.md lacks this row:\n{row}"
        );
    }
}

#[test]
fn work_in_the_project_is_possible() {
    let fixture = Fixture::plain();
    let paths = [
        "project/src/main.rs",
        "project/-odd-name",
        "project/.git/index",
        "project/.git/HEAD.lock",
        "project/.git/refs/heads/topic",
        "/tmp/scratch",
        "/dev/shm/x",
    ];
    fixture.check(true, CHANGE, &paths);
    fixture.check(true, &["read", "stat"], &paths);
    fixture.check(true, &["mkdir"], &["project/new", "project/sub/.git"]);
    fixture.check(true, &["write", "read"], &["/dev/null", "/dev/tty"]);
    // `<(command)` in bash.
    fixture.check(true, &["walk"], &["/dev/fd/63"]);
    fixture.check(true, &["read", "write"], &["/proc/self/fd/63"]);
}

#[test]
fn the_rest_is_read_only() {
    let fixture = Fixture::plain();
    let paths = [".bashrc", "other/file", "/etc/passwd", "/usr/bin/env"];
    fixture.check(false, CHANGE, &paths);
    fixture.check(true, &["read", "stat"], &paths);
    fixture.check(false, &["net/bind", "mktemp"], &["other/file"]);
    // Sockets of programs outside. Its own are fine.
    let sockets = [".cache/ibus/dbus-1", "/var/lib/x/sock", "/run/x"];
    fixture.check(false, &["net/connect"], &sockets);
    fixture.check(true, &["net/connect"], &["project/sock", "/tmp/new/sock"]);
}

#[test]
fn secrets_are_hidden() {
    let fixture = Fixture::plain();
    let paths = [
        ".ssh",
        ".ssh/id_ed25519",
        ".config/fnox/config.toml",
        "project/fnox.toml",
        "project/deep/down/.fnox.local.toml",
        "project/keys/age.txt",
        "/run/user/1000/bus",
        "/run/docker.sock",
    ];
    fixture.check(false, &["read", "stat", "net/connect"], &paths);
    fixture.check(false, CHANGE, &paths);
}

#[test]
fn sydnox_hides_more_than_fnox() {
    let paths = [".bash_history", ".docker/contexts/x", ".mozilla/firefox/x"];
    let fixture = Fixture::new(|_, config, _| {
        // Also when the command works in the home folder.
        config.sandbox_allow_write = vec!["~".into()];
    });
    fixture.check(false, &["read", "stat", "write"], &paths);
    fixture.check(false, &["rename"], &[".config", ".local/share"]);

    let shown = Fixture::with_credentials(false, |_, _, _| {});
    shown.check(true, &["read"], &paths);

    let asked = Fixture::new(|root, _, extras| {
        extras.allow_read = vec![root.join(".docker")];
    });
    asked.check(true, &["read"], &[".docker/config.json"]);
    asked.check(false, CHANGE, &[".docker/config.json"]);
}

/// What fnox hides in a home folder where nothing exists yet.
fn hidden_by_fnox(home: &Path) -> Vec<PathBuf> {
    let policy = SandboxPolicy::build(PolicyInputs {
        cwd: home.to_path_buf(),
        cwd_writable: true,
        home: home.to_path_buf(),
        account_home: None,
        fnox_dirs: Vec::new(),
        fnox_files: Vec::new(),
        environment: Vec::new(),
        system_paths: Vec::new(),
        config: &ProxyConfig::default(),
    });
    policy.hide.into_iter().map(|hidden| hidden.path).collect()
}

#[test]
fn what_fnox_hides_itself_is_not_listed_again() {
    let home = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(home.path()).unwrap();
    let theirs = hidden_by_fnox(&home);
    assert!(theirs.contains(&home.join(".ssh")));
    for path in HIDDEN.iter().flat_map(|hidden| hidden.paths) {
        let covered = theirs.iter().any(|dir| home.join(path).starts_with(dir));
        assert!(!covered, "fnox hides ~/{path} now: remove it from HIDDEN");
    }
}

#[test]
fn the_hidden_list_is_documented() {
    let docs = include_str!("../../docs/security.md");
    for hidden in HIDDEN {
        let paths: Vec<String> = hidden.paths.iter().map(|p| format!("`~/{p}`")).collect();
        let row = format!("| {} | {} |", hidden.holds, paths.join(", "));
        assert!(
            docs.contains(&row),
            "docs/security.md lacks this row:\n{row}"
        );
    }
}

#[test]
fn git_config_and_hooks_are_read_only_even_when_missing() {
    let fixture = Fixture::plain();
    let paths = [
        "project/.git/config",
        "project/.git/config.worktree",
        "project/.git/commondir",
        "project/.git/hooks/pre-commit",
        "project/.git/modules/a/b/config",
        "project/.git/modules/a/hooks/post-checkout",
        "project/.git/worktrees/wt/config.worktree",
        "project/vendor/dep/.git/config",
        "project/vendor/dep/.git/hooks/pre-push",
    ];
    fixture.check(false, CHANGE, &paths);
    fixture.check(true, &["read", "stat"], &paths);
}

#[test]
fn git_is_protected_in_folders_that_a_file_opens() {
    let mut fixture = Fixture::plain();
    fixture.use_files(&[("project", &["allow/all-x+/***"])]);
    let files = ["config", "hooks/pre-push", "modules/a/config"];
    for file in files {
        fixture.check(false, CHANGE, &[&format!("other/repo/.git/{file}")]);
        // Programs can clone into temporary folders.
        fixture.check(true, CHANGE, &[&format!("/tmp/clone/.git/{file}")]);
    }
    fixture.check(false, &["rename"], &["other/repo/.git"]);
    fixture.check(true, &["rename", "rmdir"], &["/tmp/clone/.git"]);
    fixture.check(true, CHANGE, &["other/repo/.git/refs/heads/topic"]);
}

#[test]
fn mise_config_is_read_only() {
    let fixture = Fixture::plain();
    let paths = [
        "project/mise.toml",
        "project/a/.mise.local.toml",
        "project/.config/mise.toml",
        "project/.config/mise/config.toml",
        "project/.config/mise/conf.d/x.toml",
        "project/.mise/config.toml",
    ];
    fixture.check(false, CHANGE, &paths);
    fixture.check(true, &["read"], &paths);
    // A checkout of mise itself, and folders that happen to have the name.
    fixture.check(true, CHANGE, &["project/mise/src/main.rs"]);
}

#[test]
fn protected_files_cannot_be_moved_with_their_folder() {
    let fixture = Fixture::plain();
    fixture.check(
        false,
        &["rename", "delete", "rmdir"],
        &[
            "project",
            "project/.git",
            "project/.git/modules",
            "project/vendor/dep/.git",
            "project/keys",
            "project/.config/mise",
        ],
    );
    // Ordinary folders can be.
    fixture.check(true, &["rename", "delete", "rmdir"], &["project/src"]);
}

#[test]
fn linked_worktree_can_commit_but_not_change_the_repository_setup() {
    let fixture = Fixture::new(|root, _, _| {
        let main = root.join("main/.git");
        let dir = main.join("worktrees/wt");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(main.join("modules/a/b")).unwrap();
        fs::write(main.join("modules/a/b/HEAD"), "").unwrap();
        fs::remove_dir_all(root.join("project/.git")).unwrap();
        let dot_git = root.join("project/.git");
        fs::write(&dot_git, format!("gitdir: {}\n", dir.display())).unwrap();
        fs::write(dir.join("commondir"), "../..\n").unwrap();
        fs::write(dir.join("gitdir"), format!("{}\n", dot_git.display())).unwrap();
    });
    fixture.check(
        true,
        CHANGE,
        &[
            "main/.git/objects/ab/cdef",
            "main/.git/refs/heads/topic",
            "main/.git/worktrees/wt/index",
        ],
    );
    fixture.check(
        false,
        CHANGE,
        &[
            "main/.git/config",
            "main/.git/hooks/pre-commit",
            "main/.git/worktrees/wt/commondir",
            "main/.git/worktrees/wt/gitdir",
            "main/.git/worktrees/wt/config.worktree",
            "main/src/lib.rs",
            "project/.git",
        ],
    );
    fixture.check(
        false,
        &["rename"],
        &[
            "main/.git",
            "main/.git/worktrees",
            "main/.git/worktrees/wt",
            "main/.git/modules/a",
            "main/.git/modules/a/b",
        ],
    );
}

#[test]
fn settings_open_what_they_name() {
    let fixture = Fixture::new(|root, config, extras| {
        fs::create_dir_all(root.join(".claude")).unwrap();
        config.sandbox_allow_write = vec!["~/.claude".into()];
        config.sandbox_allow_read = vec!["~/.ssh".into()];
        config.sandbox_deny_read = vec!["~/project/src".into()];
        extras.allow_read = vec![root.join(".ssh")];
    });
    fixture.check(true, CHANGE, &[".claude/settings.json"]);
    fixture.check(true, &["read"], &[".ssh/config"]);
    fixture.check(false, CHANGE, &[".ssh/config"]);
    fixture.check(false, &["read"], &["project/src/main.rs"]);
}

#[test]
fn a_writable_file_can_be_replaced() {
    let fixture = Fixture::new(|root, config, _| {
        fs::write(root.join(".claude.json"), "{}").unwrap();
        config.sandbox_allow_write = vec!["~/.claude.json".into()];
    });
    fixture.check(true, CHANGE, &[".claude.json", ".claude.json.tmp.12"]);
    fixture.check(true, &["mkdir", "rmdir"], &[".claude.json.lock"]);
    fixture.check(false, CHANGE, &[".claude.jsonx", ".claude"]);
}

#[test]
fn sandbox_readable_hides_the_rest() {
    let fixture = Fixture::new(|_, config, _| {
        config.sandbox_readable = Some(Vec::new());
    });
    fixture.check(
        true,
        &["read"],
        &[
            "/usr/bin/env",
            "project/src/main.rs",
            "/tmp/x",
            "/proc/self/maps",
        ],
    );
    fixture.check(true, CHANGE, &["project/src/main.rs"]);
    fixture.check(false, CHANGE, &["/usr/bin/env"]);
    fixture.check(true, &["stat", "walk", "readlink"], &["", "/"]);
    fixture.check(false, &["readdir"], &["", "/"]);
    fixture.check(false, &["read"], &["other/file", "/srv/data"]);
}

#[test]
fn paths_through_a_link_can_be_followed() {
    let mut fixture = Fixture::new(|_, config, _| {
        config.sandbox_readable = Some(vec!["~/project".into()]);
    });
    // As on systems where /bin is a link to /usr/bin.
    fixture.policy.links = vec![("/bin".into(), "usr/bin".into())];
    fixture.use_files(&[]);
    fixture.check(true, &["walk"], &["/bin/sh", "/usr/bin/sh"]);
    fixture.check(true, &["read"], &["/usr/bin/sh"]);
    // Only the name: Syd decides the rest where the link leads.
    fixture.check(false, &["read", "write"], &["/bin/sh"]);
    fixture.check(false, &["walk"], &["/srv/data"]);
}

#[test]
fn devices_and_foreign_sockets_are_closed() {
    let fixture = Fixture::new(|_, _, extras| {
        extras.foreign = vec![
            "/tmp/keepassxc.socket".into(),
            "/tmp/odd [1]*/s".into(),
            "/dev/pts/3".into(),
        ];
    });
    fixture.check(false, &["read", "write"], &["/dev/kmsg", "/dev/dri/card0"]);
    fixture.check(
        false,
        &["read", "write", "net/connect"],
        &[
            "/tmp/keepassxc.socket",
            "/tmp/odd [1]*/s",
            "/tmp/tmux-1000/default",
            "/tmp/.X11-unix/X0",
            "/dev/pts/3",
        ],
    );
    fixture.check(true, &["read", "write"], &["/dev/pts/4"]);
}

#[test]
fn an_allowed_device_can_be_found_and_used() {
    let mut fixture = Fixture::plain();
    // Not through the settings: fnox skips devices this machine does not have.
    fixture.policy.devices = vec!["/dev/dri/renderD128".into()];
    fixture.use_files(&[]);
    fixture.check(
        true,
        &["read", "write", "stat", "list"],
        &["/dev/dri/renderD128"],
    );
    // Programs look for a GPU by listing the folder.
    fixture.check(true, &["list", "stat", "readdir", "read"], &["/dev/dri"]);
    fixture.check(false, &["write", "create", "delete"], &["/dev/dri"]);
    // The others stay closed, and are not in the list.
    let others = ["/dev/dri/card0", "/dev/dri/by-path", "/dev/kvm"];
    fixture.check(false, &["read", "write", "stat", "list"], &others);
}

#[test]
fn network_is_closed_unless_opened() {
    let network = |rules: &[String]| -> Vec<String> {
        let opens = |rule: &&String| rule.starts_with("allow/") && rule.contains('!');
        let is_address = |rule: &&String| rule.contains("tcp!") || rule.contains("loopback");
        rules
            .iter()
            .filter(opens)
            .filter(is_address)
            .cloned()
            .collect()
    };
    assert!(network(&Fixture::plain().rules).is_empty());

    let open = Fixture::new(|_, config, _| {
        config.sandbox_allow_loopback = true;
        config.sandbox_allow_loopback_ports = vec![5432];
    });
    assert_eq!(
        network(&open.rules),
        [
            "allow/net/bind+loopback!0-65535",
            "allow/cnet+tcp!127.0.0.1!5432"
        ]
    );
}

#[test]
fn paths_that_would_change_a_rule_are_refused() {
    for path in [
        "/a/*", "/a/[id]", "/a/$HOME", "/a/{b}", "/a\n", "relative", "/a ",
    ] {
        assert!(text(Path::new(path)).is_err(), "{path:?}");
    }
    assert!(text(Path::new("/a/-b c/+d!")).is_ok());
}

#[test]
fn the_nearest_file_wins() {
    let mut fixture = Fixture::plain();
    fixture.use_files(&[
        (
            "",
            &["deny/all-x+/run/***", "deny/all-x+${SYDNOX_DIR}/data/***"],
        ),
        ("project", &["allow/walk,stat,net/connect+/run/libvirt/***"]),
    ]);
    fixture.check(true, &["net/connect"], &["/run/libvirt/libvirt-sock"]);
    fixture.check(false, &["net/connect", "stat"], &["/run/docker.sock"]);
    fixture.check(false, &["list", "readdir", "stat"], &["/run"]);
    fixture.check(false, &["read"], &["data/x"]);
}

#[test]
fn one_file_in_a_hidden_folder_can_be_opened() {
    let mut fixture = Fixture::plain();
    fixture.use_files(&[("", &["allow/rpath,lpath,stat+${SYDNOX_DIR}/.ssh/config"])]);
    fixture.check(true, &["read", "stat"], &[".ssh/config"]);
    fixture.check(false, CHANGE, &[".ssh/config"]);
    fixture.check(false, &["read", "stat"], &[".ssh/id_ed25519", ".ssh"]);
}

#[test]
fn a_file_cannot_open_what_a_command_could_escape_with() {
    let mut fixture = Fixture::plain();
    fixture.use_files(&[("project", &["allow/all-x+/***"])]);
    fixture.check(true, CHANGE, &[".bashrc", "project/x", ".ssh/config"]);
    fixture.check(
        false,
        CHANGE,
        &[
            "sydnox.syd-3",
            "project/sydnox.syd-3",
            "project/src/new/sydnox.syd-3",
            ".config/sydnox/sydnox.syd-3",
            "project/.git/hooks/pre-commit",
            "project/.git/config",
            "project/mise.toml",
            "project/fnox.toml",
        ],
    );
    fixture.check(false, &["read"], &["project/fnox.toml"]);
    fixture.check(
        false,
        &["rename"],
        &["project", "project/.git", ".config", ".config/sydnox"],
    );
}

#[test]
fn a_fnox_file_can_be_read_if_the_settings_say_so() {
    let fixture = Fixture::new(|root, _, extras| {
        extras.allow_read = vec![root.join("project/fnox.toml"), root.join("shared")];
    });
    let paths = ["project/fnox.toml", "shared/a/.fnox.toml"];
    fixture.check(true, &["read"], &paths);
    fixture.check(false, CHANGE, &paths);
    fixture.check(false, &["read"], &["project/src/fnox.toml"]);
}

#[test]
fn credentials_can_be_shown_but_not_what_the_config_names() {
    let prepare = |root: &Path, config: &mut ProxyConfig, _: &mut Extras| {
        fs::create_dir_all(root.join(".aws")).unwrap();
        fs::create_dir_all(root.join(".kube")).unwrap();
        config.sandbox_deny_read = vec!["~/.kube".into()];
    };
    let hidden = Fixture::new(prepare);
    let paths = [".ssh/config", ".aws/credentials"];
    hidden.check(false, &["read"], &paths);

    let shown = Fixture::with_credentials(false, prepare);
    shown.check(true, &["read"], &paths);
    shown.check(false, CHANGE, &paths);
    shown.check(
        false,
        &["read"],
        &[
            ".ssh/named-in-config",
            ".kube/config",
            "project/keys/age.txt",
            ".config/fnox/config.toml",
            "project/fnox.toml",
            "/run/docker.sock",
        ],
    );
}

#[test]
fn syd_reads_files_with_their_folder() {
    let apply = |rules: &[&str]| {
        let layer = Layer {
            file: Some("/srv/top/sydnox.syd-3".into()),
            rules: rules.iter().map(|rule| rule.to_string()).collect(),
        };
        crate::launch::apply_layer(&mut syd::sandbox::Sandbox::default(), &layer)
    };
    let rule = "deny/read+${SYDNOX_DIR}/x/***";
    assert!(apply(&[rule]).is_ok());
    // Syd refuses variables that are not set, so it must have been.
    let mut sandbox = syd::sandbox::Sandbox::default();
    assert!(crate::launch::apply(&mut sandbox, &[rule.into()]).is_err());

    assert!(apply(&["allow/all-x+/dev/kvm", "include_profile kvm"]).is_ok());
    assert!(apply(&["include other.syd-3"]).is_err());
    let error = apply(&["lock:on"]).unwrap_err().to_string();
    assert!(error.contains("/srv/top/sydnox.syd-3"), "{error}");
}
