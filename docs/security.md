# Security

sydnox limits what a command can do with your account while it runs, and what it can leave behind for you to run later. It assumes the command may be hostile, for example an agent that followed instructions in a web page.

It relies on fnox to keep credentials out of the command's environment, if you use it, and on Syd and the kernel to enforce the rules. It has not been audited.

## How it starts

`sydnox run -- fnox proxy run -- COMMAND` starts these, each from the one before:

```
sydnox                                reads the fnox config, builds the rules
└─ fnox proxy run --no-sandbox        holds the secrets, runs the proxy
   └─ sydnox                          becomes Syd
      └─ command                      sandboxed, with everything it starts
```

fnox is outside the sandbox. It has to be: the sandbox closes the network and hides the secrets, and what is open to fnox inside would be open to the command too. sydnox only does this for `fnox proxy run`, and only if that is the command itself, not something in a script.

`sydnox run -- COMMAND` leaves out the fnox step. sydnox becomes Syd directly.

If the fnox config or a `sydnox.syd-3` cannot be read, or Syd rejects a rule or cannot start, the command does not run.

## Which rule wins

The last rule that matches. The order is:

1. sydnox's own rules, with the `sandbox_*` settings from the fnox config.
2. `~/.config/sydnox/sydnox.syd-3`.
3. `sydnox.syd-3` in each folder from `/` down to the current one.
4. The protections marked with \* below, the proxy's port, and its CA file as read-only.

Then sydnox locks the sandbox, so the command cannot change the rules.

Your own files (2 and 3) can open anything in the first group, including `~/.ssh` and `/run`. For a path in a closed folder, sydnox also lets the command pass through the folders above it, but not list them or see what else is there. They cannot open the last group. That way a broad rule such as `allow/all-x+${SYDNOX_DIR}/***` does not also open Git hooks.

## What the command can do

- **Read** everything except what is listed below.
- **Write** the working directory, `sandbox_allow_write`, `/tmp`, `/var/tmp`, `/dev/shm`, and the repository's Git folder if it is elsewhere.
- **Connect** to the fnox proxy, and nowhere else. Without `fnox proxy run`, nowhere at all.

## What is protected

**Hidden.** The credential paths that fnox's own sandbox hides (they come from the fnox library), more that sydnox adds (see below), fnox's directories and key files, any `fnox*.toml` or `.fnox*.toml`\*, `/run`, and devices other than the basic ones.

**Read-only inside writable folders**\*, whether or not they exist yet:

- `config`, `config.worktree`, `commondir`, `hooks` and submodule config of every Git repository, except in temporary folders.
- mise config files, because mise runs tasks and hooks from them.
- `sydnox.syd-3` in any folder, and all of `~/.config/sydnox`.

A folder that holds a protected file cannot be moved or removed\*. Otherwise a command could move `.git` away, edit `config` there, and move it back.

**Closed.** Sockets in the temporary folders and other terminals that existed when the command started, and the usual places for X11, tmux and ssh-agent. Through those a command could act outside the sandbox.

## What differs from fnox's own sandbox

sydnox takes the hidden paths and the `sandbox_*` settings from fnox. This compares it with fnox 1.58 on Linux. These rules are its own. `sydnox policy` marks them with `# Not in fnox` or `# Looser than fnox`.

**Stricter:**

- More paths are hidden:

| What they hold | Paths |
| --- | --- |
| history, which can hold passwords and tokens | `~/.bash_history`, `~/.zsh_history`, `~/.local/share/fish/fish_history`, `~/.local/share/atuin`, `~/.python_history`, `~/.node_repl_history`, `~/.psql_history`, `~/.mysql_history`, `~/.sqlite_history`, `~/.viminfo`, `~/.local/state/nvim/shada` |
| logins for containers and virtual machines | `~/.docker`, `~/.config/containers/auth.json`, `~/.config/incus` |
| browser cookies and passwords | `~/.mozilla`, `~/.config/chromium`, `~/.config/google-chrome`, `~/.config/BraveSoftware` |
| other logins | `~/.config/.wrangler`, `~/.config/github-copilot`, `~/.config/keepassxc`, `~/.cargo/credentials`, `~/.cargo/credentials.toml` |

- `fnox*.toml` is hidden in every folder. fnox hides the ones in use.
- Git hooks and config are read-only in every repository, also in one created while the command runs. fnox's bwrap sandbox protects those that exist when it starts.
- mise config and `sydnox.syd-3` are read-only.
- Folders with something protected in them cannot be moved.
- `io_uring` is refused. fnox's Landlock sandbox does that too.
- A command can only connect to ports on `127.0.0.1` that it listens on itself, and only with `sandbox_allow_loopback`.

**Looser:**

