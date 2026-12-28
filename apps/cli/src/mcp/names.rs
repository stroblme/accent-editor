//! What a word of a question names beside a whole path: a file by the tail of its path, a
//! declaration by its name and what is written before it, an enum's constant, which the index
//! keeps no row for, and a module by its path.

use std::collections::BTreeSet;

use accent_api::{CodeSymbol, SymbolKind};
use accent_core::code::{self, Lang};

use super::graph::closeness;
use super::{Shared, fail};

/// Files asked of the index for one name or path tail, and declarations of one name.
const LISTED: usize = 5_000;
const DECLARED: usize = 50;
/// Files of one name read for the question's other words.
const READ: usize = 100;
/// Places a name is written in, read for the enums it is a constant of.
const WRITTEN: usize = 1_000;

/// The languages whose enums hold constants of their own.
const ENUMS: [Lang; 5] = [Lang::Rust, Lang::Kotlin, Lang::Java, Lang::Script, Lang::C];

/// A word of the question that names declarations.
pub(super) struct Name {
    pub token: String,
    pub found: Vec<CodeSymbol>,
    /// How many of them, the first, are near enough the rest of the question to be followed.
    pub close: usize,
    /// Whether it may be a word as well, `Open` in a sentence.
    pub weak: bool,
}

/// What one name written as code is, `Index::backlinks`, `links_from`, `org::page`.
pub(super) enum Named {
    Declared(Vec<CodeSymbol>),
    /// The files of a module.
    Module(Vec<String>),
    Nothing,
}

/// Find what `name` is: a declaration, in the case it is written in where one is, the type or
/// the modules written before it holding it; else an enum's constant, looked for in every enum
/// only where the name is written as `code` is; else a module.
pub(super) fn find(s: &Shared, name: &str, code: bool) -> Result<Named, String> {
    let parts: Vec<&str> = name.split([':', '.']).filter(|p| !p.is_empty()).collect();
    let Some((bare, before)) = parts.split_last() else {
        return Ok(Named::Nothing);
    };
    let exact = |query: &str| -> Result<Vec<CodeSymbol>, String> {
        let found = s.vault.find_symbols(query, DECLARED).map_err(fail)?;
        let mut found: Vec<CodeSymbol> = (found.into_iter())
            .filter(|c| c.name.eq_ignore_ascii_case(bare) && s.shown(&c.rel_path))
            .collect();
        if found.iter().any(|c| c.name == *bare) {
            found.retain(|c| c.name == *bare);
        }
        Ok(found)
    };
    let mut found = exact(name)?;
    if found.is_empty() && !before.is_empty() {
        // A path is written in the case of what it names: `core::attachment` is no `Attachment`.
        found = exact(bare)?;
        found.retain(|c| c.name == **bare && under(before, &c.rel_path));
    }
    if found.is_empty() && (code || !before.is_empty()) {
        found = constants(s, before, bare)?;
    }
    if !found.is_empty() {
        return Ok(Named::Declared(found));
    }
    if before.is_empty() {
        return Ok(Named::Nothing);
    }
    let mut files = listed(s, bare)?;
    files.retain(|rel| {
        code::lang_of(rel).is_some()
            && module(rel).split_last().is_some_and(|(last, above)| {
                last.eq_ignore_ascii_case(bare) && follows(before, above)
            })
            && s.shown(rel)
    });
    Ok(match files.is_empty() {
        true => Named::Nothing,
        false => Named::Module(files),
    })
}

/// The shown files whose path ends in `tail`, `web.rs` or `bibliography/web.rs`, case aside.
pub(super) fn files(s: &Shared, tail: &str) -> Result<Vec<String>, String> {
    let tail = tail.trim_start_matches("./").to_lowercase();
    let mut files = listed(s, &tail)?;
    files.retain(|rel| {
        let rest = rel.to_lowercase();
        let rest = rest.strip_suffix(&tail);
        rest.is_some_and(|r| r.is_empty() || r.ends_with('/')) && s.shown(rel)
    });
    files.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    Ok(files)
}

