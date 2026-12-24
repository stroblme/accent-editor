//! An entry made of a record that comes as JSON. Everything a service says is hostile until it is
//! one line of text that BibTeX and TeX read as nothing but text.
use super::{doi, invalid};
use crate::Result;
use crate::clip::line;
use serde_json::Value;
use std::collections::HashSet;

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

/// The entry of the book `isbn` in Open Library's answer `json`.
pub fn book(json: &str, isbn: &str) -> Result<String> {
    let books: Value = serde_json::from_str(json).map_err(|e| invalid(e.to_string()))?;
    let book = &books[format!("ISBN:{isbn}")];
    let text = |name: &str| plain(book[name].as_str().unwrap_or_default());
    let named = |of: &str| {
        let named = book[of].as_array().into_iter().flatten();
        named.map(|one| plain(one["name"].as_str().unwrap_or_default()))
    };
    let (title, subtitle) = (text("title"), text("subtitle"));
    if title.is_empty() {
        return Err(invalid("Open Library has no such ISBN"));
    }
    // It lists some authors twice, under two records of one name.
    let mut seen = HashSet::new();
    let authors = named("authors").filter(|name| seen.insert(name_words(name)));
    let date = text("publish_date");
    let mut numbers = date.split(|c: char| !c.is_ascii_digit());
    entry(
        "book",
        &[
            (
                "title",
                match subtitle.is_empty() {
                    true => title,
                    false => format!("{title}: {subtitle}"),
                },
            ),
            ("author", joined(authors.map(|name| junior_apart(&name)))),
            ("publisher", named("publishers").next().unwrap_or_default()),
            (
                "address",
                named("publish_places").next().unwrap_or_default(),
            ),
            (
                "year",
                numbers.find(|n| n.len() == 4).unwrap_or_default().into(),
            ),
            ("isbn", isbn.into()),
        ],
    )
}

/// What a name says of its generation, which one record of an author has and another leaves out.
const JUNIOR: [&str; 4] = ["jr", "sr", "ii", "iii"];

/// The words of `name` in any order and case, without a [`JUNIOR`].
fn name_words(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let words = name.split(|c: char| !c.is_alphanumeric());
    let mut words: Vec<String> = (words.filter(|w| !w.is_empty() && !JUNIOR.contains(w)))
        .map(str::to_string)
        .collect();
    words.sort();
    words
}

/// `George C. Clark Jr.` as BibTeX reads it, `Clark, Jr., George C.`.
fn junior_apart(name: &str) -> String {
    let words: Vec<&str> = name.split(' ').collect();
    match &words[..] {
        [given @ .., family, junior]
            if !given.is_empty()
                && !name.contains(',')
                && JUNIOR.contains(&junior.trim_end_matches('.').to_lowercase().as_str()) =>
        {
            format!("{family}, {junior}, {}", given.join(" "))
        }
        _ => name.to_string(),
    }
}

/// An entry to fill in, begun with what a PDF says of itself.
pub fn draft(title: &str, author: &str) -> String {
    let author = plain(author)
        .replace(" \\& ", " and ")
        .replace("; ", " and ");
    // A comma parts whole names; the one of `Doe, Ada` parts a name.
    let author = match author.split(", ").all(|name| name.contains(' ')) {
        true => author.replace(", and ", " and ").replace(", ", " and "),
        false => author,
    };
    format!(
        "@article{{new_reference,\n  title = {{{}}},\n  author = {{{author}}},\n  year = {{}},\n}}\n",
        plain(title)
    )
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
