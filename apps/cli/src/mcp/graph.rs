//! Call relationships for explore, using indexed declarations and names or language-server call
//! hierarchy and implementations (`precise.rs`). By name, a callable is used where its name is
//! called in its own language, and a type wherever its name is written there. Where several
//! declarations share the name, a use is the one's that the path or the receiver before it names,
//! or that its file declares or imports, and is counted apart where none of them says.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use accent_api::{CodeSymbol, Mention, Reach, Read, SymbolKind};
use accent_core::code::{self, Lang};
use accent_core::path;

use super::explore::{count, drill, mask};
use super::names::{self, Name};
use super::precise::Precise;
use super::{Shared, fail};

/// Maximum declarations per name and names followed.
const DEFS: usize = 3;
const SEEDS: usize = 6;
/// Maximum references to one name read, and declarations of it told apart.
const MENTIONS: usize = 1_000;
const NAMESAKES: usize = 50;
/// A caller whose name more declarations share than this is not followed to a test: few of its
/// uses are surely its own, and they are the dearest to read.
const HOP_NAMESAKES: usize = 5;
/// Files between a use and the declaration it imports: a crate's root, which hands it on.
const IMPORTS: usize = 2;
/// Call sites quoted for a seed at least, those that may be another's at most where they are asked
/// for, and the characters of each line quoted.
const SITES: usize = 3;
const MAYBE: usize = 10;
const SITE_TEXT: usize = 120;
/// Subtypes listed for a seed.
const SUBTYPES: usize = 6;
/// Caller depth and fan-out when searching for tests.
const HOPS: usize = 3;
const PER_HOP: usize = 8;
/// How far a call path goes, and how many declarations are read for those of one.
const PATH_HOPS: usize = 3;
const PATH_READ: usize = 30;

/// A type implementing or extending another, with the file and line that say so.
pub(super) type Subtype = (String, String, u32);

/// A declaration the question names, or one it describes, which is followed one step alone.
pub(super) struct Seed {
    pub sym: CodeSymbol,
    pub named: bool,
}

/// The first declarations of each name, or of those that may be words where `weak`: one of each
/// before a second of any, as many as are followed.
pub(super) fn seeds(names: &[Name], weak: bool) -> Vec<Seed> {
    let mut out: Vec<Seed> = Vec::new();
    for i in 0..DEFS {
        let named = names.iter().filter(|n| n.weak == weak);
        for sym in named.filter_map(|n| n.found[..n.close].get(i)) {
            if !out.iter().any(|o| same(&o.sym, sym)) {
                out.push(Seed {
                    sym: sym.clone(),
                    named: true,
                });
            }
        }
    }
    out.truncate(SEEDS);
    out
}

/// What explore says about the seeds above its cards, and the declarations it shows beside them.
#[derive(Default)]
pub(super) struct Graph {
    pub summary: String,
    /// Callers and callees of a seed in a file that has a card.
    pub glue: Vec<CodeSymbol>,
    /// The declarations using a seed, each with the line of its first use: those surely its own
    /// first, a test and one that only hands on to its name last.
    pub callers: Vec<(CodeSymbol, u32)>,
}

