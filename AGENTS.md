# sydnox

Runs commands in a Syd sandbox, with (`sydnox proxy run`) or without (`sydnox run`) the fnox proxy. See `README.md`, `docs/security.md` and `CONTRIBUTING.md`.

- `src/cli.rs`: the command line. Only `proxy run` is taken over from fnox: passing on `run` or `exec` would start commands unsandboxed. `src/run.rs`: outside the sandbox. `src/launch.rs`: becomes Syd.
- `src/policy.rs`: the rules. `src/profiles.rs`: the user's `sydnox.syd-3` files. The last matching rule wins, so order matters: `build`, then the user's files, then `protect`.
- `src/overview.rs`: what `sydnox policy` prints. It must say the same as the rules, so change both.
- Only what a command could escape with belongs in `protect`. The user can open everything else.
- Turn off a Syd protection only in `COMPAT` in `src/policy.rs`, with what needs it and what it costs.
- If something fails before the command starts, stop. Never run it unsandboxed.
- Hidden paths come from the `fnox` crate. Do not copy its list. More paths go in `HIDDEN` in `src/policy.rs`.
- A rule that fnox's own sandbox does not have is marked with `not_in_fnox`, or `looser_than_fnox` if it allows more, and listed in `docs/security.md`.
- Update `docs/security.md` when a protection or a known gap changes.
- Inside a Syd sandbox, `tests/sandbox.sh` and about half of the unit tests cannot run, and `mise.toml` cannot be created. Ask the user to do it.
