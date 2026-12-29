# sydnox

Runs `fnox proxy run` commands in a Syd sandbox. See `README.md`, `docs/security.md` and `CONTRIBUTING.md`.

- `src/cli.rs`: which commands are sandboxed. `src/run.rs`: outside the sandbox. `src/launch.rs`: becomes Syd.
- `src/policy.rs`: the rules. The last matching rule wins, so order matters.
- Turn off a Syd protection only in `COMPAT` in `src/policy.rs`, with what needs it and what it costs.
- If something fails before the command starts, stop. Never run it unsandboxed.
- Hidden paths come from the `fnox` crate. Do not copy its list.
- Update `docs/security.md` when a protection or a known gap changes.
- Inside a Syd sandbox, `tests/sandbox.sh` cannot run and `mise.toml` cannot be created. Ask the user to do it.