/// Whether `path` is a folder with a shown file in it, by its whole path or the tail of it.
pub(super) fn is_folder(s: &Shared, path: &str) -> Result<bool, String> {
    let path = format!("{}/", path.trim_matches('/').to_lowercase());
    let holds = |rel: &String| format!("/{}", rel.to_lowercase()).contains(&format!("/{path}"));
    Ok(listed(s, &path)?
        .iter()
        .any(|rel| holds(rel) && s.shown(rel)))
}

/// `files`, those holding the most of `words` in their path or text first, the text of the first
/// [`READ`] alone, and how many hold as many as the first.
pub(super) fn nearest(s: &Shared, files: Vec<String>, words: &[String]) -> (Vec<String>, usize) {
    let held = |i: usize, rel: &str| {
        let text = match i < READ && !words.is_empty() {
            true => s.text(rel).map(|t| t.text).unwrap_or_default(),
            false => String::new(),
        };
        let text = format!("{rel}\n{text}").to_lowercase();
        words.iter().filter(|w| text.contains(w.as_str())).count()
    };
    let files = files.into_iter().enumerate();
    let mut files: Vec<(usize, String)> = files.map(|(i, f)| (held(i, &f), f)).collect();
    files.sort_by_key(|(held, _)| std::cmp::Reverse(*held));
    let best = files.first().map_or(0, |(held, _)| *held);
    let first = files.iter().filter(|(held, _)| *held == best).count();
    (files.into_iter().map(|(_, f)| f).collect(), first)
}

/// The files with `part` in their path, as the index lists them.
fn listed(s: &Shared, part: &str) -> Result<Vec<String>, String> {
    let query = format!("path:\"{}\"", part.replace('"', ""));
    let hits = s.vault.saved_search(&query, LISTED).map_err(fail)?;
    Ok(hits.into_iter().map(|h| h.rel_path).collect())
}

/// The names of the folders and the module a code file is: `crates/core/src/org/mod.rs` is
/// `crates`, `core`, `org`.
pub(super) fn module(rel: &str) -> Vec<&str> {
    let path = rel.rsplit_once('.').map_or(rel, |(path, _)| path);
    let mut names: Vec<&str> = path.split('/').filter(|n| *n != "src").collect();
    let root = match names.last().copied() {
        Some("mod" | "lib" | "main" | "__init__") => true,
        Some("index") => code::lang_of(rel) == Some(Lang::Script),
        _ => false,
    };
    names.truncate(names.len() - usize::from(root));
    names
}

/// Whether the file `rel` is in what a path writes `before` a name.
pub(super) fn under(before: &[&str], rel: &str) -> bool {
    follows(before, &module(rel))
}

/// Whether the names `before` stand in their order in `path`, a crate by its folder's name,
/// `accent_core` for `core`.
fn follows(before: &[&str], path: &[&str]) -> bool {
    let mut path = path.iter();
    before
        .iter()
        .filter(|b| !matches!(**b, "crate" | "self" | "super"))
        .all(|b| {
            path.any(|p| {
                let rest = b.to_lowercase();
                let rest = rest.strip_suffix(&p.to_lowercase());
                rest.is_some_and(|r| r.is_empty() || r.ends_with('_'))
            })
        })
}

/// The constants called `name` of the enums the path `before` names, or of any where it names
/// none: `Event::FileChanged` for `FileChanged`.
fn constants(s: &Shared, before: &[&str], name: &str) -> Result<Vec<CodeSymbol>, String> {
    let mut enums: Vec<CodeSymbol> = Vec::new();
    match before {
        [_, ..] => enums = types(s, before)?,
        [] if name.starts_with(char::is_uppercase) => {
            for lang in ENUMS {
                let found = s.vault.mentions(name, lang, false, WRITTEN).map_err(fail)?;
                enums.extend(found.into_iter().filter_map(|m| m.symbol));
            }
        }
        [] => {}
    }
    Ok(entries(s, enums.iter(), name))
}

