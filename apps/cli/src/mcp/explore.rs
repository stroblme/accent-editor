//! Answer vault questions with ranked file cards, quoted sections, links, and backlinks
//! within a character budget. Explicit paths, wikilinks, and tags select files; other
//! terms rank passages and linked neighbours.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::RangeInclusive;

use accent_api::{CodeSymbol, Read, SymbolKind};
use accent_core::code;
use accent_core::markdown::{LinkKind, is_tag_char};
use accent_core::note::Syntax;
use accent_core::notebook;
use accent_core::path::{self, FileType};
use memchr::{memchr_iter, memmem};
use rmcp::schemars;
use serde::Deserialize;

use super::graph::{self, Seed};
use super::names::{self, Name, Named};
use super::{Shared, fail, is_page_marker};

/// Default answer budget and allowed bounds for a requested budget.
const BUDGET: usize = 16_000;
const BUDGET_MIN: usize = 4_000;
const BUDGET_MAX: usize = 24_000;

/// Maximum search terms taken from a question.
const MAX_WORDS: usize = 16;
/// Top-ranked files read for passages, and those looked through for a folder's own.
const CANDIDATES: usize = 40;
const EVERY: usize = 5_000;
/// Passage length and maximum passages per card.
const PASSAGE: usize = 3;
const PASSAGES: usize = 6;
/// Characters past which a passage and a declaration's body weigh less.
const WORDY: f64 = 400.0;
const BODY: f64 = 1_500.0;
/// Limits for files named by a card or line and for likely cards.
const SHOWN: usize = 20;
const CARDED: usize = 6;
/// Top files whose links are followed for neighbours.
const SEEDS: usize = 8;
/// Maximum named declarations followed to callers and callees.
const WORD_SEEDS: usize = 3;
/// Callers whose code is shown where the question asks for them.
const CALLERS: usize = 6;
/// The share of the question a declaration holds to be followed as if the question named it.
const DESCRIBED: f64 = 0.5;
/// Declarations a card shows for what they hold, and what of the best one's share each holds.
const BEST: usize = 4;
const CLOSE: f64 = 0.85;
/// What of the best file's share a file holds at least to get a card.
const THIN: f64 = 0.6;
/// What a file named, by its path, a declaration, a phrase or its title, scores at least.
const SURE: f64 = 10.0;
/// Show sections up to this length, in lines and in characters, in full; show longer sections
/// around matching lines.
const WHOLE: usize = 40;
const WHOLE_CHARS: usize = 3_000;
const AROUND: usize = 2;
/// Lines shown for unmatched files and the head of long declarations.
const HEAD: usize = 8;
/// Show declarations up to this length in full, longer where the question names them or asks its
/// words of their file, including up to [`DOC`] preceding lines.
const SYMBOL: usize = 60;
const SYMBOL_NAMED: usize = 120;
const SYMBOL_ASKED: usize = 200;
const DOC: usize = 12;
/// Initial limits for outline lines, links, backlinks, and tags on each card.
const LIST: usize = 8;
const LIST_WHOLE: usize = 40;
/// Declarations and headings pointed at in each file of the closing list.
const POINTERS: usize = 4;
/// Files of one name or module shown, and those named beside them.
const NAMED: usize = 3;
const ALSO: usize = 8;
/// Line length limits: longer in a note, where a line is a paragraph, and for a match, which may
/// contain a data URI.
const LINE: usize = 300;
const NOTE_LINE: usize = 1_200;
const FOUND_LINE: usize = 2_000;

/// Words ignored when searching for files.
const STOP: &[&str] = &[
    "a", "about", "after", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for",
    "from", "has", "have", "how", "i", "if", "in", "into", "is", "it", "its", "me", "my", "not",
    "notes", "of", "on", "or", "our", "should", "so", "that", "the", "their", "then", "there",
    "these", "this", "those", "to", "was", "we", "were", "what", "when", "where", "which", "who",
    "why", "with", "would", "you",
];

/// A declaration's keyword, which makes a name of the word after it: `fn form`.
const KINDS: &[&str] = &[
    "class", "const", "def", "enum", "fn", "fun", "func", "macro", "mod", "struct", "trait",
];

/// Words that ask for the uses of a name beside them, `who calls links_from`.
const USES: &[&str] = &[
    "called",
    "caller",
    "callers",
    "calls",
    "referenced",
    "references",
    "usage",
    "usages",
    "used",
    "uses",
];

/// Words that ask what code does, which a function answers sooner than a type.
const ASKING: &[&str] = &["how", "what", "when", "where", "which", "who", "why"];

/// Those a name follows, whatever word it is, `who calls close or save`.
const CALLS: &[&str] = &["callers", "calls", "references", "usages", "uses"];

/// The start of a word asking for tests, or for the drills that `bench` folders hold.
const TESTS: &[&str] = &["test", "drill", "bench"];

#[derive(Deserialize, schemars::JsonSchema)]
pub(super) struct ExploreArgs {
    /// What to explore: a question in plain words, names, vault paths, `[[links]]`, `#tags` or a
    /// `"quoted phrase"`, found as one literal text, in any mix. A path beside words asks them of
    /// that file first, and `who calls name` lists its callers.
    query: String,
    /// Most characters to answer with, 4000 to 24000. When left out 16000, and 24000 for a path
    /// alone whose whole file fits.
    max_chars: Option<usize>,
    /// Use language-server call hierarchy, and a trait's implementations, for named
    /// declarations when available. This is more precise than name matching but can take up to
    /// 10 seconds on first use; fall back to names when the server is unavailable. Defaults to
    /// false.
    precise: Option<bool>,
}

/// Parsed question terms and explicit file references.
#[derive(Default)]
struct Query {
    /// The question as it is written, in lower case.
    whole: String,
    /// Files a path or a link names, in the question's order.
    pins: Vec<String>,
    /// Folders a path names, whose files are what is asked about.
    folders: Vec<String>,
    tags: Vec<String>,
    /// What to search for, a quoted phrase as one word.
    words: Vec<String>,
    /// The files holding a quoted phrase, and the lines it is on.
    quoted: Vec<(String, Option<u32>)>,
    /// The words that name declarations: `Index::backlinks`, `links_from`, `Vault`.
    names: Vec<Name>,
    /// Whether it is about the uses of those names: it asks for them, or names one or two
    /// declarations and nothing else.
    uses: bool,
    /// Whether it asks for them, `who calls links_from`.
    callers: bool,
    /// Whether it has words beside those names.
    plain: bool,
    /// Whether it is a list of words and no sentence.
    listed: bool,
    /// What stands above the answer: names that name nothing, and other files of a name.
    said: Vec<String>,
}

impl Query {
    fn pin(&mut self, rel: String) {
        if !self.pins.contains(&rel) {
            self.pins.push(rel);
        }
    }
}

/// Ranked files and their matches.
type Ranked = Vec<(String, Found)>;

/// Matches found in one file.
#[derive(Default)]
struct Found {
    score: f64,
    /// The share of the question its best passage holds, 0 where no word found it.
    best: f64,
    /// Lines holding a word.
    hits: usize,
    /// The 1-based lines of its best passages, the best first.
    lines: Vec<usize>,
    /// How many of them are the one passage shown of a note in an answer about code, 0 for all.
    brief: usize,
    /// Byte offsets of the headings holding one.
    headings: Vec<usize>,
    /// Those of the sections to show whole in a file the question names, in their order.
    titled: Vec<usize>,
    /// Number of top files linked to or from this file, when at least two.
    near: usize,
    /// Whether the question names it beside other words, which are then asked of it first.
    asked: bool,
    /// Whether a tag the question names is on it.
    tagged: bool,
    /// Whether it is in a folder the question names, or the question names none.
    inside: bool,
    title: Option<String>,
    /// The declarations in it to show: named in the question, or calling or called by one.
    symbols: Vec<CodeSymbol>,
    /// How many of them, the first, the question names.
    named: usize,
    /// The lines of the declarations that hold the most of the question, which its outline names.
    nearest: Vec<u32>,
}

