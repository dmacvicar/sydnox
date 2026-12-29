# sydnox

Run AI coding agents and other tools behind the [fnox](https://github.com/jdx/fnox) credential proxy, sandboxed by [Syd](https://sydbox.exherbolinux.org/).

```sh
sydnox proxy run -- claude
```

The command can work in the current directory and reach the network only through the fnox proxy. It cannot read your keys, tokens or `fnox.toml`, or change files that would run code outside the sandbox later, such as Git hooks.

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

`sydnox` takes fnox's arguments. Only `proxy run` is sandboxed; **every other command goes to fnox as it is**.

```sh
sydnox proxy run -- claude
sydnox -P work proxy run -- bash
sydnox policy                      # print the rules for this directory
```

As aliases in mise:

```toml
[shell_alias]
claude = "sydnox proxy run -- claude"
pi = "sydnox proxy run -- pi"
```

## Settings

sydnox reads the `[proxy]` section of your fnox config. You do not need `sandbox = true`.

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

For anything else, put [Syd rules](https://man.exherbo.org/syd.2.html) in `~/.config/sydnox/rules.syd`, one per line. They come last, so they win over every built-in rule, including the protections.

```
# Let GPU programs run.
allow/all-x+/dev/dri/***
```

## When something is denied

Run it again with `SYDNOX_LOG=warn` to see what Syd refused. These fail on purpose:

- `git clone`, `git init`, `git submodule add` and `git push -u` in the project: they write `.git/config`.
- Creating or editing `mise.toml` and `fnox.toml`.
- Unpacking an archive that has such a file in it.
- Programs with a sandbox of their own, such as Chromium, unless you turn theirs off.
- Connecting to X11, Wayland, tmux, D-Bus or Docker.

[docs/security.md](docs/security.md) says what is protected and what is not.

## License

Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>

GPL-3.0-only. Syd is GPL-3.0-only; fnox is MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
