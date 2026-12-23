//! An entry made of a record that comes as JSON. Everything a service says is hostile until it is
//! one line of text that BibTeX and TeX read as nothing but text.
use super::{doi, invalid};
use crate::Result;
use crate::clip::line;
use serde_json::Value;

/// The most of one value kept, and of an entry's names, the rest being BibTeX's `others`.
const LONGEST: usize = 1000;
const NAMES: usize = 200;

/// What a PubMed record gives: the DOI to ask for, or the entry where it has none.
#[derive(Debug, PartialEq)]
pub enum Pubmed {
    Doi(String),
    Entry(String),
}

/// The record NCBI's citation exporter gave as `json`, CSL's fields.
pub fn pubmed(json: &str) -> Result<Pubmed> {
    let record: Value = serde_json::from_str(json).map_err(|e| invalid(e.to_string()))?;
    let text = |name: &str| record[name].as_str().unwrap_or_default();
    if text("title").is_empty() {
        return Err(invalid("PubMed has no such record"));
    }
    if let Some(doi) = doi(text("DOI")) {
        return Ok(Pubmed::Doi(doi));
    }
    let names = |of: &str| {
        let names = record[of].as_array().into_iter().flatten();
        joined(names.map(|name| {
            let part = |of: &str| plain(name[of].as_str().unwrap_or_default());
            match (part("family"), part("suffix"), part("given")) {
                (family, ..) if family.is_empty() => format!("{{{}}}", part("literal")),
                (family, _, given) if given.is_empty() => format!("{{{family}}}"),
                (family, jr, given) if jr.is_empty() => format!("{family}, {given}"),
                (family, jr, given) => format!("{family}, {jr}, {given}"),
            }
        }))
    };
    let (kind, container) = match text("type") {
        "article-journal" => ("article", "journal"),
        "chapter" => ("incollection", "booktitle"),
        "book" => ("book", "series"),
        _ => ("misc", "howpublished"),
    };
    let year = &record["issued"]["date-parts"][0][0];
    let publisher = plain(text("publisher"));
    // An article's place is its journal's country, which no style prints.
    let place = if publisher.is_empty() {
        ""
    } else {
        text("publisher-place")
    };
    Ok(Pubmed::Entry(entry(
        kind,
        &[
            ("title", plain(text("title"))),
            ("author", names("author")),
            ("editor", names("editor")),
            (container, plain(text("container-title"))),
            ("publisher", publisher),
            ("address", plain(place)),
            (
                "year",
                (year.as_i64()).map_or_else(String::new, |y| y.to_string()),
            ),
            ("volume", plain(text("volume"))),
            ("number", plain(text("issue"))),
            ("pages", plain(text("page")).replace('-', "--")),
            ("eprint", plain(text("PMID"))),
            (
                "eprinttype",
                match text("PMID") {
                    "" => String::new(),
                    _ => "pubmed".into(),
                },
            ),
        ],
    )?))
}

/// The BibTeX of one entry with those of `fields` that are not empty, each value already
/// [`plain`]. Its key is made as it is reviewed.
fn entry(kind: &str, fields: &[(&str, String)]) -> Result<String> {
    let said = fields.iter().filter(|(_, value)| !value.is_empty());
    let fields: String = said
        .map(|(name, value)| format!("  {name} = {{{value}}},\n"))
        .collect();
    let text = format!("@{kind}{{reference,\n{fields}}}\n");
    match super::Library::parse(&text)?.entries.len() {
        1 => Ok(text),
        _ => Err(invalid("the record makes no BibTeX entry")),
    }
}

/// `names` as BibTeX lists them, one that holds an `and` kept whole by braces.
fn joined(names: impl Iterator<Item = String>) -> String {
    let whole = |name: String| match name.starts_with('{') || !name.to_lowercase().contains(" and ")
    {
        true => name,
        false => format!("{{{name}}}"),
    };
    let names = names
        .filter(|n| !matches!(n.as_str(), "" | "{}"))
        .map(whole);
    let mut names: Vec<String> = names.take(NAMES + 1).collect();
    if names.len() > NAMES {
        names[NAMES] = "others".into();
    }
    names.join(" and ")
}

/// `text` as one line of plain text in TeX: its markup and braces gone, TeX's own characters
/// escaped.
fn plain(text: &str) -> String {
    let mut text = line(text, LONGEST);
    for tag in ["i", "b", "u", "em", "strong", "sup", "sub"] {
        text = (text.replace(&format!("<{tag}>"), "")).replace(&format!("</{tag}>"), "");
    }
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '{' | '}' | '\\' => {}
            '&' | '%' | '$' | '#' | '_' => out.extend(['\\', c]),
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            c => out.push(c),
        }
    }
    out
}
