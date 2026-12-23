//! The part of a vault a code agent may see: the folders `agent_dirs` lists for the vault in
//! `config.toml`, and nothing else (DESIGN.md, MCP).

use std::io::ErrorKind;
use std::path::{Component, Path};

use crate::config::{Config, broken_limits, broken_path, config_path, vault_hash};
use crate::{Error, Result};

/// The vault-relative folders an agent is shown, each with all it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    dirs: Vec<String>,
}

impl Scope {
    /// The folders of `dirs` that name a place inside a vault: an empty entry, an absolute path,
    /// `.`, `..` or `.git` shows nothing rather than more.
    pub fn new(dirs: &[String]) -> Scope {
        let plain = |d: &&String| {
            Path::new(d.as_str()).components().next().is_some()
                && Path::new(d.as_str())
                    .components()
                    .all(|c| matches!(c, Component::Normal(n) if n != ".git"))
        };
        let dirs = dirs
            .iter()
            .filter(plain)
            .map(|d| d.trim_end_matches('/').to_string())
            .collect();
        Scope { dirs }
    }

    /// The scope `config.toml` sets for the vault at `root`, `None` when it sets none, under
    /// whatever path of the vault a hand wrote it. A file that is there but does not parse is an
    /// error, never an unscoped vault.
    pub fn load(root: &Path) -> Result<Option<Scope>> {
        let path = config_path();
        // A link to a file that is gone is there too.
        let config = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            _ => Config::read(&path)?,
        };
        let dirs = config.vault(root).agent_dirs.or_else(|| {
            let real = vault_hash(root);
            let mut limits = (config.vaults.iter()).filter(|(_, v)| v.agent_dirs.is_some());
            let (_, vault) = limits.find(|(path, _)| vault_hash(Path::new(path)) == real)?;
            vault.agent_dirs.clone()
        });
        Ok(dirs.map(|dirs| Scope::new(&dirs)))
    }

    /// [`load`](Self::load), for a caller about to show an agent the whole vault where there is no
    /// scope. So a file accent has moved aside because it did not parse is an error too while it
    /// names `agent_dirs` ([`broken_limits`]): whose they are, nobody can read.
    pub fn checked(root: &Path) -> Result<Option<Scope>> {
        let scope = Scope::load(root)?;
        if scope.is_none() && broken_limits() {
            return Err(Error::Config(format!(
                "{} sets agent_dirs but does not parse, restore or delete it",
                broken_path().display()
            )));
        }
        Ok(scope)
    }

    /// Whether [`checked`](Self::checked) finds a scope, for a caller about to run an agent
    /// plainly where there is none.
    pub fn limits(root: &Path) -> Result<bool> {
        Ok(Scope::checked(root)?.is_some())
    }

    /// [`load`](Self::load), or the error that refuses to start without it.
    pub fn require(root: &Path) -> Result<Scope> {
        Scope::load(root)?.ok_or_else(|| {
            Error::Config(format!(
                "{} sets no agent_dirs for {}",
                config_path().display(),
                root.display()
            ))
        })
    }

    pub fn dirs(&self) -> &[String] {
        &self.dirs
    }

    /// Whether `rel` is one of the folders or inside one.
    pub fn shows(&self, rel: &str) -> bool {
        self.dirs.iter().any(|d| Path::new(rel).starts_with(d))
    }

    /// Whether `rel` is a folder on the way to one of them, the vault root (`""`) included,
    /// which an agent may list but holds nothing else it is shown.
    pub fn leads_to(&self, rel: &str) -> bool {
        self.dirs
            .iter()
            .any(|d| d != rel && Path::new(d).starts_with(rel))
    }

    /// Whether the files at `root` show the agent no more than the scope does, as inside
    /// `accent-cli sandbox`: every entry on the way to a folder is a folder of the scope or on
    /// the way to one, and no repository above the root holds the history of the rest.
    pub fn sealed(&self, root: &Path) -> bool {
        let entries_shown = |rel: &str| match std::fs::read_dir(root.join(rel)) {
            Ok(entries) => entries.flatten().all(|e| {
                let name = e.file_name();
                let child = Path::new(rel).join(name);
                let child = child.to_string_lossy();
                self.shows(&child) || self.leads_to(&child)
            }),
            Err(e) => e.kind() == ErrorKind::NotFound,
        };
        let ways: Vec<String> = std::iter::once(String::new())
            .chain(self.dirs.iter().flat_map(|d| {
                Path::new(d)
                    .ancestors()
                    .skip(1)
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            }))
            .collect();
        ways.iter().all(|w| entries_shown(w))
            && root
                .ancestors()
                .skip(1)
                .all(|a| empty_or_none(&a.join(".git")))
    }
}

/// Whether nothing is at `path`, or nothing with anything in it.
fn empty_or_none(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(_) => true,
        Ok(m) if m.is_dir() => std::fs::read_dir(path).is_ok_and(|mut d| d.next().is_none()),
        Ok(m) => m.len() == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(dirs: &[&str]) -> Scope {
        Scope::new(&dirs.iter().map(|d| d.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_scope_shows_its_folders_and_the_way_to_them() {
        let s = scope(&["Public", "Work/shared/", "", "/etc", "../x", "a/.git", "."]);
        assert_eq!(s.dirs(), ["Public", "Work/shared"]);
        assert!(s.shows("Public") && s.shows("Public/a.md") && s.shows("Work/shared/b"));
        assert!(!s.shows("Publication.md") && !s.shows("Work") && !s.shows("a.md"));
        assert!(!s.shows("Private/a.md") && !s.shows("Work/other"));
        assert!(s.leads_to("") && s.leads_to("Work"));
        assert!(!s.leads_to("Work/shared") && !s.leads_to("Public") && !s.leads_to("Wo"));
        assert!(!scope(&[]).shows("a") && !scope(&[]).leads_to(""));
    }

    #[test]
    fn sealed_only_when_nothing_else_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("v");
        std::fs::create_dir_all(root.join("Work/shared")).unwrap();
        std::fs::create_dir_all(root.join("Public")).unwrap();
        let s = scope(&["Public", "Work/shared"]);
        assert!(s.sealed(&root));
        std::fs::write(root.join("Public/a.md"), "").unwrap();
        assert!(s.sealed(&root));
        std::fs::write(root.join("Work/hidden.md"), "").unwrap();
        assert!(!s.sealed(&root));
        std::fs::remove_file(root.join("Work/hidden.md")).unwrap();
        std::fs::create_dir(tmp.path().join(".git")).unwrap();
        assert!(s.sealed(&root));
        std::fs::write(tmp.path().join(".git/HEAD"), "").unwrap();
        assert!(!s.sealed(&root));
    }
}