/// The seeds' callers by file, whether a test reaches them, what they call, and the call paths
/// among them; `words` the question's, by which its uses are ordered; `shown` the files that get
/// cards, whose callers and callees join the seeds there; `room` the characters their call sites
/// may take together past the first few of each; `precise` to ask the language servers rather than
/// go by name.
pub(super) fn graph(
    s: &Shared,
    seeds: &[Seed],
    words: &[String],
    shown: &[String],
    mut room: usize,
    precise: bool,
) -> Result<Graph, String> {
    let mut g = Graph::default();
    if seeds.is_empty() {
        return Ok(g);
    }
    let mut edges = Edges {
        s,
        code: Reader::new(s),
        mentioned: HashMap::new(),
        declared: HashMap::new(),
        importers: HashMap::new(),
        precise: precise.then(|| Precise::new(s)),
    };
    let mut lines = vec![
        match precise {
            true => "**Blast radius** (precise: by the language servers' call hierarchy)",
            false => {
                "**Blast radius** (by name: a use counts where the path, the receiver or the file \
                 it is written in says whose it is, or nothing else has the name)"
            }
        }
        .to_string(),
    ];
    // The uses that may be several seeds' are listed under the first.
    let mut listed: HashSet<(String, u32)> = HashSet::new();
    let mut callers: Vec<((bool, bool, bool), CodeSymbol, u32)> = Vec::new();
    for (i, seed) in seeds.iter().enumerate() {
        let sym = &seed.sym;
        let mut uses = edges.callers(sym)?;
        // Those nearest what else the question names and says first.
        let others: Vec<&str> = (seeds.iter().filter(|o| o.sym.name != sym.name))
            .map(|o| o.sym.rel_path.as_str())
            .collect();
        let near = |m: &Mention| {
            let near = others.iter().map(|o| closeness(o, &m.rel_path));
            let caller = m.symbol.as_ref().map(label).unwrap_or_default();
            let said = mask(&format!("{} {caller} {}", m.rel_path, m.text), words);
            // A file that gets a card counts as two of the words.
            let words = said.count_ones() + 2 * u32::from(shown.contains(&m.rel_path));
            near.fold(0.0, f64::max) + 0.25 * f64::from(words)
        };
        for found in [&mut uses.own, &mut uses.maybe] {
            found.sort_by(|a, b| near(b).total_cmp(&near(a)));
        }
        let by = uses.own.iter().map(|m| (false, m));
        for (maybe, m) in by.chain(uses.maybe.iter().map(|m| (true, m))) {
            if let Some(c) = &m.symbol
                && !callers.iter().any(|(_, o, _)| same(o, c))
            {
                let last = (is_test(m), c.name == sym.name, maybe);
                callers.push((last, c.clone(), m.line));
            }
        }
        let own = &uses.own;
        // A type, a const or a trait is named rather than called.
        let word = match sym.kind.callable() {
            true => "call",
            false => "reference",
        };
        let spread = |found: &[Mention]| {
            let files: HashSet<&str> = found.iter().map(|m| m.rel_path.as_str()).collect();
            match files.len() {
                1 => count(found.len(), word),
                n => format!("{} in {}", count(found.len(), word), count(n, "file")),
            }
        };
        let mut line = format!(
            "- `{}` {} ({}:{}) — ",
            label(sym),
            sym.kind.label(),
            sym.rel_path,
            sym.line
        );
        line.push_str(&match (own.is_empty(), uses.maybe.is_empty()) {
            (true, true) => format!("no {word}s found"),
            (true, false) => format!("{} by the name alone", spread(&uses.maybe)),
            (false, _) => spread(own),
        });
        if let Some(tested) = tested(&mut edges, seed, &uses)? {
            line.push_str(&format!("; {tested}"));
        }
        if uses.by_name && precise {
            line.push_str("; by name");
        }
        if !uses.maybe.is_empty() {
            if !own.is_empty() {
                line.push_str(&format!("; {} more by the name alone", uses.maybe.len()));
            }
            if uses.defs > 1 {
                line.push_str(&format!("; {} declarations share it", uses.defs));
            }
        }
        if uses.cut {
            line.push_str(&format!("; in the first {MENTIONS} places it is written"));
        }
        lines.push(line);
        uses.maybe
            .retain(|m| listed.insert((m.rel_path.clone(), m.line)));
        let quoted = sites(&uses, room / (seeds.len() - i));
        room = room.saturating_sub(quoted.iter().map(|l| l.len() + 1).sum());
        lines.extend(quoted);
        if !sym.kind.callable() {
            let (found, by_name) = edges.subtypes(sym)?;
            lines.extend(subtypes(&found, by_name && precise));
        }
        // One whose receiver nothing tells may as well be the standard library's `len`.
        let callees = edges.callees(sym)?.into_iter();
        let callees: Vec<CodeSymbol> = callees.filter(|(_, sure)| *sure).map(|(c, _)| c).collect();
        let mut called: Vec<String> = Vec::new();
        for c in &callees {
            if !called.contains(&c.name) {
                called.push(c.name.clone());
            }
        }
        if !called.is_empty() {
            let more = called.len().saturating_sub(10);
            called.truncate(10);
            let more = if more > 0 {
                format!(" +{more}")
            } else {
                String::new()
            };
            lines.push(format!("  calls `{}`{more}", called.join("`, `")));
        }
        // The callers and callees in the files that have cards are shown there with it.
        let near = uses
            .own
            .iter()
            .filter_map(|m| m.symbol.clone())
            .chain(callees)
            .filter(|c| shown.contains(&c.rel_path));
        for c in near {
            if !g.glue.iter().any(|o| same(o, &c)) && !seeds.iter().any(|o| same(&o.sym, &c)) {
                g.glue.push(c);
            }
        }
    }
    callers.sort_by_key(|(last, ..)| *last);
    g.callers = callers.into_iter().map(|(_, c, line)| (c, line)).collect();
    let paths = call_paths(&mut edges, seeds)?;
    if !paths.is_empty() {
        lines.push(String::new());
        lines.push("**Call paths**".to_string());
        lines.extend(paths.into_iter().map(|p| format!("- {p}")));
    }
    let failed = edges.precise.map(|p| p.failures()).unwrap_or_default();
    for (i, why) in failed.into_iter().enumerate() {
        lines.insert(1 + i, format!("precise: {why}, name-based callers shown"));
    }
    g.summary = lines.join("\n") + "\n\n";
    Ok(g)
}

