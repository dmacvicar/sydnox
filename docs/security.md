# Security

sydnox limits what a command can do with your account while it runs, and what it can leave behind for you to run later. It assumes the command may be hostile, for example an agent that followed instructions in a web page.

It relies on fnox to keep credentials out of the command's environment, and on Syd and the kernel to enforce the rules. It has not been audited.

## How it starts

```
sydnox                                reads the fnox config, builds the rules
└─ fnox proxy run --no-sandbox        holds the secrets, runs the proxy
   └─ sydnox                          becomes Syd
      └─ command                      sandboxed, with everything it starts
```

The proxy is outside the sandbox. If the config cannot be read, or Syd rejects a rule or cannot start, the command does not run.

## What the command can do

- **Read** everything except what is listed below.
- **Write** the working directory, `sandbox_allow_write`, `/tmp`, `/var/tmp`, `/dev/shm`, and the repository's Git folder if it is elsewhere.
- **Connect** to the fnox proxy, and nowhere else.

## What is protected

**Hidden.** The credential paths that fnox's own sandbox hides (they come from the fnox library), fnox's directories and key files, any `fnox*.toml` or `.fnox*.toml`, `/run`, and devices other than the basic ones.

**Read-only inside writable folders**, whether or not they exist yet:

- `config`, `config.worktree`, `commondir`, `hooks` and submodule config of every Git repository.
- mise config files, because mise runs tasks and hooks from them.
- `~/.config/sydnox/rules.syd`.

A folder that holds a protected file cannot be moved or removed. Otherwise a command could move `.git` away, edit `config` there, and move it back.

**Closed.** Sockets in the temporary folders and terminals that existed when the command started, and the usual places for X11, tmux and ssh-agent. Through those a command could act outside the sandbox.

## Known gaps

- **Other files that run code.** Makefiles, `package.json`, `.envrc`, editor settings and the source itself are writable. Read the changes before you run them.
- **Folders you open with `sandbox_allow_write`.** A command that can write `~/.claude` can add hooks to your next Claude session.
- **New Git folders under other names.** A command can create a bare repository, or a `.git` file that points to a prepared folder. Git may read config from it when you run Git there. `git config --global safe.bareRepository explicit` closes the first.
- **Linked worktrees other than the current one.** Their `commondir` files are writable, so that `git worktree add` and `remove` work.
- **Sockets created later** elsewhere in `/tmp` by programs outside the sandbox are reachable.
- **`/tmp` is shared.** The command can read and change your other temporary files there.
- **Readable files.** The command can read the rest of your home, and send it to any host the proxy allows.
- **`~/.config/sydnox/rules.syd`** can switch off any protection.

## Syd protections that are off

Syd's defaults are stricter. These are off because common tools do not run with them. The list is `COMPAT` in `src/policy.rs`, and nothing else relaxes Syd.

| Option | Needed by | Cost |
| --- | --- | --- |
| `allow_unsafe_filename` | Claude Code: it uses folder names that start with `-` | file names can hold characters that confuse scripts and terminals |
| `allow_unsafe_exec_memory` | Node, Java, Python's ctypes: they generate code in memory | a bug in a program the command runs is easier to exploit |
| `allow_unsafe_exec_nopie` | Claude Code: it is not a position-independent executable | a bug in a program the command runs is easier to exploit |
| `allow_unsafe_exec_libc` | rustc and other relocatable programs: glibc's secure mode ignores $ORIGIN | LD_PRELOAD and LD_LIBRARY_PATH work inside the sandbox |
| `allow_unsafe_env` | the fnox proxy: Syd would remove its address, CA and placeholder variables | none for secrets: fnox has already removed the real ones |

## Reporting a problem

Please use GitHub's private vulnerability reporting on this repository. Report problems in fnox or Syd to those projects.