pub(super) fn explore(s: &Shared, a: &ExploreArgs) -> Result<String, String> {
    let budget = a.max_chars.unwrap_or(BUDGET).clamp(BUDGET_MIN, BUDGET_MAX);
    let partial = s.ready.wait();
    let q = parse(s, &a.query)?;
    let mut out = format!("**Explore: {}**\n\n", a.query.trim());
    if let Some(at) = partial {
        out.push_str(&format!(
            "The index is still being built ({at} files), so this may be incomplete.\n\n"
        ));
    }

    for line in &q.said {
        out.push_str(&format!("{line}\n\n"));
    }

    // Files named and nothing else asked: their whole cards, alone where it is one.
    let files_alone = q.tags.is_empty() && q.words.is_empty();
    if let ([rel], true) = (q.pins.as_slice(), files_alone) {
        let room = budget.saturating_sub(out.len());
        let most = a
            .max_chars
            .map_or(BUDGET_MAX.saturating_sub(out.len()), |_| room);
        out.push_str(&card(s, rel, &Found::default(), (room, most), true)?);
        return Ok(out);
    }

    let (mut found, seeds) = rank(s, &q)?;
    for name in q.names.iter().filter(|n| !n.weak) {
        let others = (name.found.iter()).filter(|c| !seeds.iter().any(|s| graph::same(&s.sym, c)));
        let others = others.map(|c| format!("{}:{}", c.rel_path, c.line));
        if let Some(others) = few(others.collect()) {
            out.push_str(&format!(
                "`{}` is also declared at {others}.\n\n",
                name.token
            ));
        }
    }
    // The callers and callees of what the question names, shown in the files likeliest to get
    // a card.
    let carded: Vec<String> = found.iter().take(CARDED).map(|(r, _)| r.clone()).collect();
    // Half the answer at most for the uses of a name alone, the rest for the cards; less where the
    // callers are asked for, whose code the cards show.
    let room = match (q.callers, q.uses) {
        (true, _) => budget / 4,
        (_, true) => budget / 2,
        _ => 0,
    };
    let precise = a.precise.unwrap_or(false);
    let graph = graph::graph(s, &seeds, &q.words, &carded, room, precise)?;
    // Who calls it is answered by the callers' code, after the declaration's.
    let mut callers = 0;
    if q.callers && !graph.callers.is_empty() {
        let made = graph.callers.into_iter().take(CALLERS);
        let named = seeds.iter().map(|s| (s.sym.clone(), None));
        let mut first: Ranked = Vec::new();
        for (sym, line) in named.chain(made.map(|(c, line)| (c, Some(line as usize)))) {
            let at = first.iter().position(|(r, _)| *r == sym.rel_path);
            let at = at.unwrap_or_else(|| {
                let was = found.iter().position(|(r, _)| *r == sym.rel_path);
                let was = was.map(|i| found.remove(i).1).unwrap_or_default();
                let f = Found {
                    score: was.score.max(SURE),
                    lines: Vec::new(),
                    symbols: Vec::new(),
                    named: 0,
                    ..was
                };
                first.push((sym.rel_path.clone(), f));
                first.len() - 1
            });
            first[at].1.symbols.push(sym);
            first[at].1.named += usize::from(line.is_none());
            first[at].1.lines.extend(line);
        }
        callers = first.len();
        found.splice(0..0, first);
    } else {
        for sym in graph.glue {
            if let Some((_, f)) = found.iter_mut().find(|(r, _)| *r == sym.rel_path) {
                f.symbols.push(sym);
            }
        }
    }
    if found.is_empty() {
        out.push_str(
            "Nothing in the vault answers to this. Try other words, a path, a [[link]] or a \
             #tag, or search_notes for an exact phrase.\n",
        );
        return Ok(out);
    }
    out.push_str(&format!("{}, best first.\n\n", count(found.len(), "file")));
    out.push_str(&graph.summary);
    let asked = found.iter().filter(|(_, f)| f.asked).count();
    // Cards in rank order while they fit beside a line for each of the files after them, which
    // the first card that does not fit leaves to that list.
    let cap = (budget / 4).max(2_000);
    let (mut rest, mut full) = (Vec::new(), false);
    let best = found.iter().filter(|(_, f)| f.inside).map(|(_, f)| f.best);
    let best = best.fold(0.0, f64::max);
    for (i, (rel, f)) in found.iter().enumerate() {
        let room = budget.saturating_sub(out.len() + 80 * (found.len() - i - 1).min(10));
        // One that holds little of the question beside the best, is in none of its folders or no
        // caller of the only name it asks the callers of, or is a note where it asks for callers,
        // is pointed at.
        let followed = seeds.iter().any(|s| s.sym.rel_path == *rel);
        let sure = f.score >= SURE || f.near > 0 || f.tagged || followed;
        let aside = i >= callers && callers > 0 && (!q.plain || outlined(rel)) && !f.asked;
        let thin = aside || !sure && (!f.inside || f.best < THIN * best);
        if !full && !thin && room >= 1_000 {
            let whole = files_alone && i < q.pins.len();
            let cap = match whole {
                true => room / (q.pins.len() - i),
                // What the question asks of a file it names comes before what others hold.
                false if f.asked => cap.max(3 * budget / 4 / asked).min(room),
                false => cap.min(room),
            };
            let most = if whole { cap } else { room };
            let card = card(s, rel, f, (cap, most), whole)?;
            if card.len() <= room {
                out.push_str(&card);
                continue;
            }
        }
        full |= !thin;
        rest.push((rel, f));
    }
    if !rest.is_empty() {
        out.push_str("**Also relevant** (explore a path or a name for more)\n\n");
        // A file the question's words found in no declaration or heading is left out, unless it
        // is a note or a PDF, whose words are what it holds.
        let mut words_only = 0;
        for (rel, f) in rest {
            let at = pointers(s, rel, f)?;
            let read = outlined(rel) || path::file_type(rel) == FileType::Pdf;
            if at.is_empty() && f.near == 0 && !f.tagged && !q.pins.contains(rel) && !read {
                words_only += 1;
                continue;
            }
            // Any other file's title is its name.
            let title = match &f.title {
                Some(t) if outlined(rel) => format!(" — {t}"),
                _ => String::new(),
            };
            let why = match (at.is_empty(), f.hits, f.near) {
                (false, _, _) => format!(": {}", at.join(", ")),
                (true, 0, 0) => String::new(),
                (true, 0, near) => format!(" (linked with {near} of these)"),
                (true, hits, _) => format!(" ({})", count(hits, "hit")),
            };
            let line = format!("- `{rel}`{title}{why}\n");
            if out.len() + line.len() > budget {
                break;
            }
            out.push_str(&line);
        }
        if words_only > 0 {
            let line = format!(
                "+{} holding the words alone: search_notes finds the lines\n",
                count(words_only, "file")
            );
            if out.len() + line.len() <= budget {
                out.push_str(&line);
            }
        }
    }
    Ok(out)
}

/// Where to look next in a file no card shows, each with its line: the declarations the question
/// reaches or its words are found in, or the sections, then the headings holding its words.
fn pointers(s: &Shared, rel: &str, f: &Found) -> Result<Vec<String>, String> {
    let declared = match code::lang_of(rel) {
        Some(_) => s.vault.file_symbols(rel).map_err(fail)?,
        None => Vec::new(),
    };
    let holding = f.lines.iter().filter_map(|&n| {
        let n = n as u32;
        let inner = declared.iter().filter(|c| c.line <= n && n <= c.end_line);
        inner.min_by_key(|c| c.end_line - c.line)
    });
    let mut out: Vec<String> = Vec::new();
    for c in f.symbols.iter().chain(holding) {
        let at = format!("`{}`:{}", graph::label(c), c.line);
        if !out.contains(&at) {
            out.push(at);
        }
    }
    out.extend(sections(s, rel, &f.lines));
    let heads = s.lines(f.headings.iter().map(|&b| (rel.to_string(), b)));
    for (_, line, text) in heads {
        let name = text.trim_start_matches(['#', '*']).trim();
        let named = |o: &String| o.rsplit_once(':').is_some_and(|(n, _)| n == name);
        if !out.iter().any(named) {
            out.push(format!("{name}:{line}"));
        }
    }
    let more = out.len().saturating_sub(POINTERS);
    out.truncate(POINTERS);
    out.extend((more > 0).then(|| format!("+{more}")));
    Ok(out)
}

/// The sections of a note `lines` are in, each once with the first of them in it.
fn sections(s: &Shared, rel: &str, lines: &[usize]) -> Vec<String> {
    let text = match outlined(rel) && !lines.is_empty() {
        true => s.text(rel).map(|t| t.text).unwrap_or_default(),
        false => return Vec::new(),
    };
    let headings = Syntax::of(rel).analyze(&text).headings;
    let starts: Vec<usize> = (headings.iter())
        .map(|h| text[..h.range.start].matches('\n').count() + 1)
        .collect();
    let mut seen = HashSet::new();
    (lines.iter())
        .filter_map(|n| Some((starts.partition_point(|at| at <= n).checked_sub(1)?, n)))
        .filter(|(i, _)| seen.insert(*i))
        .map(|(i, n)| format!("{}:{n}", headings[i].text))
        .collect()
}