/// Use language-server call hierarchy when `precise` succeeds; otherwise match by name.
struct Edges<'a> {
    s: &'a Shared,
    code: Reader<'a>,
    /// The uses of a name, by name, language and whether as calls, and its declarations: each
    /// found once per exploration.
    mentioned: HashMap<(String, Lang, bool), Rc<Vec<Mention>>>,
    declared: HashMap<(String, Lang), Rc<Vec<CodeSymbol>>>,
    /// The files that import a declaration's, each with how many steps it takes.
    importers: HashMap<String, HashMap<String, usize>>,
    precise: Option<Precise<'a>>,
}

/// The uses found of one declaration.
#[derive(Default)]
struct Uses {
    own: Vec<Mention>,
    /// Those that may be another's of its name.
    maybe: Vec<Mention>,
    /// How many declarations of its language share the name.
    defs: usize,
    by_name: bool,
    /// Whether the name is written in more places than were read.
    cut: bool,
}

impl Edges<'_> {
    /// Return the uses of `sym`, each with its containing declaration.
    fn callers(&mut self, sym: &CodeSymbol) -> Result<Uses, String> {
        if let Some(own) = self.precise.as_mut().and_then(|p| p.callers(sym)) {
            return Ok(Uses {
                own,
                ..Uses::default()
            });
        }
        let mut uses = Uses {
            by_name: true,
            ..Uses::default()
        };
        let Some(lang) = code::lang_of(&sym.rel_path) else {
            return Ok(uses);
        };
        let s = self.s;
        let calls = sym.kind.callable();
        let key = (sym.name.clone(), lang, calls);
        if !self.mentioned.contains_key(&key) {
            let found = s.vault.mentions(&sym.name, lang, calls, MENTIONS);
            self.mentioned
                .insert(key.clone(), Rc::new(found.map_err(fail)?));
        }
        let found = self.mentioned[&key].clone();
        let declared = match sym.kind {
            SymbolKind::Variant => {
                let around = found.iter().filter_map(|m| m.symbol.as_ref());
                Rc::new(names::entries(s, around, &sym.name))
            }
            _ => self.declared(sym, lang)?,
        };
        uses.defs = declared.len();
        uses.cut = found.len() == MENTIONS;
        for m in found.iter().filter(|m| s.shown(&m.rel_path)) {
            // A parameter or a variable of the name is its own.
            let Some(within) = m
                .symbol
                .as_ref()
                .filter(|c| m.reach != Reach::Local && !binds(&c.signature, &sym.name))
            else {
                continue;
            };
            let to = self.reached(m, within, &declared, lang)?;
            // Overloads and `cfg` twins are one.
            let twin = |d: &&CodeSymbol| d.rel_path == sym.rel_path && d.container == sym.container;
            let path = matches!(m.reach, Reach::Path(_));
            let alone = declared.iter().all(|d| twin(&d));
            match (to.iter().all(twin), to.iter().any(twin)) {
                (true, true) => uses.own.push(m.clone()),
                (false, true) => uses.maybe.push(m.clone()),
                // A path renamed on the way, `use pdf::tab as pdftab`, to the one there is.
                (true, false) if alone && path && !elsewhere(m, sym, lang) => {
                    uses.own.push(m.clone());
                }
                // None of them, by a name or a type this cannot follow.
                (true, false) if !elsewhere(m, sym, lang) => uses.maybe.push(m.clone()),
                _ => {}
            }
        }
        // Where its file is imported it is likelier than elsewhere.
        let importers = self.importers(&sym.rel_path)?;
        let far = |m: &Mention| (importers.get(&m.rel_path)).map_or(usize::MAX, |steps| *steps);
        uses.maybe.sort_by_key(far);
        Ok(uses)
    }

    /// The declarations of `sym`'s name and language, itself among them: every one a use of the
    /// name may reach, whatever its container.
    fn declared(&mut self, sym: &CodeSymbol, lang: Lang) -> Result<Rc<Vec<CodeSymbol>>, String> {
        let key = (sym.name.clone(), lang);
        if !self.declared.contains_key(&key) {
            let s = self.s;
            let name = std::slice::from_ref(&sym.name);
            let found = s.vault.symbols_named(name, &sym.rel_path, NAMESAKES);
            let mut found = found.map_err(fail)?;
            found.retain(|d| code::lang_of(&d.rel_path) == Some(lang) && s.shown(&d.rel_path));
            self.declared.insert(key.clone(), Rc::new(found));
        }
        Ok(self.declared[&key].clone())
    }

    /// Whether `sym` can be followed further: to the language server, or by a name that few share.
    fn few(&mut self, sym: &CodeSymbol) -> Result<bool, String> {
        Ok(match code::lang_of(&sym.rel_path) {
            Some(lang) if self.precise.is_none() => {
                self.declared(sym, lang)?.len() <= HOP_NAMESAKES
            }
            _ => true,
        })
    }

    /// Which of `declared` the use `m`, inside `within`, may reach.
    fn reached<'d>(
        &mut self,
        m: &Mention,
        within: &CodeSymbol,
        declared: &'d [CodeSymbol],
        lang: Lang,
    ) -> Result<Vec<&'d CodeSymbol>, String> {
        let fits = |d: &&CodeSymbol| fits(&m.reach, within, d, lang);
        let to: Vec<&CodeSymbol> = declared.iter().filter(fits).collect();
        if to.len() < 2 || m.reach == Reach::Dot(None) {
            return Ok(to);
        }
        // Several fit: the one its own file declares, else the one it takes the fewest imports to
        // reach.
        let mut steps = Vec::new();
        for d in &to {
            steps.push(self.steps(&m.rel_path, &d.rel_path, lang)?);
        }
        let nearest = steps.iter().flatten().min().copied();
        Ok(match nearest {
            None => to,
            nearest => (to.into_iter().zip(steps))
                .filter(|(_, steps)| *steps == nearest)
                .map(|(d, _)| d)
                .collect(),
        })
    }

    /// How many imports lead from the file `from` to `to`, a package's files seeing each other.
    fn steps(&mut self, from: &str, to: &str, lang: Lang) -> Result<Option<usize>, String> {
        let package = matches!(lang, Lang::Kotlin | Lang::Java | Lang::Go);
        if package && from != to && path::parent_dir(from) == path::parent_dir(to) {
            return Ok(Some(1));
        }
        Ok(self.importers(to)?.get(from).copied())
    }

    fn importers(&mut self, to: &str) -> Result<&HashMap<String, usize>, String> {
        if !self.importers.contains_key(to) {
            let found = self.s.vault.importers(to, IMPORTS).map_err(fail)?;
            let mut found: HashMap<String, usize> = found.into_iter().collect();
            found.insert(to.to_string(), 0);
            self.importers.insert(to.to_string(), found);
        }
        Ok(&self.importers[to])
    }

    /// What `sym` may call, each with whether the text around a call says that it does.
    fn callees(&mut self, sym: &CodeSymbol) -> Result<Vec<(CodeSymbol, bool)>, String> {
        if let Some(found) = self.precise.as_mut().and_then(|p| p.callees(sym)) {
            return Ok(found.into_iter().map(|c| (c, true)).collect());
        }
        self.code.callees(sym)
    }

    /// Return what implements or extends the type `sym` in its language, and whether matching
    /// used names.
    fn subtypes(&mut self, sym: &CodeSymbol) -> Result<(Vec<Subtype>, bool), String> {
        if let Some(found) = self.precise.as_mut().and_then(|p| p.subtypes(sym)) {
            return Ok((found, false));
        }
        let s = self.s;
        let found = s.vault.subtypes(&sym.name, 50).map_err(fail)?;
        let found = found
            .into_iter()
            .filter(|c| same_lang(c, sym) && s.shown(&c.rel_path))
            .map(|c| (c.container.unwrap_or_default(), c.rel_path, c.line))
            .collect();
        Ok((found, true))
    }
}

