# Contributing

sydnox explores ideas for fnox's sandbox. If something can be fixed in fnox or Syd, that is the better place.

## Build and test

```sh
cargo build
cargo test                               # rules, checked with Syd's own matcher
tests/sandbox.sh target/debug/sydnox     # a real sandbox; needs fnox, git and python3
cargo clippy --all-targets -- -D warnings
```

`tests/sandbox.sh` cannot run inside a sandbox, because Syd does not start under Syd.

`mise.toml.example` sets up Rust with [mbx](https://mr-boxington.jdx.dev)'s shared build cache. Copy it to `mise.toml`. With that, `make setup` installs the tools, `make` runs every check above, and `make install` puts sydnox in `~/.local/bin`.

A change to the rules needs a test in `src/policy/tests.rs` and, if it stops an attack, a check in `tests/sandbox.sh`.

## Updating Syd or fnox

- **Syd** is pinned to one version, since its library may change in any release. Compare its `src/syd.rs` with `src/launch.rs` before raising it.
- **fnox** supplies the list of hidden paths. An unknown `[proxy]` setting is an error, so sydnox needs an update when fnox adds one.

## Commits

[Conventional Commits](https://www.conventionalcommits.org), as in fnox: `fix(policy): keep .git/commondir read-only`.

## Release

Set `version` in `Cargo.toml`, update `CHANGELOG.md`, and push a tag such as `v0.1.0`. The release workflow tests, builds and publishes the binary that mise installs.