/// Parse explicit paths, `[[links]]`, and `#tags`; search the remaining significant words.
/// A path with spaces may be the whole question or enclosed in backticks. Several words in double
/// quotes are one phrase and no names, unless no file shown holds it.
fn parse(s: &Shared, query: &str) -> Result<Query, String> {
    let whole = query.trim().trim_matches(['`', '"', '\'']);
    let mut q = Query {
        whole: whole.trim_end_matches(['?', '.']).to_lowercase(),
        ..Query::default()
    };
    if is_file(s, whole) {
        q.pins.push(whole.to_string());
        return Ok(q);
    }
    let mut rest = String::new();
    let mut text = query;
    while let Some(open) = text.find("[[") {
        rest.push_str(&text[..open]);
        let after = &text[open + 2..];
        let Some(close) = after.find("]]") else {
            text = after;
            break;
        };
        let link = after[..close].split('|').next().unwrap_or_default();
        let target = link.split('#').next().unwrap_or_default().trim();
        if let Some(rel) = s.vault.follow(target).map_err(fail)?
            && s.shown(&rel)
        {
            q.pin(rel);
        }
        text = &after[close + 2..];
    }
    rest.push_str(text);
    let mut words = String::new();
    let mut ticked: Vec<&str> = Vec::new();
    for (i, part) in rest.split('`').enumerate() {
        match i % 2 == 1 && is_file(s, part.trim()) {
            true => q.pin(part.trim().to_string()),
            false => words.extend([part, " "]),
        }
        if i % 2 == 1 {
            ticked.push(part.trim().trim_end_matches("()"));
        }
    }
    let mut tokens: Vec<&str> = Vec::new();
    for (i, part) in words.split('"').enumerate() {
        let phrase = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if i % 2 == 1 && phrase.contains(' ') {
            let held = holding(s, &phrase)?;
            if !held.is_empty() {
                q.words.push(phrase.to_lowercase());
                q.quoted.extend(held);
                continue;
            }
        }
        let bare = part.split_whitespace().map(|t| {
            t.trim_start_matches(['\'', '(', '*', '&'])
                .trim_end_matches(['\'', ',', ';', '!', '?', '*', '.', ':', ')'])
                .trim_end_matches("()")
        });
        tokens.extend(bare.filter(|t| !t.is_empty()));
    }
    // `Callers of …` at the start of a question.
    if let [first, _, ..] = tokens.as_mut_slice()
        && let Some(word) = USES.iter().find(|w| w.eq_ignore_ascii_case(first))
    {
        *first = word;
    }
    // A few words with nothing to say between them may be names, however they are written, and one
    // alone is; beside a phrase only the capitalised may, the others saying what it is. In a list
    // with a name written as code in it, a capitalised word is one too, as it is alone between two
    // commas of a longer question.
    let said = |t: &str| tokens.len() == 1 || !STOP.contains(&t.to_lowercase().as_str());
    let words = tokens.iter().filter(|t| said(t) && !USES.contains(t));
    let words = words.count();
    let few_words = words <= 3;
    // `callers of close` names `close`; what more words ask of a use is a question like any other.
    let asked = words == 1 && tokens.iter().any(|t| USES.contains(t));
    let mut called: Vec<usize> = Vec::new();
    for (i, _) in tokens.iter().enumerate().filter(|(_, t)| CALLS.contains(t)) {
        called.push(i + 1 + usize::from(tokens.get(i + 1) == Some(&"of")));
        while let Some(at) = called.last().filter(|&&i| tokens.get(i + 1) == Some(&"or")) {
            called.push(at + 2);
        }
    }
    let listed = asked || tokens.iter().all(|t| said(t));
    let coded = tokens.iter().any(|t| codey(t));
    // The files that the tail of a path or a module's name is, and what names nothing.
    let mut files: Vec<(&str, Vec<String>)> = Vec::new();
    let (mut undeclared, mut unfound) = (Vec::new(), Vec::new());
    let mut written: Vec<(String, Option<u32>)> = Vec::new();
    let mut plain = false;
    for (i, &token) in tokens.iter().enumerate() {
        if asked && (USES.contains(&token) || !said(token)) {
            continue;
        }
        // An org keyword, `#+caption`, is a word.
        if let Some(tag) = token
            .strip_prefix('#')
            .filter(|t| t.starts_with(is_tag_char))
        {
            q.tags.push(tag.to_string());
            continue;
        }
        if token.contains(['/', '.']) && !token.contains("::") {
            if is_file(s, token) {
                q.pin(token.to_string());
                continue;
            }
            let found = names::files(s, token)?;
            if !found.is_empty() {
                files.push((token, found));
                continue;
            }
            if names::is_folder(s, token)? {
                q.folders.push(token.to_string());
                continue;
            }
        }
        // An extension, `.ipynb`, is a word and no file's name.
        let ext = token
            .strip_prefix('.')
            .filter(|e| e.chars().all(char::is_alphanumeric));
        let token = ext.filter(|_| named_file(token)).unwrap_or(token);
        let before = i.checked_sub(1).map_or("", |i| tokens[i]);
        let kind = KINDS.contains(&before);
        // One written as code is expected to be declared.
        let code = codey(token) || ticked.contains(&token);
        let used = called.contains(&i) && said(token);
        let capital = token.starts_with(char::is_uppercase);
        // `PDF` beside other words is what they are about, not the constant some file calls so.
        let short = !token.contains(char::is_lowercase);
        let strong = code
            || used
            || words == 1
            || !short && coded && capital && query.split(',').any(|item| item.trim() == token)
            || !short && listed && coded && (capital || few_words)
            || !short && few_words && !listed && i > 0 && capital;
        let name = (token.chars()).all(|c| c.is_alphanumeric() || "_:.".contains(c))
            && (code
                || kind
                || used
                || capital && (i > 0 || listed)
                || few_words && listed && q.quoted.is_empty());
        if name && !q.names.iter().any(|n| n.token == token) {
            match names::find(s, token, code)? {
                // A word that only another case of it is declared as is a word.
                Named::Declared(found)
                    if (used || capital && words > 1)
                        && !code
                        && found.iter().all(|c| c.name != token) => {}
                Named::Declared(mut found) => {
                    let of = found.iter().any(|c| is_kind(c.kind, before));
                    if kind && of {
                        found.retain(|c| is_kind(c.kind, before));
                        q.words.retain(|w| w != before);
                    }
                    if code || capital || strong || kind && of {
                        q.names.push(Name {
                            token: token.to_string(),
                            close: found.len(),
                            found,
                            weak: !(strong || kind && of),
                        });
                    }
                }
                Named::Module(found) => {
                    files.push((token, found));
                    continue;
                }
                Named::Nothing if named_file(token) => unfound.push(token),
                Named::Nothing if code => {
                    let (at, longer) = names::written(s, token, |text| {
                        let mut files: Vec<String> = Vec::new();
                        for (rel, _) in holding(s, text)? {
                            if !files.contains(&rel) {
                                files.push(rel);
                            }
                        }
                        Ok(files)
                    })?;
                    // `a.rs:1,12, b.rs:7`.
                    let mut places: Vec<String> = Vec::new();
                    for (i, w) in at.iter().enumerate() {
                        match (places.last_mut(), &w.of) {
                            (_, Some(ty)) => {
                                places.push(format!("a field of `{ty}` at {}:{}", w.rel, w.line));
                            }
                            (Some(last), _) if at[i - 1].rel == w.rel => {
                                last.push_str(&format!(",{}", w.line));
                            }
                            _ => places.push(format!("{}:{}", w.rel, w.line)),
                        }
                    }
                    let field = at.iter().any(|w| w.of.is_some());
                    let is = if field {
                        ""
                    } else {
                        "no declaration, and is written at "
                    };
                    let longer = longer.into_iter().map(|n| format!("`{n}`")).collect();
                    match (few(places), few(longer)) {
                        (Some(places), _) => q.said.push(format!("`{token}` is {is}{places}.")),
                        (_, Some(longer)) => q.said.push(format!("`{token}` begins {longer}.")),
                        _ => {
                            undeclared.push(token);
                            q.names.extend(names::elsewhere(s, token)?);
                        }
                    }
                    written.extend(at.into_iter().map(|w| (w.rel, Some(w.line))));
                }
                Named::Nothing => {}
            }
        } else if token.contains('/') && named_file(token) {
            unfound.push(token);
        }
        let whole = |rest: &str| rest.is_empty() || rest.ends_with([':', '.']);
        let named = |n: &Name| token.strip_suffix(n.token.as_str()).is_some_and(whole);
        plain |= said(token) && !USES.contains(&token) && !q.names.iter().any(named);
        // `Index::backlinks` is searched for as its two words.
        for part in token.split("::").flat_map(|p| p.split('.')) {
            let word = match codey(token) || USES.contains(&part) {
                true => part.to_lowercase(),
                false => stem(&part.to_lowercase()).to_string(),
            };
            if word.chars().count() > 1 && said(part) && !q.words.contains(&word) {
                q.words.push(word);
            }
        }
    }
    q.words.truncate(MAX_WORDS);
    // A few types in a row, `Shape Area`, each spelt as it is declared.
    let types = |n: &Name| {
        n.token.starts_with(char::is_uppercase) && n.found.iter().any(|c| c.name == n.token)
    };
    if listed && few_words && q.names.len() == words && q.names.iter().all(types) {
        q.names.iter_mut().for_each(|n| n.weak = false);
    }
    q.plain = plain;
    q.listed = listed;
    let used = tokens.iter().any(|t| USES.contains(t));
    let alone = q.names.len() <= 2 && !plain && files.is_empty() && q.quoted.is_empty();
    let alone = alone && q.pins.is_empty() && q.tags.is_empty();
    q.uses = q.names.iter().any(|n| !n.weak) && (used || alone);
    q.callers = q.uses && used;
    if q.uses {
        q.words.retain(|w| !USES.contains(&w.as_str()));
    }
    q.quoted.extend(written);
    for (what, names) in [
        ("Nothing is declared as", undeclared),
        ("No file is called", unfound),
    ] {
        if !names.is_empty() {
            q.said.push(format!("{what} `{}`.", names.join("`, `")));
        }
    }
    for (name, found) in files {
        let (found, first) = match found.len() {
            1 => (found, 1),
            _ => names::nearest(s, found, &q.words),
        };
        let (shown, others) = found.split_at(first.min(NAMED));
        shown.iter().for_each(|rel| q.pin(rel.clone()));
        if let Some(others) = few(others.iter().map(|rel| format!("`{rel}`")).collect()) {
            q.said.push(format!("`{name}` is also {others}."));
        }
    }
    nearest_first(&mut q);
    Ok(q)
}