/// The types the path `before` a name ends in.
fn types(s: &Shared, before: &[&str]) -> Result<Vec<CodeSymbol>, String> {
    let Some((ty, before)) = before.split_last() else {
        return Ok(Vec::new());
    };
    let ty = [ty.to_string()];
    let mut found = s.vault.symbols_named(&ty, "", DECLARED).map_err(fail)?;
    found.retain(|c| under(before, &c.rel_path) && s.shown(&c.rel_path));
    Ok(found)
}

/// The declarations called what `name` ends in, where the type before it has none of that name:
/// each `rename` for `Index::rename`, those nearest the type first.
pub(super) fn elsewhere(s: &Shared, name: &str) -> Result<Option<Name>, String> {
    let parts: Vec<&str> = name.split([':', '.']).filter(|p| !p.is_empty()).collect();
    let Some((bare, before)) = parts.split_last() else {
        return Ok(None);
    };
    let types = types(s, before)?;
    let Named::Declared(mut found) = find(s, bare, true)? else {
        return Ok(None);
    };
    let near = |c: &CodeSymbol| {
        let to = types.iter().map(|t| closeness(&t.rel_path, &c.rel_path));
        to.fold(0.0, f64::max)
    };
    found.sort_by(|a, b| near(b).total_cmp(&near(a)));
    Ok((!types.is_empty()).then(|| Name {
        token: bare.to_string(),
        close: found.len(),
        found,
        weak: false,
    }))
}

/// Where a name nothing declares is written, and the type it is a field of there.
pub(super) struct Written {
    pub rel: String,
    pub line: u32,
    pub of: Option<String>,
}

/// Where `name` is written, which nothing declares: in the code of the files declaring the type
/// before it, what a macro writes out among them, and else as one text in any of `holding`'s
/// files; and the longer names that begin with it there. A field is told by the `:` after it in its
/// type's body, and leaves out the other places.
pub(super) fn written(
    s: &Shared,
    name: &str,
    holding: impl Fn(&str) -> Result<Vec<String>, String>,
) -> Result<(Vec<Written>, BTreeSet<String>), String> {
    let parts: Vec<&str> = name.split([':', '.']).filter(|p| !p.is_empty()).collect();
    let (bare, before) = parts.split_last().unwrap_or((&name, &[]));
    let mut files: Vec<String> = Vec::new();
    for ty in types(s, before)? {
        if !files.contains(&ty.rel_path) {
            files.push(ty.rel_path);
        }
    }
    let typed = !files.is_empty();
    if !typed {
        files = holding(name)?;
    }
    let text = if typed { bare } else { name };
    let mut out: Vec<Written> = Vec::new();
    let mut longer = BTreeSet::new();
    for rel in files {
        let Ok(body) = s.text(&rel).map(|t| t.text) else {
            continue;
        };
        let lang = code::lang_of(&rel);
        let declared = s.vault.file_symbols(&rel).map_err(fail)?;
        let body = match lang.filter(|_| typed) {
            Some(lang) => code::mask_uses(lang, &body),
            None => body,
        };
        for (line, row) in (1..).zip(body.lines()) {
            let ident = |c: char| c.is_alphanumeric() || c == '_';
            let mut whole = None;
            for (i, _) in row
                .match_indices(text)
                .filter(|(i, _)| !row[..*i].ends_with(ident))
            {
                let after = &row[i + text.len()..];
                match after.split(|c| !ident(c)).next() {
                    Some("") | None => whole = whole.or(Some(after)),
                    Some(rest) if rest.ends_with('_') => {}
                    Some(rest) => _ = longer.insert(format!("{text}{rest}")),
                }
            }
            let Some(after) = whole else {
                continue;
            };
            let inner = declared
                .iter()
                .filter(|c| c.line <= line && line <= c.end_line);
            let of = inner.min_by_key(|c| c.end_line - c.line).filter(|c| {
                matches!(c.kind, SymbolKind::Struct | SymbolKind::Class)
                    && after.trim_start().starts_with(':')
                    && !after.trim_start().starts_with("::")
                    && before.last().is_none_or(|ty| c.name == *ty)
            });
            let (rel, of) = (rel.clone(), of.map(|c| c.name.clone()));
            out.push(Written { rel, line, of });
        }
    }
    if out.iter().any(|w| w.of.is_some()) {
        out.retain(|w| w.of.is_some());
    }
    Ok((out, longer))
}

