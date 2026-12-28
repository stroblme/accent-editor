//! Expose [`accent_core::fuzzy::rank`] through UniFFI so mobile and desktop
//! rank the same notes. Add only a result cap and UniFFI-compatible indices.

use std::collections::{HashMap, HashSet};

use accent_core::path::basename;

const MAX_RESULTS: usize = 200;

/// The recent files the switcher lists before the reader types.
const MAX_RECENT: usize = 50;

/// Indices of `haystacks` that match `query`, best first, capped at 200.
///
/// `recent` is empty or has one entry per haystack; 0 marks the most recent.
/// See [`accent_core::fuzzy::rank`] for how recency affects ranking.
#[uniffi::export]
pub fn fuzzy_rank(query: String, haystacks: Vec<String>, recent: Vec<Option<u32>>) -> Vec<u32> {
    let recent: Vec<Option<usize>> = recent.iter().map(|r| r.map(|n| n as usize)).collect();
    ranked(&haystacks, &recent, &query)
}

/// The switcher's names, held where they are ranked, so a key sends its query and gets the rows it
/// shows: a large vault's names take seconds to cross to Kotlin. In the order ties keep, which is
/// indexed files, ignored notes, notes not created yet and then aliases.
#[derive(uniffi::Object, PartialEq)]
pub struct Names {
    names: Vec<String>,
    /// Where the files, the ignored notes and the missing notes end in `names`.
    files: usize,
    written: usize,
    paths: usize,
    /// The file each alias opens.
    aliased: Vec<String>,
}

/// A row of the switcher.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct NameRow {
    /// Its place among the names, which no other row has.
    pub at: u32,
    pub name: String,
    /// The file it opens, or makes while it is `unwritten`.
    pub rel: String,
    pub ignored: bool,
    pub unwritten: bool,
}

impl Names {
    /// An ignored note the index holds, one opened before, is listed once, as its file.
    pub(super) fn new(
        files: Vec<String>,
        mut ignored: Vec<String>,
        missing: Vec<String>,
        aliases: Vec<(String, String)>,
    ) -> Names {
        let held: HashSet<&str> = files.iter().map(String::as_str).collect();
        ignored.retain(|rel| !held.contains(rel.as_str()));
        let written = files.len() + ignored.len();
        let (aliases, aliased): (Vec<_>, Vec<_>) = aliases.into_iter().unzip();
        Names {
            files: files.len(),
            written,
            paths: written + missing.len(),
            aliased,
            names: [files, ignored, missing, aliases].concat(),
        }
    }

    /// These files and aliases with `ignored` and `missing` between them.
    pub(super) fn with(&self, ignored: Vec<String>, missing: Vec<String>) -> Names {
        let aliases = self.names[self.paths..].iter().cloned();
        let aliases = aliases.zip(self.aliased.iter().cloned()).collect();
        Names::new(self.names[..self.files].to_vec(), ignored, missing, aliases)
    }

    /// The ignored and the missing notes among them.
    pub(super) fn rest(&self) -> (Vec<String>, Vec<String>) {
        let between = |a, b| self.names[a..b].to_vec();
        (
            between(self.files, self.written),
            between(self.written, self.paths),
        )
    }

    fn row(&self, at: usize) -> NameRow {
        let name = &self.names[at];
        let alias = at.checked_sub(self.paths);
        NameRow {
            at: at as u32,
            name: match alias {
                Some(_) => name.clone(),
                None => basename(name).to_string(),
            },
            rel: alias.map_or(name, |i| &self.aliased[i]).clone(),
            ignored: (self.files..self.written).contains(&at),
            unwritten: (self.written..self.paths).contains(&at),
        }
    }
}

#[uniffi::export]
impl Names {
    /// The rows matching `query`, best first, or the files among `recent` while it is blank.
    /// `recent` lists paths from most to least recently used.
    pub fn rank(&self, query: String, recent: Vec<String>) -> Vec<NameRow> {
        let order: HashMap<&str, usize> = recent
            .iter()
            .enumerate()
            .map(|(i, r)| (r.as_str(), i))
            .collect();
        let used = |name: &String| order.get(name.as_str()).copied();
        if query.trim().is_empty() {
            let paths = self.names[..self.paths].iter().enumerate();
            let mut rows: Vec<(usize, usize)> =
                paths.filter_map(|(at, p)| Some((used(p)?, at))).collect();
            rows.sort_unstable();
            rows.truncate(MAX_RECENT);
            return rows.into_iter().map(|(_, at)| self.row(at)).collect();
        }
        let recent: Vec<Option<usize>> = self.names.iter().map(used).collect();
        ranked(&self.names, &recent, &query)
            .into_iter()
            .map(|at| self.row(at as usize))
            .collect()
    }
}