/// Whether a name reached as `reach` says inside `within` may be the declaration `d` of it.
fn fits(reach: &Reach, within: &CodeSymbol, d: &CodeSymbol, lang: Lang) -> bool {
    let inside = within.container.as_deref();
    let is = |ty: &str, c: &str| ty == c || ty == "Self" && inside == Some(c);
    match (reach, d.container.as_deref()) {
        (Reach::Path(p), Some(c)) => is(p, c),
        (Reach::Path(p), None) => names::under(&[p], &d.rel_path),
        (Reach::Dot(Some(ty)), Some(c)) => ty
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|w| is(w, c)),
        (Reach::Dot(None), Some(_)) => true,
        // Python's module, Kotlin's extension function.
        (Reach::Dot(_), None) => !matches!(lang, Lang::Rust | Lang::Java),
        (Reach::Bare, Some(c)) => lang != Lang::Rust && inside == Some(c),
        (Reach::Bare, None) => true,
        (Reach::Local, _) => false,
    }
}

/// Whether a use that reaches no declaration of `sym`'s name is certainly none of `sym`: a path
/// through another type, a function called as a method, a method called bare.
fn elsewhere(m: &Mention, sym: &CodeSymbol, lang: Lang) -> bool {
    match &m.reach {
        Reach::Path(p) => p != "Self" && p.starts_with(char::is_uppercase),
        Reach::Dot(_) => sym.container.is_none() || sym.kind == SymbolKind::Variant,
        Reach::Bare => lang == Lang::Rust,
        Reach::Local => true,
    }
}

