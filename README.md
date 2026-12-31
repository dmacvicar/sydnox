# sydnox

sydnox is an alternative to [fnox](https://github.com/jdx/fnox)'s built-in sandboxes. It reads the same `sandbox_*` settings and enforces them with [Syd](https://sydbox.exherbolinux.org/).

Syd overcomes some annoyances of bubblewrap and landlock built-in sandboxes. Ideally, syd support should could be built-in in fnox, but that requires discussion upstream. sydnox also adds two features:

- **Rules per folder.** A `sydnox.syd-3` file changes the sandbox for one project and leaves your fnox config alone. Files add up from `/` down to the current folder.
- **Syd's own rules.** They can match file names anywhere, and separate reading, writing and connecting.

These features expose the full power of syd. You could in theory not use the `sandbox_` settings in fnox and rely only on native syd rules.

> [!WARNING]
> sydnox is an experiment. It is not part of the fnox or Syd projects.

## Quick setup

With [mise](https://mise.jdx.dev), and fnox already set up:

```sh
mise use -g github:dmacvicar/sydnox
```

Add an alias for each agent, in the folder that holds your projects:

```toml
# ~/src/mise.toml
[shell_alias]
claude = "sydnox proxy run -- claude"
codex = "sydnox proxy run -- codex"
```

Run `mise trust` there. From then on, `claude` in any project below `~/src` runs in the sandbox. To see what it can do there, run `sydnox policy`.

You do not need to change `fnox.toml`. Its `sandbox_*` settings apply in sydnox too, and `sandbox = true` can stay: sydnox turns fnox's own sandbox off for the run.

### Install from source

sydnox needs x86-64 Linux 5.19 or later. From source, it also needs Rust 1.95 or later and libseccomp's development files (`libseccomp-dev` on Debian and Ubuntu, `libseccomp` on Arch):

```sh
cargo install --locked --git https://github.com/dmacvicar/sydnox
```

## Using syd native rules

An example I need myself: my agents share one proxy config, in `~/src/fnox.toml`, and one project needs libvirt.

With fnox's own sandbox, that project needs its own `[proxy]` section. fnox does not merge these sections: the nearest one replaces the others, on purpose, so that a combination cannot allow more than you meant. The project therefore has to repeat every setting and every proxy rule, and be kept up to date with the original:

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

With sydnox, the project has no `fnox.toml`, and one extra file with only what is different:

```
# ~/src/infra/sydnox.syd-3
allow/walk,stat,net/connect+/run/libvirt/***
```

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

sydnox works on older kernels than fnox's Landlock sandbox because Syd does not use Landlock for these rules. It checks each system call itself, through seccomp, and that needs Linux 5.19. Where the kernel has Landlock, Syd uses it as an extra, for example to keep the command from sending signals to other programs.

Use fnox's bwrap sandbox if you want a private `/tmp`, or if a command should not be able to change your repository's history. sydnox lets it commit, so it can also rewrite or delete local branches. sydnox does not run on macOS; fnox's sandbox does.

## Use

```sh
sydnox proxy run -- claude     # behind the fnox proxy
sydnox run -- make test        # without fnox, and without network
sydnox policy                  # print what a command here could do
sydnox policy --rules          # print every Syd rule
```

| Option                  | What it leaves out                                                                                                          |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `--no-fnox-config`      | The `sandbox_*` settings in the fnox config, and hiding the key files it names. fnox itself still reads its config.           |
| `--no-builtin-profiles` | Hiding the usual places for credentials and history, such as `~/.ssh`, `~/.docker` and `~/.bash_history`. Everything else stays protected, fnox's own files too. |

fnox's global options work too, as in `sydnox -P work proxy run -- claude`. For everything else, such as `get`, `set` or `proxy rules`, use `fnox` itself.

With `sydnox run`, nothing removes secrets from the environment, so the command sees your shell's variables. If there is a fnox config, its `sandbox_*` settings still apply.

## How it works

fnox needs your secrets and the network, so it has to run outside the sandbox. The agent has to run inside. A sandbox covers a process and everything it starts, so it must begin after fnox and before the agent. sydnox therefore runs twice:

```
you type:   sydnox proxy run -- claude
it runs:    fnox proxy run --no-sandbox -- sydnox __launch claude
```

```
sydnox                                reads the fnox config, builds the rules
└─ fnox proxy run --no-sandbox        holds the secrets, runs the proxy
   └─ sydnox                          becomes Syd
      └─ command                      sandboxed, with everything it starts
```

The first sydnox works out the rules and is replaced by your installed fnox. fnox starts the second one, which turns on the sandbox and starts the agent. What the agent is makes no difference.

sydnox needs to see fnox options and that presents some constraints on how the wrapping is designed. The ideal would be built-in support. The trade-offs:

- sydnox has its own list of the fnox options that take a value. A new one in fnox has to be added there.
- sydnox reads the config with the fnox library it was built with, and your installed fnox runs the proxy. If their versions differ, they may read it differently.

## Settings

The last rule that matches wins, in this order:

1. sydnox's own rules, with the `sandbox_*` settings from the fnox config.
2. `~/.config/sydnox/sydnox.syd-3`, for every project.
3. `sydnox.syd-3` in each folder from `/` down to the current one.
4. Protections that no file can open: `sydnox.syd-3`, Git hooks and config, mise config and `fnox*.toml`.

`sydnox policy` shows the result for the current folder.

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

## Logging

`SYDNOX_LOG=warn` shows what Syd refused.

[docs/security.md](docs/security.md) lists what is protected, the known gaps, and every difference from fnox's sandbox.

## License

Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>

GPL-3.0-only. Syd is GPL-3.0-only; fnox is MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