/// The first [`ALSO`] of `others` and how many more there are, `None` for none.
fn few(mut others: Vec<String>) -> Option<String> {
    let more = others.len().saturating_sub(ALSO);
    others.truncate(ALSO);
    let more = match more {
        0 => String::new(),
        n => format!(" +{n}"),
    };
    (!others.is_empty()).then(|| format!("{}{more}", others.join(", ")))
}

/// Put the declarations of each name nearest the rest of the question first: in or near the files
/// and in the folders it names, near those of its other names, one that names few the most, and
/// with its words in their path. Those less than half as near as the first are not followed.
fn nearest_first(q: &mut Query) {
    let near = |i: usize, c: &CodeSymbol| -> f64 {
        let to = |rel: &str| graph::closeness(rel, &c.rel_path);
        let pins: f64 = q.pins.iter().map(|rel| to(rel)).sum();
        let others = q.names.iter().enumerate().filter(|(j, _)| *j != i);
        let others = others.map(|(_, n)| {
            let nearest = n.found.iter().map(|o| to(&o.rel_path)).fold(0.0, f64::max);
            nearest / n.found.len() as f64
        });
        let own = q.names[i].token.to_lowercase();
        let path = c.rel_path.to_lowercase();
        let words = q
            .words
            .iter()
            .filter(|w| !own.contains(*w) && path.contains(*w));
        let inside = !q.folders.is_empty() && in_any(&q.folders, &c.rel_path);
        let inside = if inside { 2.0 } else { 0.0 };
        pins + inside + others.sum::<f64>() + 0.25 * words.count() as f64
    };
    let ranked: Vec<(Vec<CodeSymbol>, usize)> = (q.names.iter().enumerate())
        .map(|(i, name)| {
            let mut found: Vec<(f64, &CodeSymbol)> =
                name.found.iter().map(|c| (near(i, c), c)).collect();
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            let best = found.first().map_or(0.0, |(near, _)| *near);
            let close = found.iter().filter(|(near, _)| *near >= 0.5 * best).count();
            (found.into_iter().map(|(_, c)| c.clone()).collect(), close)
        })
        .collect();
    for (name, (found, close)) in q.names.iter_mut().zip(ranked) {
        (name.found, name.close) = (found, close);
    }
}

/// Whether `rel` is under one of `folders`, each a path from the vault's root or the tail of one;
/// where there is none, everything is.
fn in_any(folders: &[String], rel: &str) -> bool {
    let rel = format!("/{}", rel.to_lowercase());
    let under = |f: &String| rel.contains(&format!("/{}/", f.trim_matches('/').to_lowercase()));
    folders.is_empty() || folders.iter().any(under)
}

/// Whether a declaration of `kind` is one the keyword `word` declares.
fn is_kind(kind: SymbolKind, word: &str) -> bool {
    match word {
        "fn" | "def" | "fun" | "func" => kind.callable(),
        _ => kind.label() == word,
    }
}

/// Whether a word reads as a file's name, `web.rs` or `notes/plan.md`, rather than as a name in
/// one.
fn named_file(token: &str) -> bool {
    let name = token.rsplit('/').next().unwrap_or(token);
    name.contains('.')
        && !name.contains("::")
        && (code::lang_of(name).is_some() || path::file_type(name) != FileType::Other)
}

/// The shown files holding `phrase` as `search_notes` reads it, best first, a row for each of the
/// at most five places listed of a file.
fn holding(s: &Shared, phrase: &str) -> Result<Vec<(String, Option<u32>)>, String> {
    let query = format!("\"{phrase}\"");
    let hits = s.first_shown(
        5 * SHOWN,
        |n| s.vault.saved_search(&query, n).map_err(fail),
        |h| &h.rel_path,
    )?;
    Ok(hits.into_iter().map(|h| (h.rel_path, h.line)).collect())
}

/// A word without the ending a question gives it, `ebook` of "ebook's", `chang` of "changing", as
/// files are searched for the start of a word.
fn stem(word: &str) -> &str {
    let word = word.trim_end_matches("'s").trim_end_matches("’s");
    [("ment", 5), ("ing", 4), ("ed", 4), ("s", 3)]
        .iter()
        .find_map(|(end, least)| {
            let rest = word.strip_suffix(end)?;
            (rest.chars().count() >= *least && !word.ends_with("ss")).then_some(rest)
        })
        .unwrap_or(word)
}

/// How many words `heading` has that a question asks with, `None` where it has any other.
fn named_words(heading: &str, words: &[String]) -> Option<usize> {
    let heading = heading.to_lowercase();
    let mut said = (heading.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && !STOP.contains(w));
    let asked = |w: &str| words.iter().any(|q| q == stem(w));
    said.try_fold(0, |n, w| asked(w).then_some(n + 1))
        .filter(|&n| n > 0)
}

/// Whether a term has code syntax, such as `links_from`, `Index::backlinks`, or `camelCase`; an
/// abbreviation, `HTML`, has none.
fn codey(token: &str) -> bool {
    if token.chars().all(char::is_uppercase) {
        return false;
    }
    let inner = |c: char| token.trim_end_matches(c).contains(c);
    token.contains('_')
        || token.contains("::")
        || inner('.')
        || token.chars().skip(1).any(char::is_uppercase)
}

/// Whether `rel` names a vault file pinned by an explicit path.
fn is_file(s: &Shared, rel: &str) -> bool {
    s.inside(rel).is_ok() && s.vault.resolve(rel).is_ok_and(|p| p.is_file())
}