/// Format a declaration as `Container::name`.
pub(super) fn label(sym: &CodeSymbol) -> String {
    match &sym.container {
        Some(c) => format!("{c}::{}", sym.name),
        None => sym.name.clone(),
    }
}

/// How near two files are, 0 to 1: how much of the longer path they share, a file 1 to itself.
pub(super) fn closeness(a: &str, b: &str) -> f64 {
    let (x, y) = (a.split('/'), b.split('/'));
    let shared = x.zip(y).take_while(|(x, y)| x == y).count();
    let names = |path: &str| path.split('/').count();
    shared as f64 / names(a).max(names(b)) as f64
}

/// Whether two rows identify the same declaration.
pub(super) fn same(a: &CodeSymbol, b: &CodeSymbol) -> bool {
    a.rel_path == b.rel_path && a.byte_start == b.byte_start
}

/// Whether two declarations are written in the same language.
fn same_lang(a: &CodeSymbol, b: &CodeSymbol) -> bool {
    code::lang_of(&a.rel_path) == code::lang_of(&b.rel_path)
}

/// Whether a declaration's `signature` takes a parameter called `name`: `(name: T`, `mut name`,
/// Python's `name=None`.
fn binds(signature: &str, name: &str) -> bool {
    let params = signature.split_once('(').map_or("", |(_, p)| p);
    params.split(',').any(|p| {
        let p = p.trim_start();
        let p = ["mut ", "val ", "var "]
            .iter()
            .fold(p, |p, m| p.trim_start_matches(m));
        p.strip_prefix(name)
            .is_some_and(|rest| rest.trim_start().starts_with([':', '=', ')']))
    })
}

