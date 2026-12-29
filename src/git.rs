// Copyright (C) 2026 Duncan Mac-Vicar P. <duncan@mac-vicar.eu>
// SPDX-License-Identifier: GPL-3.0-only

//! Finds the Git folders a command needs to write.
//!
//! They can lie outside the working directory: a linked worktree keeps its
//! index in the main repository, and from a subfolder `.git` is above.
//!
//! The files that say where these folders are may have been written by an
//! earlier sandboxed command. A folder outside the repository is therefore
//! only accepted if it points back, which the command cannot have arranged:
//! it had no write access there.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct GitDirs {
    /// `.git` in the working tree: a folder, or a file in a linked worktree
    /// or submodule.
    pub dot_git: PathBuf,
    /// The folder with this worktree's `HEAD` and index.
    pub dir: PathBuf,
    /// The folder with the objects, config and hooks.
    pub common: PathBuf,
}

/// The repository `cwd` is in, or `None` outside one or if its folders do not
/// point back at it.
pub fn discover(cwd: &Path) -> Option<GitDirs> {
    for top in cwd.ancestors() {
        let dot_git = top.join(".git");
        let Ok(metadata) = fs::symlink_metadata(&dot_git) else {
            continue;
        };
        if metadata.is_dir() {
            return Some(GitDirs {
                dir: dot_git.clone(),
                common: dot_git.clone(),
                dot_git,
            });
        }
        let found = metadata.is_file().then(|| linked(top, &dot_git)).flatten();
        if found.is_none() {
            eprintln!(
                "sydnox: {} does not lead to a Git folder that points back to it; \
                 Git's folders stay read-only",
                dot_git.display()
            );
        }
        return found;
    }
    None
}

/// Follows a `.git` file, as in a linked worktree or a submodule.
fn linked(top: &Path, dot_git: &Path) -> Option<GitDirs> {
    let dir = read_path(dot_git, "gitdir:", top)?;
    let common_file = dir.join("commondir");
    let common = if common_file.exists() {
        let common = read_path(&common_file, "", &dir)?;
        // Git names the back link after the worktree's `.git` file.
        let back = read_path(&dir.join("gitdir"), "", &dir)?;
        let inside = dir.parent() == Some(&common.join("worktrees"));
        if !inside || back != fs::canonicalize(dot_git).ok()? {
            return None;
        }
        common
    } else {
        if worktree_setting(&dir)? != fs::canonicalize(top).ok()? {
            return None;
        }
        dir.clone()
    };
    Some(GitDirs {
        dot_git: dot_git.to_path_buf(),
        dir,
        common,
    })
}

/// Reads a file that holds one path, resolved against `base`.
fn read_path(file: &Path, prefix: &str, base: &Path) -> Option<PathBuf> {
    let content = fs::read_to_string(file).ok()?;
    let path = content.strip_prefix(prefix)?.trim();
    if path.is_empty() {
        return None;
    }
    fs::canonicalize(base.join(path)).ok()
}

/// `core.worktree`, which Git sets for submodules.
fn worktree_setting(dir: &Path) -> Option<PathBuf> {
    let config = fs::read_to_string(dir.join("config")).ok()?;
    let value = config.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "worktree").then(|| value.trim().to_string())
    })?;
    fs::canonicalize(dir.join(value)).ok()
}

/// The Git folders of submodules under `common`/modules, which nest.
pub fn submodules(common: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![common.join("modules")];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            // Not following links: `file_type` describes the entry itself.
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = entry.path();
            if path.join("HEAD").exists() {
                pending.push(path.join("modules"));
                found.push(path);
            } else {
                // A submodule named `a/b`.
                pending.push(path);
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = fs::canonicalize(dir.path()).unwrap();
        (dir, path)
    }

    /// A main repository and a linked worktree, as `git worktree add` lays
    /// them out.
    fn worktree(root: &Path) -> (PathBuf, PathBuf) {
        let main = root.join("main/.git");
        let dir = main.join("worktrees/wt");
        let top = root.join("wt");
        write(
            &top.join(".git"),
            &format!("gitdir: {}\n", dir.to_str().unwrap()),
        );
        write(&dir.join("commondir"), "../..\n");
        write(
            &dir.join("gitdir"),
            &format!("{}\n", top.join(".git").to_str().unwrap()),
        );
        (main, top)
    }

    #[test]
    fn plain_repository_from_a_subfolder() {
        let (_guard, root) = root();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("a/b")).unwrap();
        let found = discover(&root.join("a/b")).unwrap();
        assert_eq!(found.common, root.join(".git"));
        assert_eq!(found.dir, root.join(".git"));
    }

    #[test]
    fn linked_worktree() {
        let (_guard, root) = root();
        let (main, top) = worktree(&root);
        let found = discover(&top).unwrap();
        assert_eq!(found.common, main);
        assert_eq!(found.dir, main.join("worktrees/wt"));
    }

    #[test]
    fn worktree_that_is_not_pointed_back_at_is_refused() {
        let (_guard, root) = root();
        let (main, _) = worktree(&root);
        // A forged `.git` file naming someone else's worktree folder.
        let evil = root.join("evil");
        write(
            &evil.join(".git"),
            &format!("gitdir: {}\n", main.join("worktrees/wt").to_str().unwrap()),
        );
        assert_eq!(discover(&evil), None);
    }

    #[test]
    fn forged_git_folder_cannot_name_another_repository() {
        let (_guard, root) = root();
        let (main, _) = worktree(&root);
        // Everything here is writable by the command, including the back link.
        let evil = root.join("evil");
        write(&evil.join(".git"), "gitdir: fake\n");
        write(&evil.join("fake/commondir"), main.to_str().unwrap());
        write(&evil.join("fake/gitdir"), "../.git\n");
        assert_eq!(discover(&evil), None);
    }

    #[test]
    fn submodule_must_name_its_working_tree() {
        let (_guard, root) = root();
        let dir = root.join(".git/modules/sub");
        write(&root.join("sub/.git"), "gitdir: ../.git/modules/sub\n");
        write(&root.join("other/.git"), "gitdir: ../.git/modules/sub\n");
        write(&dir.join("HEAD"), "ref: refs/heads/main\n");
        write(
            &dir.join("config"),
            "[core]\n\tbare = false\n\tworktree = ../../../sub\n",
        );
        assert_eq!(discover(&root.join("sub")).unwrap().common, dir);
        assert_eq!(discover(&root.join("other")), None);
    }

    #[test]
    fn finds_nested_submodules() {
        let (_guard, root) = root();
        let common = root.join(".git");
        for dir in ["modules/a", "modules/a/modules/b", "modules/x/y"] {
            write(&common.join(dir).join("HEAD"), "");
        }
        assert_eq!(
            submodules(&common),
            ["modules/a", "modules/a/modules/b", "modules/x/y"].map(|dir| common.join(dir))
        );
    }
}