/// Return up to [`SHOWN`] ranked files and the declarations named.
fn rank(s: &Shared, q: &Query) -> Result<(Ranked, Vec<Seed>), String> {
    let mut found: HashMap<String, Found> = HashMap::new();
    let mut cache: HashMap<String, bool> = HashMap::new();
    let mut shown = |rel: &str| *cache.entry(rel.to_string()).or_insert_with(|| s.shown(rel));

    for (i, rel) in q.pins.iter().enumerate() {
        let e = found.entry(rel.clone()).or_default();
        e.score += 100.0 - i as f64;
        e.asked = !q.words.is_empty();
        if e.asked && code::lang_of(rel).is_some() {
            // Its declarations the words name, in the words' order.
            let declared = s.vault.file_symbols(rel).map_err(fail)?;
            for word in &q.words {
                let named = declared.iter().filter(|c| c.name.to_lowercase() == *word);
                e.symbols.extend(named.cloned());
            }
        }
        if e.asked && q.listed && outlined(rel) {
            // Its sections every word of whose heading is one of them, the longest named first. A
            // sentence has such words by the way (`how does a note share a PDF`).
            let text = s.text(rel).map(|t| t.text).unwrap_or_default();
            let headings = Syntax::of(rel).analyze(&text).headings.into_iter();
            let mut named: Vec<(usize, usize)> = headings
                .filter_map(|h| Some((named_words(&h.text, &q.words)?, h.range.start)))
                .collect();
            named.sort_by_key(|(words, _)| std::cmp::Reverse(*words));
            e.titled = named.into_iter().map(|(_, start)| start).collect();
        }
    }
    // A declaration named comes right after a file named.
    let mut seeds = graph::seeds(&q.names, false);
    for (i, seed) in seeds.iter().enumerate() {
        let e = found.entry(seed.sym.rel_path.clone()).or_default();
        e.score += 50.0 - 0.01 * i as f64;
        e.symbols.push(seed.sym.clone());
        e.named = e.symbols.len();
    }
    // The declarations that a word of the question may name, or that its words make the name of,
    // `settle_index` for "settle the index", say only which files to read: what a name, its path
    // and its doc comment hold of the question together is what ranks it ([`passages`]).
    let mut named: Vec<String> = Vec::new();
    if !q.words.is_empty() {
        let single: Vec<String> = q
            .words
            .iter()
            .filter(|w| !w.contains(' '))
            .cloned()
            .collect();
        let by_words = s.vault.symbols_by_words(&single, 12).map_err(fail)?;
        let weak = graph::seeds(&q.names, true).into_iter().map(|s| s.sym);
        for sym in weak.chain(by_words.into_iter().map(|(c, _)| c)) {
            if shown(&sym.rel_path) && !named.contains(&sym.rel_path) {
                named.push(sym.rel_path);
            }
        }
    }
    for tag in &q.tags {
        for f in s.vault.files_with_tag(tag).map_err(fail)? {
            if shown(&f.rel_path) {
                let e = found.entry(f.rel_path).or_default();
                e.score += 1.0;
                e.tagged = true;
                e.title = f.title;
            }
        }
    }

    if !q.words.is_empty() {
        // The files the words rank highest, each scored again by its best passage; those in the
        // folders named first, however many rank before them.
        let most = if q.folders.is_empty() {
            CANDIDATES
        } else {
            EVERY
        };
        let mut ranked = s.vault.rank_files(&q.words, most).map_err(fail)?;
        ranked.sort_by_key(|(rel, _)| !in_any(&q.folders, rel));
        ranked.truncate(CANDIDATES);
        let tests = for_tests(&q.words);
        let mut candidates: Vec<String> = Vec::new();
        for (rel, title) in ranked {
            if shown(&rel) {
                let e = found.entry(rel.clone()).or_default();
                let less = if drill(&rel) && !tests { 0.25 } else { 0.5 };
                e.score += less / (1.0 + candidates.len() as f64 / 4.0);
                e.title = title;
                candidates.push(rel);
            }
        }
        // The note whose title is the question comes before those, which words that many files hold
        // may rank it behind or leave it out of.
        let whole = std::slice::from_ref(&q.whole);
        for (rel, title) in s.vault.rank_files(whole, CANDIDATES).map_err(fail)? {
            let is = title.as_ref().is_some_and(|t| t.to_lowercase() == q.whole);
            if shown(&rel) && (is && outlined(&rel) || candidates.contains(&rel)) {
                let e = found.entry(rel.clone()).or_default();
                // One that holds it as one text is likelier than one that holds its words.
                e.score += if is && outlined(&rel) { SURE } else { 0.5 };
                e.title = title;
                if !candidates.contains(&rel) {
                    candidates.push(rel);
                }
            }
        }
        // One holding a phrase quoted comes after a declaration named, ahead of the others.
        let mut quoted = HashSet::new();
        for (rel, line) in &q.quoted {
            let e = found.entry(rel.clone()).or_default();
            e.lines.extend(line.map(|n| n as usize));
            if quoted.insert(rel) {
                e.score += 30.0;
                if !candidates.contains(rel) {
                    candidates.push(rel.clone());
                }
            }
        }
        for rel in named {
            if !candidates.contains(&rel) {
                found.entry(rel.clone()).or_default();
                candidates.push(rel);
            }
        }
        // Those the question describes are followed as ones it names, where it names nothing, but
        // for one whose name is a plain word, `end`, which is written everywhere.
        let held = passages(s, q, &candidates, &mut found)?;
        if seeds.is_empty() && q.quoted.is_empty() && q.pins.is_empty() {
            let best = held.into_iter().map(|(_, sym)| sym);
            let best = best.filter(|c| in_any(&q.folders, &c.rel_path));
            let telling = best.take(WORD_SEEDS).filter(|c| codey(&c.name));
            seeds.extend(telling.map(|sym| Seed { sym, named: false }));
            for Seed { sym, .. } in seeds.iter().rev() {
                let e = found.entry(sym.rel_path.clone()).or_default();
                e.symbols.insert(0, sym.clone());
            }
        }
        for h in s.vault.headings_matching(&q.words, 100).map_err(fail)? {
            if shown(&h.rel_path) {
                let e = found.entry(h.rel_path).or_default();
                e.score += 0.5 * h.words as f64 / q.words.len() as f64;
                e.headings.push(h.byte_start as usize);
                if h.words >= q.words.len() && e.titled.is_empty() {
                    e.titled.push(h.byte_start as usize);
                }
            }
        }
    }

    // The neighbours of the best files: one linked to or from two of them is part of the
    // answer, found or not.
    let mut best: Vec<(&String, f64)> = found.iter().map(|(rel, f)| (rel, f.score)).collect();
    best.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut near: HashMap<String, HashSet<String>> = HashMap::new();
    for (rel, _) in best.into_iter().take(SEEDS) {
        let out = s.vault.links_from(rel).map_err(fail)?;
        let to = out.into_iter().filter_map(|l| l.path);
        let from = s.vault.backlinks(rel).map_err(fail)?;
        for other in to.chain(from.into_iter().map(|b| b.src_rel_path)) {
            if &other != rel {
                near.entry(other).or_default().insert(rel.clone());
            }
        }
    }
    // A file no word, tag or path found stays below every one that was.
    for (rel, seeds) in near {
        if seeds.len() >= 2 && shown(&rel) {
            let e = found.entry(rel).or_default();
            let weight = if e.hits > 0 || e.score >= 1.0 {
                0.3
            } else {
                0.05
            };
            e.score += weight * seeds.len() as f64;
            e.near = seeds.len();
        }
    }

    let mut found: Ranked = found.into_iter().collect();
    for (rel, f) in &mut found {
        f.inside = in_any(&q.folders, rel);
        f.score += if f.inside { SURE / 2.0 } else { 0.0 };
    }
    found.sort_by(|a, b| {
        (b.1.score.total_cmp(&a.1.score))
            .then(b.1.hits.cmp(&a.1.hits))
            .then_with(|| a.0.cmp(&b.0))
    });
    found.truncate(SHOWN);
    Ok((found, seeds))
}