/// The constants called `name` of the enums among `symbols`.
pub(super) fn entries<'a>(
    s: &Shared,
    symbols: impl Iterator<Item = &'a CodeSymbol>,
    name: &str,
) -> Vec<CodeSymbol> {
    let mut enums: Vec<&CodeSymbol> = Vec::new();
    for e in symbols.filter(|e| e.kind == SymbolKind::Enum) {
        if !enums.contains(&e) && s.shown(&e.rel_path) {
            enums.push(e);
        }
    }
    (enums.into_iter())
        .filter_map(|e| constant(s, e, name))
        .collect()
}

/// The constant `name` of the enum `of`, `None` where it has none: one of the entries its braces
/// hold, whatever attributes stand before it.
fn constant(s: &Shared, of: &CodeSymbol, name: &str) -> Option<CodeSymbol> {
    let text = s.text(&of.rel_path).ok()?.text;
    let masked = code::mask(code::lang_of(&of.rel_path)?, &text);
    let body = masked.get(of.byte_start as usize..of.byte_end as usize)?;
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    // How deep in brackets, whether an entry's name is still to come and an annotation's is being
    // read, and where the entry looked for starts and ends.
    let (mut depth, mut fresh, mut note) = (0, false, false);
    let (mut start, mut end) = (None, None);
    for (i, c) in body.char_indices() {
        note = c == '@' || note && (ident(c) || c == '.');
        match c {
            _ if note => continue,
            '{' | '(' | '[' => {
                depth += 1;
                fresh |= depth == 1 && c == '{';
            }
            '}' | ')' | ']' => depth -= 1,
            ',' | ';' if depth == 1 => fresh = c == ',',
            _ if depth == 1 && fresh && ident(c) => {
                let word = body[i..].split(|c| !ident(c)).next();
                fresh = false;
                start = (word == Some(name)).then_some(i);
                continue;
            }
            _ => continue,
        }
        if start.is_some() && (depth == 0 || depth == 1 && matches!(c, ',' | ';')) {
            end = Some(i);
            break;
        }
    }
    let (start, end) = (
        of.byte_start as usize + start?,
        of.byte_start as usize + end?,
    );
    let entry = text[start..end].trim_end();
    let line = |byte: usize| text[..byte].matches('\n').count() as u32 + 1;
    Some(CodeSymbol {
        rel_path: of.rel_path.clone(),
        kind: SymbolKind::Variant,
        name: name.to_string(),
        container: Some(of.name.clone()),
        byte_start: start as i64,
        byte_end: (start + entry.len()) as i64,
        line: line(start),
        end_line: line(start + entry.len()),
        signature: entry.split_whitespace().collect::<Vec<_>>().join(" "),
        test: of.test,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module is its folders' names and its own, and what is written before a name stands
    /// among them in order.
    #[test]
    fn a_path_before_a_name_is_found_among_a_files_folders() {
        assert_eq!(
            module("crates/core/src/org/mod.rs"),
            ["crates", "core", "org"]
        );
        assert_eq!(module("web.rs"), ["web"]);
        for (before, rel, is) in [
            (
                &["accent_pdf", "content"][..],
                "crates/pdf/src/content.rs",
                true,
            ),
            (&["crate", "org"], "crates/core/src/org/page.rs", true),
            (&["org", "core"], "crates/core/src/org/page.rs", false),
            (&["std", "fs"], "crates/core/src/fs.rs", false),
        ] {
            assert_eq!(under(before, rel), is, "{before:?} {rel}");
        }
    }
}