/// Whether a use is in a test or a drill.
fn is_test(m: &Mention) -> bool {
    m.symbol.as_ref().is_some_and(|c| c.test) || drill(&m.rel_path)
}

/// The uses as `path:line (caller) line`, [`SITES`] at least and as many as `room` holds, one a
/// file before a second in any and before a test's, and the files the rest are in; then those that
/// may be another's, marked.
fn sites(uses: &Uses, room: usize) -> Vec<String> {
    let quoted = |m: &Mention, mark: &str| {
        let caller = m.symbol.as_ref().map(label).unwrap_or_default();
        let mut text: String = m.text.chars().take(SITE_TEXT).collect();
        if text.len() < m.text.len() {
            text.push('…');
        }
        format!("  {mark}{}:{} ({caller}) {text}", m.rel_path, m.line)
    };
    let mut seen = HashSet::new();
    let (firsts, mut others): (Vec<_>, Vec<_>) = (uses.own.iter().enumerate())
        .partition(|(_, m)| !is_test(m) && seen.insert(m.rel_path.as_str()));
    others.sort_by_key(|(_, m)| is_test(m));
    let (mut shown, mut rest, mut used) = (Vec::new(), Vec::new(), 0);
    for (i, m) in firsts.into_iter().chain(others) {
        let row = quoted(m, "");
        used += row.len() + 1;
        match rest.is_empty() && (shown.len() < SITES || used <= room) {
            true => shown.push((i, row)),
            false => rest.push(m),
        }
    }
    shown.sort_by_key(|(i, _)| *i);
    // A line may write the name twice.
    shown.dedup_by(|(_, a), (_, b)| a == b);
    let mut out: Vec<String> = shown.into_iter().map(|(_, row)| row).collect();
    if rest.is_empty() {
        let most = match room {
            0 => SITES.saturating_sub(out.len()),
            _ => MAYBE,
        };
        let maybe = uses.maybe.iter().take(most);
        out.extend(maybe.map(|m| quoted(m, "maybe ")));
        return out;
    }
    let mut files: Vec<&str> = Vec::new();
    for m in &rest {
        if !files.contains(&m.rel_path.as_str()) {
            files.push(&m.rel_path);
        }
    }
    let named: Vec<String> = files.iter().take(5).map(|f| format!("`{f}`")).collect();
    let more = match files.len() - named.len() {
        0 => String::new(),
        n => format!(" +{}", count(n, "file")),
    };
    out.push(format!(
        "  +{} more in {}{more}",
        rest.len(),
        named.join(", ")
    ));
    out
}