/// Score candidates by the share of the question they hold in one place, the rarer of its words
/// weighing more: in [`PASSAGE`] lines, or in a declaration, its name counting twice and a long
/// body less, each with the file's path. Retain the lines and the declarations of the best places,
/// and return the declarations whose name and doc comment hold [`DESCRIBED`] of the question, the
/// best first. A test or a drill weighs half what the code it tests does, unless the question asks
/// for one, and what does nothing, a type or a const, less where it asks how or who.
fn passages(
    s: &Shared,
    q: &Query,
    candidates: &[String],
    found: &mut HashMap<String, Found>,
) -> Result<Vec<(f64, CodeSymbol)>, String> {
    let words = &q.words;
    let asking = q.whole.split(' ').any(|w| ASKING.contains(&w));
    let weight = s.vault.word_weights(words).map_err(fail)?;
    // By the root of it, so that several words together say more than a rare one alone, and one
    // that every file holds still something.
    let weight: Vec<f64> = weight.iter().map(|w| w.max(0.1).sqrt()).collect();
    let total: f64 = weight.iter().sum();
    let share = |m: u32| -> f64 {
        let held = (0..words.len()).filter(|i| m & (1 << i) != 0);
        held.map(|i| weight[i]).sum::<f64>() / total
    };
    let for_tests = for_tests(words);
    let mut described: Vec<(f64, CodeSymbol)> = Vec::new();
    // The best score of a code file and of a note, and how many lines each note's best passage has.
    let (mut code, mut prose) = (0.0, 0.0);
    let mut entries: Vec<(&String, usize)> = Vec::new();
    for rel in candidates {
        let pdf = path::file_type(rel) == FileType::Pdf;
        let text = match pdf {
            true => match s.pdf_text(rel) {
                Ok(Some((text, _))) => text,
                _ => continue,
            },
            false => match s.vault.read_text(rel) {
                Ok(Read::Text(t)) => notebook::search_text(rel, &t.text).unwrap_or(t.text),
                _ => continue,
            },
        };
        let all: Vec<&str> = text.lines().collect();
        let mut lines = masks(&text, words);
        for (i, line) in all.iter().enumerate().filter(|_| pdf) {
            if is_page_marker(line) {
                lines[i] = 0;
            }
        }
        let declared = match code::lang_of(rel) {
            Some(_) => s.vault.file_symbols(rel).map_err(fail)?,
            None => Vec::new(),
        };
        let drill = drill(rel);
        // Its name, a module's with the one it is in, and not the folders that many files share;
        // one of data says nothing.
        let own = names::module(rel);
        let last = |n: usize| own[own.len().saturating_sub(n)..].join("/");
        // A program's folder at the top, `android`, says which of several a file is of.
        let own = match (declared.is_empty(), outlined(rel)) {
            (false, _) => format!("{}/{}", own.first().unwrap_or(&""), last(2)),
            (_, true) => last(1),
            _ => String::new(),
        };
        let mut path = mask(&own, words);
        if drill && for_tests {
            path |= mask(&TESTS.join(" "), words);
        }
        let less = |test: bool| if test && !for_tests { 0.5 } else { 1.0 };
        let mut tests = vec![drill; lines.len()];
        for c in declared.iter().filter(|c| c.test) {
            let end = (c.end_line as usize).min(lines.len());
            tests[(c.line as usize - 1).min(end)..end].fill(true);
        }
        let held = |lines: &[u32]| lines.iter().fold(0, |a, m| a | m);
        // A line longer than a passage is one of its own: a paragraph, an entry of a list.
        let end = |i: usize| {
            let long = all[i..].iter().scan(0, |sum, l| {
                *sum += l.len();
                Some(*sum)
            });
            i + long
                .take(PASSAGE)
                .filter(|sum| *sum <= WORDY as usize)
                .count()
                .max(1)
        };
        let windows: Vec<f64> = (0..lines.len())
            .map(|i| {
                if held(&lines[i..(i + PASSAGE).min(lines.len())]) == 0 {
                    return 0.0;
                }
                let at = i..end(i);
                let m = held(&lines[at.clone()]);
                if m == 0 {
                    return 0.0;
                }
                // A paragraph written on one line holds more of any question than three of code.
                let long: usize = all[at].iter().map(|l| l.len()).sum();
                let less = less(tests[i]) * (WORDY / long.max(1) as f64).min(1.0).powf(0.25);
                less * (share(m | path) + share(path))
            })
            .collect();
        // A declaration that says one word of several says nothing of the question.
        let telling = |m: u32| m.count_ones() as usize >= words.len().min(2);
        let mut heads: Vec<(f64, &CodeSymbol)> = Vec::new();
        for (i, c) in declared.iter().enumerate() {
            let (line, end) = (c.line as usize, (c.end_line as usize).min(lines.len()));
            if line > end {
                continue;
            }
            let less = less(drill || c.test)
                * if asking && !c.kind.callable() {
                    0.75
                } else {
                    1.0
                };
            let named = share(mask(&c.name, words) | path);
            let head = held(&lines[doc_start(&all, line) - 1..line]);
            let said = share(head | path);
            if telling(head) && less * (said + named) >= DESCRIBED {
                described.push((less * (said + named), c.clone()));
            }
            // What is in a type or a module is said by its own declarations.
            let outer = (declared.get(i + 1)).is_some_and(|n| n.byte_start < c.byte_end);
            let body = if outer {
                head
            } else {
                head | held(&lines[line - 1..end])
            };
            let long = (BODY / (c.byte_end - c.byte_start).max(1) as f64).min(1.0);
            let holds = said.max(share(body | path) * long.powf(0.25));
            if telling(body) {
                heads.push((less * (holds + named), c));
            }
        }
        heads.sort_by(|a, b| b.0.total_cmp(&a.0));
        let line = windows.iter().copied().fold(0.0, f64::max);
        let best = heads.first().map_or(line, |(head, _)| line.max(*head));
        let Some(e) = found.get_mut(rel).filter(|_| best > 0.0) else {
            continue;
        };
        e.score += 2.0 * best;
        e.best = best;
        e.hits = lines.iter().filter(|&&m| m != 0).count();
        e.nearest = heads.iter().take(LIST).map(|(_, c)| c.line).collect();
        let mut top: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i] != 0 && windows[i] >= 0.75 * line)
            .collect();
        top.sort_by(|a, b| windows[*b].total_cmp(&windows[*a]));
        let quoted = e.lines.len();
        for (n, i) in top.into_iter().take(PASSAGES).enumerate() {
            e.lines
                .extend((i..end(i)).filter(|&j| lines[j] != 0).map(|j| j + 1));
            if n == 0 && outlined(rel) && !e.asked && quoted == 0 {
                entries.push((rel, e.lines.len()));
            }
        }
        match outlined(rel) {
            true => prose = f64::max(prose, best),
            false if !declared.is_empty() => code = f64::max(code, best),
            false => {}
        }
        heads.retain(|(head, _)| *head >= CLOSE * best);
        e.symbols
            .extend(heads.iter().take(BEST).map(|(_, c)| (*c).clone()));
    }
    // Where code answers best, a note says its one thing beside it.
    for (rel, lines) in entries.into_iter().filter(|_| code >= prose) {
        if let Some(e) = found.get_mut(rel) {
            e.brief = lines;
        }
    }
    described.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(described)
}

/// Whether the question asks for tests or drills.
fn for_tests(words: &[String]) -> bool {
    let mut parts = words
        .iter()
        .flat_map(|w| w.split(|c: char| !c.is_alphanumeric()));
    parts.any(|w| TESTS.iter().any(|t| w.starts_with(t)))
}

/// Whether a file holds tests or drills alone.
pub(super) fn drill(rel: &str) -> bool {
    code::is_test_path(rel) || rel.split('/').any(|d| d == "bench")
}

/// Which words begin in each line of `text`, a bitset a line.
fn masks(text: &str, words: &[String]) -> Vec<u32> {
    let text = text.to_lowercase();
    let mut masks = vec![0; text.lines().count()];
    for (i, w) in words.iter().enumerate() {
        let (mut line, mut from) = (0, 0);
        for at in memmem::find_iter(text.as_bytes(), w) {
            line += memchr_iter(b'\n', &text.as_bytes()[from..at]).count();
            from = at;
            if !text[..at].ends_with(char::is_alphanumeric) {
                masks[line] |= 1 << i;
            }
        }
    }
    masks
}

/// Which words begin in `line`, as a bitset.
pub(super) fn mask(line: &str, words: &[String]) -> u32 {
    masks(line, words).iter().fold(0, |a, m| a | m)
}