- `/tmp` is the machine's own. fnox's bwrap sandbox gives the command an empty one. sydnox closes the sockets that others have there instead.
- Git folders are writable except for hooks and config, so that commits work, also the one of a linked worktree outside the current folder. fnox's bwrap sandbox makes existing ones read-only as a whole, so a command there cannot commit, and cannot change history or refs either.
- For a file in `sandbox_allow_write`, names that add a suffix are writable too.

To open one of the paths in the table, use `sandbox_allow_read` or a `sydnox.syd-3`. `--no-builtin-profiles` opens all of them, and fnox's list.

As in fnox, `~/.claude`, `~/.codex` and `~/.pi` are readable, because those agents need their login. Any command in the sandbox can read it.

## Known gaps

- **Other files that run code.** Makefiles, `package.json`, `.envrc`, editor settings and the source itself are writable. Read the changes before you run them.
- **Folders you open with `sandbox_allow_write`.** A command that can write `~/.claude` can add hooks to your next Claude session.
- **New Git folders under other names.** A command can create a bare repository, or a `.git` file that points to a prepared folder. Git may read config from it when you run Git there. `git config --global safe.bareRepository explicit` closes the first.
- **Linked worktrees other than the current one.** Their `commondir` files are writable, so that `git worktree add` and `remove` work.
- **Sockets created later** elsewhere in `/tmp` by programs outside the sandbox are reachable.
- **`/tmp` is shared.** The command can read and change your other temporary files there.
- **Readable files.** The command can read the rest of your home, and send it to any host the proxy allows.
- **A `sydnox.syd-3` you did not write.** sydnox uses it without asking. The command cannot create or change one on disk, but it can commit one with Git, and it appears when you merge or check out that commit. A cloned repository can also bring one. It can open your keys and the network, or run a command outside the sandbox with Syd's `cmd/exec`. sydnox says nothing about it when it starts. Run `sydnox policy` before you work in a project from others: it shows each file that is used, and its rules.
- **The `sandbox_*` settings in a project's `fnox.toml`** arrive the same way, and can open any path. `--no-fnox-config` ignores them.
- **Git repositories in `/tmp`, `/var/tmp` and `/dev/shm`.** Their hooks and config are writable, so that programs can clone there, unless you start sydnox in one. Do not run Git in a repository that a command left there.
- **Secrets in the environment without fnox.** `sydnox run -- COMMAND` passes on your shell's variables. The command has no network, but it can write them to a file.

## What the options turn off

| Option | What the command can read then |
| --- | --- |
| `--no-builtin-profiles` | The credential paths from the fnox library, such as `~/.ssh`, and those that sydnox adds, such as `~/.bash_history`. Not fnox's own files, key files that the fnox config names, or paths in `sandbox_deny_read`, even inside those folders. |
| `--no-fnox-config` | Key files that only the fnox config names, if they are not in a hidden folder. Paths in `sandbox_deny_read`. |

sydnox only knows the key files that the fnox config names for the profile in use, or that `FNOX_AGE_KEY_FILE` or `--age-key-file` names. fnox also uses some places without naming them, such as `~/.password-store`, `~/.aws` and `~/.kube`. `--no-builtin-profiles` opens those. If your fnox secrets depend on one, add it to `sandbox_deny_read`.

They only work on the command line, so a project cannot turn them on.

## Syd protections that are off

Syd's defaults are stricter. sydnox starts from Syd's `off` profile and turns on the rules for files and the network, and the one that refuses `io_uring`. These parts of Syd stay off:

- limits on file system types, on memory and on the number of processes
- extra rules for `ioctl`. Syd still refuses the dangerous ones, such as typing into the terminal.
- Landlock as a second layer for the file rules
- checking programs before they start, by checksum or by who owns them
- a separate terminal. The command uses the terminal you started it in, so it can read what you type there and write to it.

These are off as well, because common tools do not run with them. The list is `COMPAT` in `src/policy.rs`.

| Option | Needed by | Cost |
| --- | --- | --- |
| `allow_unsafe_filename` | Claude Code: it uses folder names that start with `-` | file names can hold characters that confuse scripts and terminals |
| `allow_unsafe_exec_memory` | Node, Java, Python's ctypes: they generate code in memory | a bug in a program the command runs is easier to exploit |
| `allow_unsafe_exec_nopie` | Claude Code: it is not a position-independent executable | a bug in a program the command runs is easier to exploit |
| `allow_unsafe_exec_libc` | rustc and other relocatable programs: glibc's secure mode ignores $ORIGIN | LD_PRELOAD and LD_LIBRARY_PATH work inside the sandbox |
| `allow_unsafe_env` | the fnox proxy: Syd would remove its address, CA and placeholder variables | without fnox, the command sees the secrets in your environment |

## Reporting a problem

Please use GitHub's private vulnerability reporting on this repository. Report problems in fnox or Syd to those projects.