/// List the subtypes `found`, each type and where it says so, marked `by_name` where `precise`
/// fell back to the scanner's rows.
fn subtypes(found: &[Subtype], by_name: bool) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let named: Vec<String> = found
        .iter()
        .take(SUBTYPES)
        .map(|(ty, rel, line)| format!("`{ty}` ({rel}:{line})"))
        .collect();
    let more = match found.len() - named.len() {
        0 => String::new(),
        n => format!(" +{n}"),
    };
    let by_name = if by_name { "; by name" } else { "" };
    Some(format!("  subtypes {}{more}{by_name}", named.join(", ")))
}

/// Whether a test reaches `sym` within [`HOPS`] caller hops, each a use that is surely the
/// caller's own; `None` where none does and one that is not sure may.
fn tested(edges: &mut Edges, seed: &Seed, uses: &Uses) -> Result<Option<String>, String> {
    let is_test = |m: &&Mention| m.symbol.as_ref().is_some_and(|c| c.test);
    if let Some(t) = uses.own.iter().find(is_test) {
        let name = t.symbol.as_ref().map_or("", |c| c.name.as_str());
        return Ok(Some(format!("tested by `{name}` ({})", t.rel_path)));
    }
    if !seed.named {
        return Ok(None);
    }
    let key = |c: &CodeSymbol| (c.rel_path.clone(), c.byte_start);
    let mut unsure = !uses.maybe.is_empty();
    let mut asked: HashSet<(String, i64)> = HashSet::from([key(&seed.sym)]);
    let mut frontier: Vec<CodeSymbol> = uses.own.iter().filter_map(|m| m.symbol.clone()).collect();
    for _ in 1..HOPS {
        let mut next = Vec::new();
        let ask: Vec<CodeSymbol> = frontier
            .into_iter()
            .filter(|c| asked.insert(key(c)))
            .take(PER_HOP)
            .collect();
        for c in ask {
            if !edges.few(&c)? {
                unsure = true;
                continue;
            }
            let found = edges.callers(&c)?;
            if let Some(t) = found.own.iter().find(is_test) {
                return Ok(Some(format!("tested via `{}` ({})", c.name, t.rel_path)));
            }
            unsure |= !found.maybe.is_empty();
            next.extend(found.own.into_iter().filter_map(|m| m.symbol));
        }
        frontier = next;
    }
    Ok((!unsure).then(|| format!("no tests found within {HOPS} caller hops")))
}

/// Format call paths between seeds within [`PATH_HOPS`] hops.
fn call_paths(edges: &mut Edges, seeds: &[Seed]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for from in seeds {
        let mut parent: HashMap<(String, i64), Option<CodeSymbol>> = HashMap::new();
        let key = |c: &CodeSymbol| (c.rel_path.clone(), c.byte_start);
        parent.insert(key(&from.sym), None);
        let hops = if from.named { PATH_HOPS } else { 1 };
        let mut read = 0;
        let mut queue = VecDeque::from([(from.sym.clone(), 0)]);
        while let Some((at, depth)) = queue.pop_front() {
            if depth == hops || read == PATH_READ {
                continue;
            }
            read += 1;
            for (next, sure) in edges.callees(&at)? {
                // A call that may be another's leads to a declaration asked for alone.
                let asked = seeds.iter().any(|s| same(&s.sym, &next));
                if !sure && !asked || parent.contains_key(&key(&next)) {
                    continue;
                }
                parent.insert(key(&next), Some(at.clone()));
                if let Some(to) = seeds.iter().find(|s| same(&s.sym, &next)) {
                    let mut path = vec![label(&to.sym)];
                    let mut step = Some(at.clone());
                    while let Some(c) = step {
                        path.push(label(&c));
                        step = parent.get(&key(&c)).cloned().flatten();
                    }
                    path.reverse();
                    out.push(format!("`{}`", path.join("` → `")));
                }
                queue.push_back((next, depth + 1));
            }
        }
    }
    Ok(out)
}

