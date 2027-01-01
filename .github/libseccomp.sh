#!/usr/bin/env bash
# Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
# SPDX-License-Identifier: GPL-3.0-only
#
# Builds libseccomp into the folder $1, as a static library only, and prints
# the variables that make cargo use it.
#
# Syd needs 2.6, and Ubuntu 24.04 has 2.5. A newer Ubuntu would do, but the
# binary would then need its newer glibc. Keep this at the latest version: it
# goes into the release, and its bugs can weaken the sandbox.
set -euo pipefail

version=2.6.2
sha256=6b845d352c6d7887d8d134c43d86850d40f5dcee11ad1675c18197ae4d869d42

prefix=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
curl -fsSL --retry 3 -o source.tar.gz \
	"https://github.com/seccomp/libseccomp/releases/download/v$version/libseccomp-$version.tar.gz"
echo "$sha256  source.tar.gz" | sha256sum --check --quiet
tar -xzf source.tar.gz
cd "libseccomp-$version"
{
	./configure --prefix="$prefix" --libdir="$prefix/lib" --disable-shared --enable-static
	make -j"$(nproc)"
	make install
} >&2

echo "LIBSECCOMP_LINK_TYPE=static"
echo "LIBSECCOMP_LIB_PATH=$prefix/lib"
echo "PKG_CONFIG_PATH=$prefix/lib/pkgconfig"