/// One file's card, at most about `cap` characters: its outline, its links out and in, and its
/// text — the lines `f` found and the sections around them, or all of it when `whole`, as far
/// as `cap` goes; past it, up to `most`, where the declarations the question names need it.
fn card(
    s: &Shared,
    rel: &str,
    f: &Found,
    (cap, most): (usize, usize),
    whole: bool,
) -> Result<String, String> {
    let mut out = format!("### `{rel}`");
    let max = if whole { LIST_WHOLE } else { LIST };
    let pdf = path::file_type(rel) == FileType::Pdf;
    // What the index searches of a PDF or a notebook, rather than its file.
    let (text, label) = match pdf {
        true => match s.pdf_text(rel)? {
            Some((text, pages)) => {
                out.push_str(&format!(" — {}", count(pages, "page")));
                (text, " indexed text")
            }
            None => {
                out.push_str(" — PDF, no text indexed: scanned, or not read yet\n");
                backlinks(s, rel, &mut out, max)?;
                return Ok(out + "\n");
            }
        },
        false => {
            let raw = match s.vault.read_text(rel).map_err(fail)? {
                Read::Text(t) => t.text,
                Read::Binary { size } => {
                    out.push_str(&format!(" — binary, {size} bytes\n"));
                    backlinks(s, rel, &mut out, max)?;
                    return Ok(out + "\n");
                }
                Read::TooLarge { size } => {
                    return Ok(out + &format!(" — {size} bytes, too large\n\n"));
                }
            };
            match notebook::search_text(rel, &raw) {
                Some(source) => (source, " indexed source"),
                None => (raw, ""),
            }
        }
    };
    let source_view = !label.is_empty();
    let note = path::file_type(rel) == FileType::Note;
    let syntax = outlined(rel).then(|| Syntax::of(rel));
    let analysis = syntax.map(|x| x.analyze(&text));
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .filter(|&i| i < text.len() || i == 0)
        .collect();
    let line_of = |byte: usize| starts.partition_point(|&s| s <= byte);

    if let Some(title) = analysis.as_ref().and_then(|a| a.title.as_ref()) {
        out.push_str(&format!(" — {title}"));
    }
    out.push_str(&format!(" ({}{label} lines)\n", starts.len()));
    // A PDF's sections are its pages.
    let mut heads: Vec<usize> = match pdf {
        true => (text.lines().enumerate())
            .filter(|(_, l)| is_page_marker(l))
            .map(|(i, _)| i + 1)
            .collect(),
        false => Vec::new(),
    };
    if let Some(a) = &analysis {
        let tags: BTreeSet<&str> = a.tags.iter().map(|t| t.name.as_str()).collect();
        let mut shown: Vec<String> = tags.iter().take(max).map(|t| format!("#{t}")).collect();
        if !shown.is_empty() {
            if tags.len() > shown.len() {
                shown.push(format!("+{} more", tags.len() - shown.len()));
            }
            out.push_str(&format!("Tags: {}\n", shown.join(" ")));
        }
        heads = a.headings.iter().map(|h| line_of(h.range.start)).collect();
        let mark = if syntax == Some(Syntax::Org) {
            "*"
        } else {
            "#"
        };
        let rows = a.headings.iter().map(|h| {
            let marks = mark.repeat(h.level as usize);
            (line_of(h.range.start), format!("{marks} {}", h.text))
        });
        let at = f.headings.iter().map(|&b| line_of(b));
        let near = (f.lines.iter().copied().chain(at))
            .filter_map(|n| heads.iter().rev().find(|&&h| h <= n).copied());
        if f.brief == 0 {
            outline(&mut out, rows.collect(), near.collect(), max);
        }
    }
    let symbols = match code::lang_of(rel) {
        Some(_) => s.vault.file_symbols(rel).map_err(fail)?,
        None => Vec::new(),
    };
    let rows = (symbols.iter())
        .map(|c| {
            (
                c.line as usize,
                format!("{} {}", c.kind.label(), graph::label(c)),
            )
        })
        .collect();
    let near = f.nearest.iter().map(|&n| n as usize).collect();
    outline(&mut out, rows, near, max);
    let mut ranked = f.lines.clone();
    if f.brief == 0 {
        let links = s.vault.links_from(rel).map_err(fail)?;
        let links = links
            .into_iter()
            .filter(|l| l.kind != LinkKind::External)
            .map(|l| {
                // A link into an external symlink target leads nowhere shown, as `resolve_link`
                // says.
                let to = match l.path.as_ref().filter(|p| s.shown(p)) {
                    Some(p) => format!("`{p}`"),
                    None => format!("{} (missing)", l.target),
                };
                let anchor = l.anchor.map(|a| format!(" #{a}")).unwrap_or_default();
                format!("{} → {to}{anchor}", line_of(l.byte_start as usize))
            });
        list(&mut out, "Links out", links.collect(), max);
        backlinks(s, rel, &mut out, max)?;
        ranked.extend(f.headings.iter().map(|&b| line_of(b)));
    } else {
        ranked.truncate(f.brief);
    }
    let all: Vec<&str> = text.lines().collect();
    // The sections asked of a file by their headings come before its passages.
    let titled: Vec<RangeInclusive<usize>> = (f.titled.iter().filter(|_| f.asked))
        .map(|&byte| {
            let start = line_of(byte);
            let next = heads.iter().find(|&&h| h > start);
            start..=next.map_or(all.len(), |h| h - 1)
        })
        .collect();
    let lines: BTreeSet<usize> = (titled.iter().cloned().flatten())
        .chain(ranked.iter().copied())
        .collect();
    let fence = "`".repeat(longest_tick_run(&text).max(2) + 1);
    let cut = |at: usize| {
        let of = all.len();
        format!("... (cut at line {at} of {of}: read_note `{rel}` returns the whole file)\n")
    };
    let cut_len = cut(all.len()).len();
    let long = |named: bool| match (f.asked, named) {
        (true, _) => SYMBOL_ASKED,
        (_, true) => SYMBOL_NAMED,
        _ => SYMBOL,
    };
    let width = |n: usize| match (whole || lines.contains(&n), analysis.is_some()) {
        (true, _) => FOUND_LINE,
        (_, true) => NOTE_LINE,
        _ => LINE,
    };
    let named = (f.symbols[..f.named].iter())
        .filter(|c| ((c.end_line - c.line) as usize) < long(true))
        .map(|c| doc_start(&all, c.line as usize)..=c.end_line as usize)
        .map(|r| cost(&r, &all, &width));
    let frame = out.len() + 2 * fence.len() + cut_len + 20;
    let cap = match whole {
        // A file that does not fit is cut as short as one always was.
        true if frame + cost(&(1..=all.len()), &all, &width) <= most => most,
        true => cap,
        false => cap.max(frame + named.sum::<usize>()).min(most),
    };
    // The whole file is one run of lines, and the list of runs below holds just it.
    #[allow(clippy::single_range_in_vec_init)]
    let ranges = match (whole, symbols.is_empty()) {
        (true, _) => vec![1..=all.len().max(1)],
        (false, none) => {
            let room = cap.saturating_sub(frame);
            let ranges = match none {
                true if f.brief > 0 => entry(&heads, &ranked),
                true => {
                    let others = shown_lines(&all, &heads, &ranked);
                    titled.into_iter().chain(others).collect()
                }
                false => {
                    let show = f.symbols.iter().enumerate();
                    let show = show.map(|(i, c)| (c, long(i < f.named)));
                    code_lines(&all, &symbols, show.collect(), &ranked, long(false))
                }
            };
            fitting(ranges, &all, width, room)
        }
    };
    let lang = match (note, source_view) {
        (true, _) => "markdown",
        (_, true) => "text",
        _ => std::path::Path::new(rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default(),
    };
    out.push_str(&format!("{fence}{lang}\n"));
    // Line by line while the line, the word on where the rest is, and the fence fit the cap.
    let end = format!("{fence}\n\n");
    let mut last = 0;
    'ranges: for range in ranges {
        for n in range {
            let Some(line) = all.get(n - 1) else { break };
            let gap = if last > 0 && n > last + 1 {
                "... (gap) ...\n"
            } else {
                ""
            };
            let shown = &line[..line.floor_char_boundary(width(n))];
            let more = if shown.len() < line.len() { "…" } else { "" };
            let row = format!("{gap}{n}\t{shown}{more}\n");
            if out.len() + row.len() + cut_len + end.len() > cap {
                out.push_str(&cut(last));
                break 'ranges;
            }
            out.push_str(&row);
            last = n;
        }
    }
    out.push_str(&format!("{fence}\n\n"));
    Ok(out)
}

/// Whether `rel` has headings, tags and a title to read: a note or an org file.
fn outlined(rel: &str) -> bool {
    path::is_note(rel) || path::is_org(rel)
}

/// Return up to `max` notes linking to `rel`, with source lines.
fn backlinks(s: &Shared, rel: &str, out: &mut String, max: usize) -> Result<(), String> {
    // The shown notes' links alone, so that the count of those left out is theirs too.
    let rows: Vec<_> = s
        .vault
        .backlinks(rel)
        .map_err(fail)?
        .into_iter()
        .filter(|b| s.shown(&b.src_rel_path))
        .collect();
    let total = rows.len();
    let at = rows
        .into_iter()
        .take(max)
        .map(|b| (b.src_rel_path, b.byte_start as usize));
    let quoted = s.lines(at).into_iter().map(|(src, line, text)| {
        let text: String = text.chars().take(100).collect();
        format!("`{src}`:{line}  {text}")
    });
    let mut quoted: Vec<String> = quoted.collect();
    let more = total - quoted.len().min(total);
    quoted.extend((more > 0).then(|| format!("+{more} more")));
    list(out, "Backlinks", quoted, usize::MAX);
    Ok(())
}