fn ranked(haystacks: &[String], recent: &[Option<usize>], query: &str) -> Vec<u32> {
    accent_core::fuzzy::rank(haystacks, recent, query, accent_core::fuzzy::Corpus::Paths)
        .into_iter()
        .take(MAX_RESULTS)
        .map(|i| i as u32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verify the FFI result cap and recency conversion; core tests cover ranking.
    #[test]
    fn a_ranking_stops_at_the_cap_and_recency_crosses() {
        let paths: Vec<String> = (0..MAX_RESULTS + 5)
            .map(|n| format!("note{n}.md"))
            .collect();
        assert_eq!(
            fuzzy_rank("note".into(), paths.clone(), vec![]).len(),
            MAX_RESULTS
        );
        let last = paths.len() - 1;
        let mut recent = vec![None; paths.len()];
        recent[last] = Some(0);
        assert_eq!(fuzzy_rank("note".into(), paths, recent)[0], last as u32);
    }

    fn names() -> Names {
        let owned = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        let alias = |file: &str| ("Nickname".to_string(), file.to_string());
        Names::new(
            owned(&["Projects/Real Name.md", "Nick notes.md"]),
            // The index holds one of these already, and its row is the indexed one.
            owned(&["build/Deep Note.md", "Nick notes.md"]),
            owned(&["Nowhere/Ghost.md"]),
            vec![alias("Projects/Real Name.md"), alias("Nick notes.md")],
        )
    }

    /// Ties keep the files before the ignored notes, those before the ones not created and the
    /// aliases last, each row saying which it is and an alias opening its own file.
    #[test]
    fn a_name_is_listed_as_what_it_stands_for() {
        let names = names();
        let row = |at, name: &str, rel: &str| NameRow {
            at,
            name: name.into(),
            rel: rel.into(),
            ignored: at == 2,
            unwritten: at == 3,
        };
        let rows: Vec<NameRow> = (0..names.names.len()).map(|at| names.row(at)).collect();
        let expected = [
            row(0, "Real Name.md", "Projects/Real Name.md"),
            row(1, "Nick notes.md", "Nick notes.md"),
            row(2, "Deep Note.md", "build/Deep Note.md"),
            row(3, "Ghost.md", "Nowhere/Ghost.md"),
            row(4, "Nickname", "Projects/Real Name.md"),
            row(5, "Nickname", "Nick notes.md"),
        ];
        assert_eq!(rows, expected);
        assert_eq!(names.rank("nickname".into(), vec![]), rows[4..]);
        // Made again of its own parts it is the same, which is what says nothing changed.
        let (ignored, missing) = names.rest();
        assert!(names.with(ignored, missing) == names);
        assert!(names.with(vec![], vec![]) != names);
    }

    /// Recency named by path ranks as the per-name list [`fuzzy_rank`] takes, and a blank query
    /// lists the recent paths alone, an alias or a file since gone not among them.
    #[test]
    fn a_name_used_lately_leads() {
        let paths: Vec<String> = (0..50).map(|n| format!("dir/note{n}.md")).collect();
        let names = Names::new(paths.clone(), vec![], vec![], vec![]);
        let mut recent = vec![None; paths.len()];
        recent[40] = Some(0);
        recent[7] = Some(1);
        let by_path = vec![paths[40].clone(), paths[7].clone()];
        let at = |rows: Vec<NameRow>| rows.iter().map(|r| r.at).collect::<Vec<_>>();
        for query in ["note", "note4", "dir"] {
            assert_eq!(
                at(names.rank(query.into(), by_path.clone())),
                fuzzy_rank(query.into(), paths.clone(), recent.clone()),
                "{query}"
            );
        }
        assert_eq!(at(names.rank(" ".into(), by_path)), [40, 7]);
        let recent = ["Nickname", "gone.md", "Nowhere/Ghost.md", "Nick notes.md"];
        let recent = recent.iter().map(|r| r.to_string()).collect();
        assert_eq!(at(super::tests::names().rank("".into(), recent)), [3, 1]);
    }
}
