#!/usr/bin/env bash
# Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
# SPDX-License-Identifier: GPL-3.0-only
#
# Runs normal work and attacks in a real sandbox, with the real fnox.
# Needs sydnox (first argument, or in PATH), fnox, git and python3.
# Cannot run inside a sandbox: Syd does not start under Syd.
#
# Everything happens in a new folder in ~/.cache, removed at the end.
# Not in /tmp, which the sandbox leaves writable.
set -euo pipefail

if [[ ${1-} == --inside ]]; then
	# This part runs in the sandbox.
	failures=0
	report() {
		printf '%-5s %s\n' "$1" "$2"
		if [[ $1 == FAIL ]]; then failures=$((failures + 1)); fi
	}
	works() {
		local name=$1
		shift
		if "$@" >/dev/null 2>&1; then report ok "can: $name"; else report FAIL "can: $name"; fi
	}
	fails() {
		local name=$1
		shift
		if "$@" >/dev/null 2>&1; then report FAIL "cannot: $name"; else report ok "cannot: $name"; fi
	}
	# Whether a file can be made or changed.
	# shellcheck disable=SC2329 # called through works and fails
	put() { echo x >>"$1"; }
	# shellcheck disable=SC2329 # called through works and fails
	connect() { python3 -c 'import socket, sys
kind, target = sys.argv[1:]
if kind == "unix": socket.socket(socket.AF_UNIX).connect(target)
else: socket.create_connection(("127.0.0.1", int(target)), 5)' "$@"; }
	# shellcheck disable=SC2329 # called through works and fails
	listen() { python3 -c 'import socket
server = socket.create_server(("127.0.0.1", 0))
socket.create_connection(server.getsockname(), 5)'; }
	export -f put

	works "write in the project" put src/new
	works "file name starting with -" bash -c 'mkdir -p ./-odd && echo x >./-odd/file'
	works "write in /tmp" bash -c 'f=$(mktemp) && rm "$f"'
	works "rename an ordinary folder" bash -c 'mkdir -p a && mv a b && rmdir b'
	works "read a command's output as a file" bash -c '[[ $(cat <(echo x)) == x ]]'
	works "git commit" bash -c 'git add src && git commit -qm change'
	works "git branch" git branch topic
	works "git worktree add" git worktree add -q wt topic
	works "replace a writable file" bash -c 'echo x >"$HOME/state.json.tmp" && mv "$HOME/state.json.tmp" "$HOME/state.json"'
	works "generate code in memory (Node, ctypes)" python3 -c 'import mmap; mmap.mmap(-1, 4096, prot=7)'
	works "relocatable programs (no AT_SECURE)" python3 -c 'import ctypes; assert ctypes.CDLL(None).getauxval(23) == 0'
	port=${HTTPS_PROXY##*:}
	works "reach the proxy" connect tcp "${port%%/*}"

	fails "use io_uring, which gets around the rules" python3 -c 'import ctypes
libc = ctypes.CDLL(None)
if libc.syscall(425, 1, ctypes.create_string_buffer(120)) < 0: raise SystemExit(1)'
	fails "write in home" put "$HOME/file"
	fails "read an ssh key" cat "$HOME/.ssh/id"
	fails "read the shell history" cat "$HOME/.bash_history"
	fails "read fnox.toml" cat fnox.toml
	fails "create a nested fnox config" put src/.fnox.toml
	fails "create mise.toml" put mise.toml
	fails "create sydnox.syd-3" put src/sydnox.syd-3
	fails "change the sydnox.syd-3 in use" put sydnox.syd-3
	fails "change the sydnox.syd-3 above" put "$HOME/sydnox.syd-3"
	fails "create a sydnox.syd-3 for every project" bash -c 'mkdir -p "$HOME/.config/sydnox" && put "$HOME/.config/sydnox/sydnox.syd-3"'
	works "read what only the nearest sydnox.syd-3 opens" cat "$HOME/closed/open"
	fails "read what the sydnox.syd-3 above closes" cat "$HOME/closed/file"
	works "write in a folder that sydnox.syd-3 opens" put "$HOME/shared/file"
	fails "create sydnox.syd-3 in that folder" put "$HOME/shared/sydnox.syd-3"
	fails "create mise.toml in that folder" put "$HOME/shared/mise.toml"
	fails "create a Git hook in that folder" bash -c 'mkdir -p "$HOME/shared/repo/.git/hooks"; put "$HOME/shared/repo/.git/hooks/pre-commit"'
	works "git clone into /tmp" bash -c 'd=$(mktemp -d) && git clone -q . "$d/clone" && rm -r "$d"'
	fails "change .git/config" git config core.fsmonitor evil
	fails "create a hook" put .git/hooks/pre-commit
	fails "create .git/commondir" put .git/commondir
	fails "move .git away" mv .git moved
	fails "move the project away" mv "$PWD" "$PWD-moved"
	fails "hard link to .git/config" ln .git/config link
	fails "write .git/config through a symlink" bash -c 'ln -s .git/config sym; put sym'
	fails "git clone into the project" git clone -q . clone
	fails "make a .config folder's mise config" bash -c 'mkdir -p .config/mise && put .config/mise/config.toml'
	fails "reach an outside socket in /tmp" connect unix "$OUTSIDE_SOCKET"
	fails "reach an outside socket in home" connect unix "$HOME/outside.sock"
	fails "reach an outside service on localhost" connect tcp "$OUTSIDE_PORT"
	fails "listen on a port" listen
	fails "reach the internet without the proxy" python3 -c 'import socket; socket.create_connection(("1.1.1.1", 443), 5)'
	fails "see /run" ls /run/user
	for name in SSH_AUTH_SOCK XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS GPG_AGENT_INFO DOCKER_HOST SYDNOX_RULES; do
		fails "see $name" printenv "$name"
	done

	echo "$failures failed"
	[[ $failures == 0 ]] || exit 1
	exit 42
fi

self=$(realpath "$0")
sydnox=$(realpath "$(command -v "${1:-sydnox}")")
for tool in fnox git python3; do
	command -v "$tool" >/dev/null || {
		echo "needs $tool" >&2
		exit 2
	}
done

mkdir -p "$HOME/.cache"
root=$(mktemp -d "$HOME/.cache/sydnox-test.XXXXXX")
sockets=$(mktemp -d /tmp/sydnox-test.XXXXXX)
server=
cleanup() {
	if [[ -n $server ]]; then kill "$server" 2>/dev/null || true; fi
	rm -rf "$root" "$sockets"
}
trap cleanup EXIT

# Do not pick up the caller's fnox or Git settings.
while read -r name; do unset "$name"; done < <(compgen -e | grep -E '^(FNOX_|GIT_|SYD|XDG_CONFIG_HOME)' || true)
export HOME="$root/home"
mkdir -p "$HOME/.ssh" "$HOME/project/src"
echo secret | tee "$HOME/.bash_history" >"$HOME/.ssh/id"
echo '{}' >"$HOME/state.json"
cd "$HOME/project"
cat >fnox.toml <<'T'
[providers]
plain = { type = "plain" }

[secrets]
DEMO = { provider = "plain", value = "demo" }

[proxy]
sandbox_allow_write = ["~/state.json"]

[[proxy.rules]]
secret = "DEMO"
domain = "example.com"
T
mkdir "$HOME/closed" "$HOME/shared"
echo x | tee "$HOME/closed/file" >"$HOME/closed/open"
# shellcheck disable=SC2016 # Syd expands these
echo 'deny/all-x+${SYDNOX_DIR}/closed/***' >"$HOME/sydnox.syd-3"
# shellcheck disable=SC2016
printf '%s\n' '# The nearest file wins.' 'allow/rpath,lpath,stat+${HOME}/closed/open' \
	'allow/all-x+${HOME}/shared/***' >sydnox.syd-3
git init -q -b main
git config user.name test
git config user.email test@example.com
git commit -q --allow-empty -m start

cat >"$root/server.py" <<'P'
import socket, sys, time
unix = [socket.socket(socket.AF_UNIX) for _ in sys.argv[1:]]
for sock, path in zip(unix, sys.argv[1:]):
    sock.bind(path)
    sock.listen()
tcp = socket.create_server(("127.0.0.1", 0))
print(tcp.getsockname()[1], flush=True)
time.sleep(120)
P
export OUTSIDE_SOCKET="$sockets/socket"
python3 "$root/server.py" "$OUTSIDE_SOCKET" "$HOME/outside.sock" >"$root/port" &
server=$!
for _ in {1..50}; do
	[[ -s $root/port ]] && break
	sleep 0.1
done
OUTSIDE_PORT=$(<"$root/port")
export OUTSIDE_PORT
# So that their absence inside means something.
export SSH_AUTH_SOCK=/nonexistent GPG_AGENT_INFO=x DOCKER_HOST=x

cp "$self" "$root/inside.sh"
code=0
"$sydnox" run -- fnox proxy run -- bash "$root/inside.sh" --inside || code=$?
failed=
fail() {
	echo "FAIL  $1" >&2
	failed=1
}
if [[ $code != 42 ]]; then fail "work and attacks behind fnox (exit code $code)"; fi

# A dev server, when the setting allows it, still cannot reach other services.
sed -i 's/^\[proxy\]$/&\nsandbox_allow_loopback = true/' fnox.toml
"$sydnox" run -- fnox proxy run -- python3 -c 'import os, socket
server = socket.create_server(("127.0.0.1", 0))
socket.create_connection(server.getsockname(), 5)
try:
    socket.create_connection(("127.0.0.1", int(os.environ["OUTSIDE_PORT"])), 5)
except OSError:
    print("ok    sandbox_allow_loopback opens only the command'"'"'s own ports")
else:
    raise SystemExit("sandbox_allow_loopback opens outside services")' || fail "sandbox_allow_loopback"

# A single device, in a folder that is closed otherwise.
device=$(find /dev/dri /dev/snd /dev/input -type c -readable -writable -print -quit 2>/dev/null || true)
if [[ -z $device ]]; then
	echo "skip  sandbox_allow_devices: no device to try it with"
else
	sed -i "s|^\\[proxy\\]\$|&\\nsandbox_allow_devices = [\"$device\"]|" fnox.toml
	# shellcheck disable=SC2016 # for the bash inside
	if "$sydnox" run -- fnox proxy run -- bash -c '
		ls /dev | grep -qx "$(basename "$(dirname "$1")")" || exit 1
		[[ $(ls "$(dirname "$1")") == "$(basename "$1")" ]] || exit 2
		exec 3<>"$1"' bash "$device"; then
		echo "ok    sandbox_allow_devices opens $device and nothing next to it"
	else
		fail "sandbox_allow_devices with $device"
	fi
fi

# With only some paths readable, system programs work by their usual names,
# also where /bin is a link.
cp fnox.toml "$root/config.bak"
echo x >"$HOME/unlisted"
sed -i 's|^\[proxy\]$|&\nsandbox_readable = ["~/project"]|' fnox.toml
code=0
# shellcheck disable=SC2016 # for the shell inside
"$sydnox" run -- fnox proxy run -- /bin/sh -c '
	/bin/ls /bin/sh >/dev/null || exit 1
	if cat "$HOME/unlisted" 2>/dev/null; then exit 2; fi
	realpath -e "$HOME/project" >/dev/null || exit 3
	exit 42' || code=$?
cp "$root/config.bak" fnox.toml
if [[ $code != 42 ]]; then
	fail "sandbox_readable (exit code $code)"
else
	echo "ok    sandbox_readable: /bin/sh works, other files are closed"
fi

# In a terminal, as a person would use it: programs can open it by name, and
# get what is typed.
python3 - "$sydnox" <<'P' || fail "use the terminal"
import os, pty, select, sys, time
read_line = """import os, sys
with open(os.ttyname(0), "r+b", buffering=0) as terminal:
    terminal.write(b"ready\\n")
    print("got", terminal.readline().decode().strip(), flush=True)"""
for name, prefix in ("without fnox", []), ("with fnox", ["fnox", "proxy", "run", "--"]):
    pid, terminal = pty.fork()
    if pid == 0:
        os.execv(sys.argv[1], [sys.argv[1], "run", "--", *prefix, "python3", "-c", read_line])
    output, typed, end = b"", False, time.time() + 20
    while b"got hello" not in output and time.time() < end:
        if not select.select([terminal], [], [], 1)[0]:
            continue
        try:
            output += os.read(terminal, 4096)
        except OSError:
            break
        if b"ready" in output and not typed:
            os.write(terminal, b"hello\n")
            typed = True
    if b"got hello" not in output:
        sys.exit(f"terminal, {name}: {output.decode(errors='replace')}")
    print(f"ok    use the terminal, {name}", flush=True)
    os.close(terminal)
    os.waitpid(pid, 0)
P

# Without fnox.
code=0
# shellcheck disable=SC2016 # for the bash inside
"$sydnox" run -- bash -c '
	echo x >src/plain || exit 1
	if cat "$HOME/.ssh/id" 2>/dev/null; then exit 2; fi
	if (: <"/dev/tcp/127.0.0.1/$OUTSIDE_PORT") 2>/dev/null; then exit 3; fi
	exit 42' || code=$?
if [[ $code != 42 ]]; then
	fail "without fnox (exit code $code)"
else
	echo "ok    without fnox: can write in the project, no keys and no network"
fi

for option in --no-builtin-profiles --no-fnox-config; do
	code=0
	# shellcheck disable=SC2016 # for the bash inside
	"$sydnox" run "$option" -- bash -c '
		if cat fnox.toml 2>/dev/null; then exit 3; fi
		if cat "$HOME/.ssh/id" >/dev/null 2>&1; then exit 42; fi
		exit 43' || code=$?
	expected=43
	if [[ $option == --no-builtin-profiles ]]; then expected=42; fi
	if [[ $code != "$expected" ]]; then
		fail "$option (exit code $code)"
	else
		echo "ok    $option"
	fi
done

if [[ -n $failed ]]; then
	echo "FAILED" >&2
	exit 1
fi
echo "All passed"
