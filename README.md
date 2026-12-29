# sydnox

Run AI coding agents and other tools in a [Syd](https://sydbox.exherbolinux.org/) sandbox, with their credentials kept outside by the [fnox](https://github.com/jdx/fnox) proxy.

```sh
sydnox run -- fnox proxy run -- claude     # network only through the fnox proxy
sydnox run -- make test                    # no network
```

The command can work in the current directory. It cannot read your keys, tokens or `fnox.toml`, or change files that would run code outside the sandbox later, such as Git hooks.

> [!WARNING]
> This is an experiment. It has not been audited. It explores ideas for sandboxing fnox on Linux; once fnox's own sandbox covers these cases, use that. sydnox is not part of the fnox or Syd projects.

## Why not `fnox proxy run --sandbox`?

Use it if it works for you. sydnox differs in these ways on Linux:

|                                                       | fnox, bwrap                       | fnox, Landlock      | sydnox                        |
| ----------------------------------------------------- | --------------------------------- | ------------------- | ----------------------------- |
| Working directory                                     | writable                          | read-only           | writable                      |
| Protects files that do not exist yet                  | with placeholder files            | by being read-only  | by name                       |
| Protects `fnox*.toml`, mise config and nested Git repositories anywhere in the project | known paths only | by being read-only | yes |
| Commit from a linked worktree                         | needs extra settings              | no                  | yes                           |
| Needs user namespaces                                 | yes                               | no                  | no                            |
| `/tmp`                                                | private                           | shared              | shared, existing sockets closed |

## Install

Needs x86-64 Linux 5.19 or later, and `fnox` in `PATH`. With [mise](https://mise.jdx.dev):

```sh
mise use -g github:dmacvicar/sydnox
```

From source, with Rust 1.95 or later and libseccomp's development files (`libseccomp-dev` on Debian and Ubuntu, `libseccomp` on Arch):

```sh
cargo install --locked --git https://github.com/dmacvicar/sydnox
```

## Use

```sh
sydnox run [OPTIONS] -- COMMAND        # run it in the sandbox
sydnox policy [OPTIONS] [-- COMMAND]   # print the rules and where they come from
```

| Option                  | What it leaves out                                                                                                          |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `--no-fnox-config`      | The `sandbox_*` settings in the fnox config, and hiding the key files it names. fnox itself still reads its config.           |
| `--no-builtin-profiles` | Hiding the usual places for credentials and history, such as `~/.ssh`, `~/.docker` and `~/.bash_history`. Everything else stays protected, fnox's own files too. |

### With fnox

Write the fnox command after `sydnox run --`, as you would without sydnox:

```sh
sydnox run -- fnox proxy run -- claude
```

sydnox recognises `fnox proxy run`. It starts fnox outside the sandbox, because fnox needs your secrets and the network, and sandboxes only `claude`. Any other command runs in the sandbox itself, so `sydnox run -- fnox get TOKEN` fails: it cannot read the fnox config.

fnox gets its options and the whole environment. To choose a fnox profile, set `FNOX_PROFILE` or use `sydnox run -- fnox -P work proxy run -- claude`. sydnox follows both when it works out which files to hide.

### Without fnox

`sydnox run -- COMMAND` needs neither fnox nor a fnox config, but uses the config's `sandbox_*` settings if there is one. Two things differ:

- There is no network, not even a proxy. `sandbox_allow_loopback` and `sandbox_allow_loopback_ports` still work.
- Nothing removes secrets from the environment. The command sees the variables that your shell has.

### With mise

mise can set the profile and short names for a folder and everything below it:

```toml
# ~/src/work/mise.toml
[env]
FNOX_PROFILE = "work"

[shell_alias]
claude = "sydnox run -- fnox proxy run -- claude"
pi = "sydnox run -- fnox proxy run -- pi"
```

## Settings

The rules come from four places. The last rule that matches wins:

1. sydnox's own rules, with the `sandbox_*` settings from the fnox config.
2. `~/.config/sydnox/sydnox.syd-3`, for every project.
3. `sydnox.syd-3` in each folder from `/` down to the current one. The nearest file wins.
4. Protections that no file can open: `sydnox.syd-3`, Git hooks and config, mise config and `fnox*.toml`.

`sydnox policy` shows which files are used, and `SYDNOX_LOG=warn sydnox run` prints them at the start. Files in folders below the current one are not used.

### In the fnox config

sydnox reads these from `[proxy]`. You do not need `sandbox = true`.

| Setting                        | In sydnox                                                                                                        |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------------- |
| `sandbox_allow_write`          | As in fnox. For a file, names that add a suffix (`file.*`) are writable too, so programs can save by renaming.     |
| `sandbox_allow_read`           | As in fnox.                                                                                                      |
| `sandbox_deny_read`            | As in fnox.                                                                                                      |
| `sandbox_readable`             | As in fnox. `/tmp` stays readable.                                                                               |
| `sandbox_allow_devices`        | As in fnox. Needs fnox 1.57.                                                                                     |
| `sandbox_allow_loopback`       | The command may listen on `127.0.0.1` and connect to its own ports. Off by default; bwrap always allows it.      |
| `sandbox_allow_loopback_ports` | As in fnox.                                                                                                      |
| `sandbox`, `sandbox_backend`   | Ignored.                                                                                                         |

fnox does not combine `[proxy]` sections: one in a project replaces the one above it, with its `sandbox_*` settings and its rules. `sydnox.syd-3` files do add up. To change the sandbox for one project, use such a file and leave `[proxy]` where it is.

### In sydnox.syd-3

These are ordinary Syd rules, one per line, as in [syd(2)](https://man.exherbo.org/syd.2.html) and [syd(5)](https://man.exherbo.org/syd.5.html). For example, to let only `~/src/work/infra` use libvirt:

```
# ~/src/work/infra/sydnox.syd-3
allow/walk,stat,net/connect+/run/libvirt/***
```

> [!CAUTION]
> The system libvirt socket is close to root access. libvirt runs outside the sandbox, and a command can ask it for a virtual machine with your disk attached.

More examples:

```
# Another writable folder, next to this file.
allow/all-x+${SYDNOX_DIR}/images/***

# Hide something from every project below this file.
deny/all-x+${SYDNOX_DIR}/private/***

# QEMU with KVM, without libvirt.
allow/all-x+/dev/kvm
include_profile kvm
```

- `${SYDNOX_DIR}` is the folder of the file itself. Other variables work too, such as `${HOME}`; one that is not set is an error.
- `include_profile` works for Syd's built-in profiles. `include` and `lock` do not: sydnox finds the files and locks the sandbox itself.
- A nearer file can open again what a file above it closes, also a single path in a closed folder. Syd checks every folder on the way, so sydnox adds `allow/walk` rules for those. That lets a program pass through them, and nothing else. `sydnox policy` shows the added rules.
- Git hooks and config stay protected in every folder you open, except in temporary ones such as `/tmp`.
- A rule that Syd does not accept stops sydnox before the command starts.

## When something is denied

Run it again with `SYDNOX_LOG=warn` to see what Syd refused, and `sydnox policy` for the rules. These fail on purpose:

- `git clone`, `git init`, `git submodule add` and `git push -u` in the project: they write `.git/config`.
- Creating or editing `mise.toml`, `fnox.toml` and `sydnox.syd-3`, or checking out a branch that changes them.
- Unpacking an archive that has such a file in it.
- Programs with a sandbox of their own, such as Chromium, unless you turn theirs off.
- Copying with `wl-copy` or `xclip`. Hold Shift to select text with the mouse, and copy it in the terminal.
- Connecting to X11, Wayland, tmux, D-Bus or Docker.
- Any network access without `fnox proxy run`.

[docs/security.md](docs/security.md) says what is protected and what is not, and which rules differ from fnox's own sandbox. `sydnox policy` marks those with `# Not in fnox` or `# Looser than fnox`.

## License

Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>

GPL-3.0-only. Syd is GPL-3.0-only; fnox is MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
