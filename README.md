# sydnox

sydnox is a Linux sandbox for commands that run behind the [fnox](https://github.com/jdx/fnox) credential proxy, such as coding agents. It is an alternative to fnox's built-in sandboxes. It reads the same `sandbox_*` settings and enforces them with [Syd](https://sydbox.exherbolinux.org/).

```sh
fnox proxy run --sandbox -- claude         # fnox's own sandbox
sydnox run -- fnox proxy run -- claude     # the same config, in sydnox
```

It adds two things:

- **Rules per folder.** A `sydnox.syd-3` file changes the sandbox for one project and leaves your fnox config alone. Files add up from `/` down to the current folder.
- **Syd's own rules.** They can match file names anywhere, and separate reading, writing and connecting.

> [!WARNING]
> sydnox is experimental and has not been audited. It is not part of the fnox or Syd projects.

## Rules for one project

Say your agents share a proxy config in `~/src/fnox.toml`, and one project needs libvirt.

With fnox alone, the project needs its own `[proxy]` section. fnox does not merge these sections: the nearest one replaces the others, on purpose, so that a combination cannot allow more than you meant. The project therefore has to repeat every setting and every proxy rule, and be kept up to date with the original:

```toml
# ~/src/infra/fnox.toml
[proxy]
sandbox = true
sandbox_allow_write = ["~/.cache", "~/.npm", "/run/libvirt/libvirt-sock"]   # only the last is new

[[proxy.rules]]            # copied from ~/src/fnox.toml
secret = "GITHUB_TOKEN"
domain = "api.github.com"

# ... and every other rule
```

That works with the bwrap sandbox. The Landlock one refuses all local sockets. With sydnox, the project says only what is different:

```
# ~/src/infra/sydnox.syd-3
allow/walk,stat,net/connect+/run/libvirt/***
```

> [!CAUTION]
> Access to the system libvirt socket is close to root. A command can ask libvirt for a virtual machine with your disk attached.

Some rules have no equivalent in fnox's settings:

```
# ~/.config/sydnox/sydnox.syd-3: hide every .env file, in all projects.
deny/all-x+/**/.env
```

```
# One database, for this project. The connection does not go through the proxy.
allow/net/connect+192.168.1.20!5432
```

## Compared with fnox's sandboxes

On Linux, with fnox 1.58:

|                                    | fnox, bwrap                              | fnox, Landlock       | sydnox                                            |
| ---------------------------------- | ---------------------------------------- | -------------------- | ------------------------------------------------- |
| Settings for one project           | repeat `[proxy]`                         | repeat `[proxy]`     | add a `sydnox.syd-3`                              |
| Working directory                  | writable                                 | read-only            | writable                                          |
| `git commit`                       | no, `.git` is read-only                  | no                   | yes, only hooks and config are read-only          |
| Git repositories created while it runs | not protected                        | not protected in `sandbox_allow_write` folders | hooks and config protected, except in temporary folders |
| mise config in the project         | writable                                 | read-only            | read-only                                         |
| `/tmp`                             | private                                  | hidden, with a private `TMPDIR` | shared, existing sockets closed        |
| Other processes                    | hidden                                   | visible, with command lines | visible, without command lines             |
| Needs user namespaces              | yes                                      | no                   | no                                                |
| Linux                              | any with user namespaces                 | 6.12 or later        | 5.19 or later                                     |

Use fnox's bwrap sandbox if you want a private `/tmp`, or if a command should not be able to change your repository's history. sydnox lets it commit, so it can also rewrite or delete local branches. sydnox does not run on macOS; fnox's sandbox does.

### Switching

Keep what applies everywhere in `fnox.toml`, and only the exceptions in `sydnox.syd-3`. You can then go back to fnox's sandbox by changing the command. fnox ignores `sydnox.syd-3`, so its rules stop applying, including any that hide files such as `.env`. Commits stop working too, as in the table above.

## Install

Needs x86-64 Linux 5.19 or later, and `fnox` in `PATH` to use the proxy. With [mise](https://mise.jdx.dev):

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
sydnox policy [OPTIONS] [-- COMMAND]   # print what it could do
sydnox policy --rules [-- COMMAND]     # print every Syd rule
```

| Option                  | What it leaves out                                                                                                          |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `--no-fnox-config`      | The `sandbox_*` settings in the fnox config, and hiding the key files it names. fnox itself still reads its config.           |
| `--no-builtin-profiles` | Hiding the usual places for credentials and history, such as `~/.ssh`, `~/.docker` and `~/.bash_history`. Everything else stays protected, fnox's own files too. |

**With fnox**, write the fnox command after `sydnox run --`. sydnox recognises `fnox proxy run`, starts fnox outside the sandbox, and sandboxes only the command behind it. It follows `FNOX_PROFILE` and fnox's options, such as `-P work`. Other fnox commands run inside and fail: `sydnox run -- fnox get TOKEN` cannot read the fnox config.

**Without fnox**, as in `sydnox run -- make test`, there is no network. Nothing removes secrets from the environment, so the command sees your shell's variables. If there is a fnox config, its `sandbox_*` settings still apply.

With mise, aliases make this the default for a folder:

```toml
# ~/src/mise.toml
[shell_alias]
claude = "sydnox run -- fnox proxy run -- claude"
```

## Settings

The last rule that matches wins, in this order:

1. sydnox's own rules, with the `sandbox_*` settings from the fnox config.
2. `~/.config/sydnox/sydnox.syd-3`, for every project.
3. `sydnox.syd-3` in each folder from `/` down to the current one.
4. Protections that no file can open: `sydnox.syd-3`, Git hooks and config, mise config and `fnox*.toml`.

`sydnox policy` shows the result for the current folder:

```
$ sydnox policy -- fnox proxy run -- claude
Write      ~/src/infra, ~/.cache, ~/.npm, /tmp, /var/tmp, /dev/shm
Read       everything that is not hidden
Connect    the fnox proxy
Hidden     ~/.ssh, ~/.aws, ~/.bash_history, ~/.mozilla, /run, other devices

Your rules. They can change all of the above, and the last one wins:

  ~/src/infra/sydnox.syd-3
    allow/walk,stat,net/connect+/run/libvirt/***

Always protected, whatever your rules say:

Hidden     fnox*.toml
Read-only  Git hooks and config, mise config, sydnox.syd-3, ~/.config/sydnox
```

A `sydnox.syd-3` in a cloned repository is used without asking, and can open anything except the last group. Run `sydnox policy` before you work in a project you do not trust.

### fnox.toml

sydnox reads these from `[proxy]`:

| Setting                        | Differences from fnox                                                                                       |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------- |
| `sandbox_allow_write`          | For a file, names with a suffix (`file.*`) are writable too, because programs save by renaming.             |
| `sandbox_allow_read`           | None.                                                                                                       |
| `sandbox_deny_read`            | None.                                                                                                       |
| `sandbox_readable`             | `/tmp` stays readable.                                                                                      |
| `sandbox_allow_devices`        | None.                                                                                                       |
| `sandbox_allow_loopback`       | Needed to listen on `127.0.0.1`. The command can then connect to its own ports. bwrap always allows this, Landlock never. |
| `sandbox_allow_loopback_ports` | None.                                                                                                       |
| `sandbox`, `sandbox_backend`   | Ignored.                                                                                                    |

### sydnox.syd-3

One Syd rule per line, as in [syd(2)](https://man.exherbo.org/syd.2.html) and [syd(5)](https://man.exherbo.org/syd.5.html):

```
# With this file in ~/src, projects below it can write to ~/src/images.
allow/all-x+${SYDNOX_DIR}/images/***
```

- `${SYDNOX_DIR}` is the folder of the file. Other variables work too; one that is not set is an error.
- `include_profile` works for Syd's built-in profiles. `include` and `lock` do not.
- To reach a path in a closed folder, a program must pass through the folders above it. sydnox adds `allow/walk` rules for that, which open nothing else.
- If Syd does not accept a rule, the command does not start.

## When something is denied

`SYDNOX_LOG=warn` shows what Syd refused. These fail on purpose:

- `git clone`, `git init`, `git submodule add` and `git push -u` in the project: they write `.git/config`.
- Creating or changing `mise.toml`, `fnox.toml` or `sydnox.syd-3`, also by unpacking an archive or checking out a branch.
- Programs with their own sandbox, such as Chromium, unless you turn theirs off.
- X11, Wayland, tmux, D-Bus and Docker, and so `wl-copy` and `xclip`. To copy text, hold Shift and select it with the mouse.
- Any network access without `fnox proxy run`.

[docs/security.md](docs/security.md) lists what is protected, the known gaps, and every difference from fnox's sandbox.

## License

Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>

GPL-3.0-only. Syd is GPL-3.0-only; fnox is MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
