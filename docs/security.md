# Security

sydnox limits what a command can do with your account while it runs, and what it can leave behind for you to run later. It assumes the command may be hostile, for example an agent that followed instructions in a web page. It has not been audited.

It trusts the kernel, Syd, and fnox if you use it. fnox runs outside the sandbox, because it needs your secrets and the network:

```
sydnox                                reads the fnox config, builds the rules
└─ fnox proxy run --no-sandbox        holds the secrets, runs the proxy
   └─ sydnox                          becomes Syd
      └─ command                      sandboxed, with everything it starts
```

If a config cannot be read, or Syd rejects a rule or cannot start, the command does not run. Once it runs, the rules are locked.

The [README](../README.md#settings) has the order of the rules. `sydnox policy` shows what applies in a folder.

## What is protected

Protections marked with \* hold whatever your `sydnox.syd-3` files say. Those files can open everything else.

- **Reading.** Everything is readable except what is hidden, or only the paths in `sandbox_readable` if you set it. Hidden are: the credential paths from the fnox library, the ones in the table below, fnox's own folders and key files, `/run`, all but basic devices, and `fnox*.toml` and `.fnox*.toml` in any folder\*.
- **Writing.** Only the working directory, `sandbox_allow_write`, `/tmp`, `/var/tmp`, `/dev/shm`, and the repository's Git folder if it is elsewhere.
- **Files that run code later.** Read-only in every folder, also if they do not exist yet\*:
  - hooks and config of Git repositories, including submodules, except in temporary folders
  - mise config, because mise runs tasks and hooks from it
  - `sydnox.syd-3`, and all of `~/.config/sydnox`

  The folders around them cannot be moved\*. Otherwise a command could move `.git` away, edit it there, and move it back.
- **Network.** Only the fnox proxy, and what `sandbox_allow_loopback` and `sandbox_allow_loopback_ports` open. Without `fnox proxy run`, not the proxy either.
- **Programs outside.** Sockets are closed, except in folders the command can write. In the temporary folders, those that exist at the start are closed, and the usual places for X11, tmux and ssh-agent. So are other terminals.

## Known gaps

**Files that you or your tools use later**

- Makefiles, `package.json`, `.envrc`, editor settings and the source itself are writable. Read the changes before you run them.
- What `sandbox_allow_write` opens. A command that can write `~/.claude` can add hooks to your next Claude session. One that can write a shared build cache can change what your next build uses.
- Git data. The command can commit, and also rewrite or delete local branches and history.
- Git folders under other names. A command can create a bare repository, or a `.git` file that points to a prepared folder, and Git may read config from it when you run Git there. `git config --global safe.bareRepository explicit` closes the first.
- Repositories in `/tmp`, `/var/tmp` and `/dev/shm`. Their hooks and config are writable, so that programs can clone there, unless you start sydnox in one. Do not run Git in a repository that a command left there.
- `commondir` of linked worktrees other than the current one is writable, so that `git worktree add` and `remove` work.

**Config from others**

- A `sydnox.syd-3` in a repository you cloned or merged is used without asking or telling you. It can open your keys and the network, or run a command outside the sandbox with Syd's `cmd/exec`. Run `sydnox policy` first.
- The `sandbox_*` settings in a project's `fnox.toml` can open any path in the same way. `--no-fnox-config` ignores them.

**What the command can see**

- The rest of your home, unless you set `sandbox_readable`. It can send that to any host the proxy allows.
- The logins in `~/.claude`, `~/.codex` and `~/.pi`, because those agents need them. fnox leaves them readable too.
- Your other files in `/tmp`, which it can also change, and sockets that programs create there later.
- The terminal you started it in: what you type there, and what is on it.
- Without fnox, the secrets in your shell's environment. It has no network then, but can write them to a file.

## Differences from fnox's own sandbox

Compared with fnox 1.58 on Linux. `sydnox policy --rules` marks these rules with `# Not in fnox` or `# Looser than fnox`.

Stricter:

- `fnox*.toml` is hidden in every folder. fnox hides the ones in use.
- Git hooks and config are also read-only in repositories created while the command runs. fnox's bwrap sandbox protects those that exist when it starts.
- mise config and `sydnox.syd-3` are read-only.
- Folders with something protected in them cannot be moved.
- Sockets outside the temporary and writable folders are closed. fnox's bwrap sandbox only hides the ones in `/run` and `/tmp`; its Landlock sandbox closes all of them.
- `io_uring` is refused, as in fnox's Landlock sandbox.
- The command can only connect to ports on `127.0.0.1` that it listens on itself, and only with `sandbox_allow_loopback`.
- More paths are hidden:

| What they hold | Paths |
| --- | --- |
| history, which can hold passwords and tokens | `~/.bash_history`, `~/.zsh_history`, `~/.local/share/fish/fish_history`, `~/.local/share/atuin`, `~/.python_history`, `~/.node_repl_history`, `~/.psql_history`, `~/.mysql_history`, `~/.sqlite_history`, `~/.viminfo`, `~/.local/state/nvim/shada` |
| logins for containers and virtual machines | `~/.docker`, `~/.config/containers/auth.json`, `~/.config/incus` |
| browser cookies and passwords | `~/.mozilla`, `~/.config/chromium`, `~/.config/google-chrome`, `~/.config/BraveSoftware` |
| other logins | `~/.config/.wrangler`, `~/.config/github-copilot`, `~/.config/keepassxc`, `~/.cargo/credentials`, `~/.cargo/credentials.toml` |

Looser:

- `/tmp` is the machine's own. In fnox's sandboxes the command gets a private one.
- Git folders are writable except for hooks and config, so that commits work. fnox's bwrap sandbox makes existing ones read-only as a whole.
- For a file in `sandbox_allow_write`, names that add a suffix are writable too, because programs save by renaming.

## What the options turn off

They only work on the command line, so a project cannot turn them on.

| Option | What the command can read then |
| --- | --- |
| `--no-builtin-profiles` | The credential paths from the fnox library, such as `~/.ssh`, and those that sydnox adds, such as `~/.bash_history`. Not fnox's own files, key files that the fnox config names, or paths in `sandbox_deny_read`, even inside those folders. |
| `--no-fnox-config` | Key files that only the fnox config names, if they are not in a hidden folder. Paths in `sandbox_deny_read`. |

sydnox only knows the key files that the fnox config names for the profile in use, or that `FNOX_AGE_KEY_FILE` or `--age-key-file` names. fnox also uses some places without naming them, such as `~/.password-store`, `~/.aws` and `~/.kube`. `--no-builtin-profiles` opens those. If your fnox secrets depend on one, add it to `sandbox_deny_read`.

## Syd protections that are off

sydnox starts from Syd's `off` profile, and turns on the rules for files and the network and the one that refuses `io_uring`. These stay off:

- limits on file system types, memory and the number of processes
- extra rules for `ioctl`. Syd still refuses the dangerous ones, such as typing into the terminal.
- Landlock as a second layer for the file rules
- checking programs before they start, by checksum or owner
- a separate terminal

These are off as well, because common tools do not run with them. The list is `COMPAT` in `src/policy.rs`:

| Option | Needed by | Cost |
| --- | --- | --- |
| `allow_unsafe_filename` | Claude Code: it uses folder names that start with `-` | file names can hold characters that confuse scripts and terminals |
| `allow_unsafe_exec_memory` | Node, Java, Python's ctypes: they generate code in memory | a bug in a program the command runs is easier to exploit |
| `allow_unsafe_exec_nopie` | Claude Code: it is not a position-independent executable | a bug in a program the command runs is easier to exploit |
| `allow_unsafe_exec_libc` | rustc and other relocatable programs: glibc's secure mode ignores $ORIGIN | LD_PRELOAD and LD_LIBRARY_PATH work inside the sandbox |
| `allow_unsafe_env` | the fnox proxy: Syd would remove its address, CA and placeholder variables | without fnox, the command sees the secrets in your environment |

## Reporting a problem

Please use GitHub's private vulnerability reporting on this repository. Report problems in fnox or Syd to those projects.