/// Code files read and masked once per exploration.
struct Reader<'a> {
    s: &'a Shared,
    files: HashMap<String, Option<String>>,
    /// The declarations of the names called.
    declared: HashMap<String, Vec<CodeSymbol>>,
}

impl<'a> Reader<'a> {
    fn new(s: &'a Shared) -> Self {
        Reader {
            s,
            files: HashMap::new(),
            declared: HashMap::new(),
        }
    }

    /// Find nearby declarations called by name from `sym`, each with whether its path, its
    /// receiver's type or its standing bare says so of one call ([`fits`]).
    fn callees(&mut self, sym: &CodeSymbol) -> Result<Vec<(CodeSymbol, bool)>, String> {
        let s = self.s;
        let Some(lang) = code::lang_of(&sym.rel_path) else {
            return Ok(Vec::new());
        };
        let entry = self.files.entry(sym.rel_path.clone()).or_insert_with(|| {
            match s.vault.read_text(&sym.rel_path) {
                Ok(Read::Text(t)) => Some(code::mask_uses(lang, &t.text)),
                _ => None,
            }
        });
        let Some(masked) = entry else {
            return Ok(Vec::new());
        };
        let within = sym.byte_start as usize..sym.byte_end as usize;
        let mut names: Vec<String> = Vec::new();
        let mut reached: Vec<Vec<(Reach, bool)>> = Vec::new();
        for at in code::calls(masked, within.clone()) {
            let name = &masked[at.clone()];
            // `matches!(…)` calls no function of the name.
            let mac = masked[at.end..].trim_start().starts_with('!');
            let reach = code::reach(masked, at.clone(), within.start..at.start);
            match names.iter().position(|n| n == name) {
                _ if name == sym.name => {}
                Some(i) => reached[i].push((reach, mac)),
                None => {
                    names.push(name.to_string());
                    reached.push(vec![(reach, mac)]);
                }
            }
        }
        let asked = names.iter().filter(|n| !self.declared.contains_key(*n));
        let asked: Vec<String> = asked.cloned().collect();
        let every = i32::MAX as usize;
        let found = s.vault.symbols_named(&asked, "", every).map_err(fail)?;
        self.declared
            .extend(asked.into_iter().map(|n| (n, Vec::new())));
        for c in found {
            self.declared.entry(c.name.clone()).or_default().push(c);
        }
        let mut kept: HashMap<String, usize> = HashMap::new();
        let mut out = Vec::new();
        // Its own file's first.
        let of = |i: usize, own: bool| {
            let of = self.declared[&names[i]].iter();
            of.filter(move |c| (c.rel_path == sym.rel_path) == own)
                .map(move |c| (i, c))
        };
        for (i, c) in (0..names.len()).flat_map(|i| of(i, true).chain(of(i, false))) {
            let mac = c.kind == SymbolKind::Macro;
            let fitting = (reached[i].iter())
                .filter(|(r, m)| *m == mac && fits(r, sym, c, lang))
                .map(|(r, _)| *r != Reach::Dot(None));
            let Some(sure) = fitting
                .max()
                .filter(|_| c.kind.callable() && same_lang(c, sym) && s.shown(&c.rel_path))
            else {
                continue;
            };
            let n = kept.entry(c.name.clone()).or_default();
            *n += 1;
            if *n <= DEFS {
                out.push((c.clone(), sure));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    /// A parameter is bound in its declaration's signature, in any of the languages read.
    #[test]
    fn a_parameter_of_the_name_is_bound() {
        for signature in [
            "fn eventually(probe: impl Fn() -> bool) -> bool",
            "fn f(a: u8, mut probe: P)",
            "def f(self, probe=None)",
            "fun f(probe: () -> Boolean)",
        ] {
            assert!(super::binds(signature, "probe"), "{signature}");
        }
        assert!(!super::binds("fn f(probes: u8) -> Probe", "probe"));
    }
}