/// Format up to `max` titled rows and the count omitted.
fn list(out: &mut String, title: &str, rows: Vec<String>, max: usize) {
    if rows.is_empty() {
        return;
    }
    out.push_str(&format!("{title}:\n"));
    for row in rows.iter().take(max) {
        out.push_str(&format!("  {row}\n"));
    }
    if rows.len() > max {
        out.push_str(&format!("  +{} more\n", rows.len() - max));
    }
}

/// The outline of a file, `rows` by their lines: of more than `max` those on the lines `near`, else
/// the first.
fn outline(out: &mut String, rows: Vec<(usize, String)>, near: BTreeSet<usize>, max: usize) {
    let all = rows.len();
    let every = all <= max || near.is_empty();
    let mut shown: Vec<String> = (rows.into_iter())
        .filter(|(n, _)| every || near.contains(n))
        .take(max)
        .map(|(n, row)| format!("{n}  {row}"))
        .collect();
    let more = all - shown.len();
    shown.extend((more > 0).then(|| format!("+{more} more")));
    list(out, "Outline", shown, usize::MAX);
}

/// The 1-based lines of one passage, `found`, and the heading they are under.
fn entry(heads: &[usize], found: &[usize]) -> Vec<RangeInclusive<usize>> {
    let (Some(&first), Some(&last)) = (found.iter().min(), found.iter().max()) else {
        return Vec::new();
    };
    let head = heads.iter().rev().find(|&&h| h <= first);
    let head = head.map(|&h| h..=h);
    std::iter::once(first..=last).chain(head).collect()
}

/// Choose 1-based line ranges around matches in their order, showing short sections whole and long
/// sections around matches, a paragraph on one line by itself. Show the file head when nothing
/// matches.
fn shown_lines(all: &[&str], heads: &[usize], found: &[usize]) -> Vec<RangeInclusive<usize>> {
    let len = all.len();
    if len == 0 {
        return Vec::new();
    }
    let mut ranges: Vec<RangeInclusive<usize>> = Vec::new();
    for &n in found.iter().filter(|&&n| n >= 1 && n <= len) {
        let start = heads.iter().rev().find(|&&h| h <= n).copied().unwrap_or(1);
        let end = heads.iter().find(|&&h| h > n).map_or(len, |&h| h - 1);
        let chars = all[start - 1..end].iter().map(|l| l.len()).sum::<usize>();
        match end - start < WHOLE && chars <= WHOLE_CHARS {
            true => ranges.push(start..=end),
            false => {
                let around = if all[n - 1].len() > LINE { 0 } else { AROUND };
                ranges.push(n.saturating_sub(around).max(start)..=(n + around).min(end));
                ranges.push(start..=start);
            }
        }
    }
    if ranges.is_empty() {
        ranges.push(1..=len.min(HEAD));
    }
    ranges
}

/// Choose 1-based ranges for named declarations and matches, including preceding docs and
/// attributes, in the order they matter: the declarations of `show` first, in its order, then
/// those the matches are in, the best match first, then the matches outside any. Abbreviate
/// declarations of more lines than `show` has beside each, `long` for the others, and show context
/// for unmatched lines.
fn code_lines(
    all: &[&str],
    symbols: &[CodeSymbol],
    show: Vec<(&CodeSymbol, usize)>,
    found: &[usize],
    long: usize,
) -> Vec<RangeInclusive<usize>> {
    let len = all.len();
    let mut ranges: Vec<RangeInclusive<usize>> = Vec::new();
    let mut loose: Vec<RangeInclusive<usize>> = Vec::new();
    let mut whole = show;
    for &n in found.iter().filter(|&&n| n >= 1 && n <= len) {
        let inner = symbols
            .iter()
            .filter(|c| (c.line as usize) <= n && n <= c.end_line as usize)
            .min_by_key(|c| c.end_line - c.line);
        match inner {
            Some(c) if whole.iter().any(|(w, _)| w.byte_start == c.byte_start) => {}
            Some(c) => whole.push((c, long)),
            None => loose.push(n.saturating_sub(AROUND).max(1)..=(n + AROUND).min(len)),
        }
    }
    for (c, long) in whole {
        let (line, end) = (c.line as usize, (c.end_line as usize).min(len));
        let start = doc_start(all, line);
        if end - start < long {
            ranges.push(start..=end);
            continue;
        }
        ranges.push(start..=line + HEAD);
        for &n in found.iter().filter(|n| (line..=end).contains(n)) {
            ranges.push(n.saturating_sub(AROUND).max(line)..=(n + AROUND).min(end));
        }
    }
    ranges.extend(loose);
    if ranges.is_empty() {
        ranges.push(1..=len.min(HEAD));
    }
    ranges
}

/// `ranges` in their order while their lines fit `room` characters together, the first whatever
/// its length, merged into line order; `width` is how much of a line is shown.
fn fitting(
    ranges: Vec<RangeInclusive<usize>>,
    all: &[&str],
    width: impl Fn(usize) -> usize,
    room: usize,
) -> Vec<RangeInclusive<usize>> {
    let mut used = 0;
    let mut kept: Vec<RangeInclusive<usize>> = Vec::new();
    for r in ranges {
        if kept
            .iter()
            .any(|k| k.contains(r.start()) && k.contains(r.end()))
        {
            continue;
        }
        let c = cost(&r, all, &width);
        if kept.is_empty() || used + c <= room {
            used += c;
            kept.push(r);
        }
    }
    merge(kept)
}

/// The characters the lines `r` take: each its number, a tab and a newline beside its text, as much
/// of it as `width` says, and the run its gap line.
fn cost(r: &RangeInclusive<usize>, all: &[&str], width: &impl Fn(usize) -> usize) -> usize {
    let lines = r.clone().filter_map(|n| Some((n, all.get(n - 1)?)));
    let lines = lines.map(|(n, l)| l.len().min(width(n)) + 8);
    lines.sum::<usize>() + 14
}

/// The first line of the doc comments and attributes of a declaration at `line`, both 1-based.
fn doc_start(all: &[&str], line: usize) -> usize {
    let mut start = line;
    while start > 1 && start + DOC > line && is_preamble(all[start - 2]) {
        start -= 1;
    }
    start
}

/// Whether a preceding comment, attribute, or annotation belongs to a declaration.
fn is_preamble(line: &str) -> bool {
    let line = line.trim_start();
    ["///", "//", "/*", "*", "#[", "@", "#"]
        .iter()
        .any(|p| line.starts_with(p))
}

/// Merge sorted ranges that overlap or touch.
fn merge(mut ranges: Vec<RangeInclusive<usize>>) -> Vec<RangeInclusive<usize>> {
    ranges.sort_by_key(|r| *r.start());
    let mut merged: Vec<RangeInclusive<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(m) if *r.start() <= m.end() + 1 => *m = *m.start()..=(*m.end()).max(*r.end()),
            _ => merged.push(r),
        }
    }
    merged
}

/// Pluralize `what` for `n`.
pub(super) fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// Find the longest backtick run so a longer fence can enclose `text`.
fn longest_tick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short section is shown whole, a long one around the line, and neighbours merge.
    #[test]
    // A section's lines are a range, and a list of one of them is what some cases expect.
    #[allow(clippy::single_range_in_vec_init)]
    fn sections_are_shown_whole_or_around_the_line() {
        let all = vec!["x"; 100];
        let shown =
            |len, heads: &[usize], found: &[usize]| merge(shown_lines(&all[..len], heads, found));
        assert_eq!(shown(20, &[1, 4, 10], &[6, 5]), [4..=9]);
        assert_eq!(shown(100, &[1, 2], &[60]), [2..=2, 58..=62]);
        assert_eq!(shown(30, &[], &[]), [1..=HEAD]);
    }

    /// A small card keeps the ranges that matter most, the first whatever the lines above it.
    #[test]
    fn a_small_card_keeps_the_first_range() {
        let all = vec!["x"; 20];
        assert_eq!(
            fitting(vec![10..=12, 1..=3, 5..=5], &all, |_| LINE, 70),
            [5..=5, 10..=12]
        );
    }
}
