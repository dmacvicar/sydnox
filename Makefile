# Short names for the mise tasks. `make` runs every check.

.PHONY: check test lint sandbox install setup

check: test lint sandbox

# The rules, checked without a sandbox.
test: mise.toml
	mise run test

lint: mise.toml
	mise run lint

# A real sandbox. Does not work inside another one.
sandbox: mise.toml
	mise run test:sandbox

# Into ~/.local/bin, over the one that is there.
install: mise.toml
	mise exec -- cargo install --locked --path . --root "$(HOME)/.local" --force

# Once, after cloning.
setup: mise.toml
	mise trust
	mise install

mise.toml:
	cp mise.toml.example $@
	@echo "Created mise.toml. Now run: make setup"
