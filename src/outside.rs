// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Finds ways to reach programs outside the sandbox through shared folders.
//!
//! bwrap gives a command its own `/tmp` and terminals. With Syd they are the
//! machine's, where tmux, X11 and password managers keep sockets that would
//! let a command type into other windows or ask for passwords. What exists
//! when the command starts is not its own, so it is closed.

use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;

pub fn sockets_and_terminals() -> Result<Vec<PathBuf>> {
    // The kernel's list, which is faster than searching the folders and
    // leaves out sockets that nobody listens on any more.
    let list = fs::read("/proc/net/unix").context("cannot list open sockets")?;
    let mut found = sockets(&String::from_utf8_lossy(&list));

    // A socket file without a listener can get one later, when the program
    // that made it starts again. Those are mostly at the top.
    for entry in fs::read_dir("/tmp").into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_socket()) {
            found.insert(entry.path());
        }
    }

    // The command goes on using our terminal. Syd could give it a new one, but
    // then Ctrl-Z would stop it for good.
    let own = own_terminals();
    for entry in fs::read_dir("/dev/pts").into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_name() != "ptmx" && !own.contains(&path) {
            found.insert(path);
        }
    }
    Ok(found.into_iter().collect())
}

/// The terminals we were started in.
fn own_terminals() -> Vec<PathBuf> {
    (0..3)
        .filter_map(|fd| fs::read_link(format!("/proc/self/fd/{fd}")).ok())
        .filter(|path| path.starts_with("/dev/pts"))
        .collect()
}

/// The sockets in temporary folders in `/proc/net/unix`. The path is the
/// eighth column, and can hold spaces.
fn sockets(list: &str) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for line in list.lines() {
        // Nothing before the path has a slash.
        let Some(start) = line.find('/') else {
            continue;
        };
        let path = &line[start..];
        if line[..start].contains('@') || !crate::policy::is_temporary(path.as_ref()) {
            continue;
        }
        // Rules apply to the resolved path; the socket may have been bound
        // through a link.
        found.extend(fs::canonicalize(path));
        found.insert(path.into());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn reads_the_kernel_format() {
        let list = "Num RefCount Protocol Flags Type St Inode Path\n\
            0: 00000002 00000000 00010000 0001 01 123 /tmp/tmux-1000/default\n\
            0: 00000002 00000000 00010000 0001 01 124 /tmp/with space\n\
            0: 00000002 00000000 00010000 0001 01 125 @/tmp/.X11-unix/X0\n\
            0: 00000002 00000000 00010000 0001 01 126 /run/user/1000/bus\n\
            0: 00000003 00000000 00000000 0001 03 127\n";
        assert_eq!(
            sockets(list),
            ["/tmp/tmux-1000/default", "/tmp/with space"]
                .map(PathBuf::from)
                .into()
        );
    }

    #[test]
    fn finds_a_socket_at_any_depth() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let deep = dir.path().join("a/b/c/d/e");
        fs::create_dir_all(&deep).unwrap();
        let _listener = UnixListener::bind(deep.join("s")).unwrap();
        assert!(sockets_and_terminals().unwrap().contains(&deep.join("s")));
    }
}
