//! A formula's TeX with its macros expanded and the commands that give their argument a class
//! rewritten where pulldown-latex 0.8 misreads them (ISSUES.md), into forms it reads as MathJax
//! sets them.
//!
//! pulldown-latex takes the argument of `\mathop` and `\operatorname` for the operator's name,
//! so `\mathop{\times}` showed `\times`, and it gives `\mathbin`, `\mathrel` and the like their
//! class only for a single character, not for a command such as `\times`. Even then its MathML
//! spaces an operator by the operator dictionary, not by its class, so a class command that
//! changes a symbol's class sets it as an ordinary atom with the space of the class around it.
//! It knows neither `\operatorname*` nor `\DeclareMathOperator`, and takes `\limits` only
//! after some functions.
//!
//! Its macros fall short of LaTeX's, so accent expands every macro itself before the rest is
//! read, as TeX expands one: a definition sets nothing where it stands, and a use stands for
//! its body with its arguments put in, so a class command in it is spaced where it lands.
//! braket's simple forms, which MathJax loads by itself, bm's `\bm` and `\mathscr` are defined for
//! a formula that uses them, and siunitx's and mhchem's commands are read after that
//! ([`packages`]). A command that sets the room its argument takes, `\phantom` say, is marked for
//! [`roomed`] to put its elements in the MathML.

use super::{mtable, packages};
use pulldown_latex::event::{Content, DelimiterType, Event, ScriptType, Visual};
use pulldown_latex::{Parser, Storage};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

/// The class commands pulldown-latex reads right when their argument is one character.
const CLASSES: [&str; 7] = [
    "mathbin",
    "mathrel",
    "mathord",
    "mathopen",
    "mathclose",
    "mathpunct",
    "mathinner",
];

/// The commands that define an operator or a macro, which holds for the whole page whichever
/// formula defines it.
const DEFINE: [&str; 7] = [
    "DeclareMathOperator",
    "DeclarePairedDelimiter",
    "newcommand",
    "renewcommand",
    "providecommand",
    "def",
    "let",
];

/// The file at a vault's root whose definitions every formula of the vault is read after.
pub const PREAMBLE: &str = "preamble.sty";

/// braket's simple forms, as braket.sty defines them but in a group for its `\mathinner`, which
/// pulldown-latex misreads, bm's `\bm`, and `\mathscr`, whose script letters Unicode has as one
/// alphabet with `\mathcal`'s: known under any page's macros, as MathJax loads them by itself. Its
/// `\set` is [`command`]'s.
static SHIM: LazyLock<HashMap<String, Macro>> = LazyLock::new(|| {
    let none = HashMap::new();
    let mut shim = Scope::new(&none);
    shim.read(SHIM_TEX);
    shim.own
});
const SHIM_TEX: &str = concat!(
    r"\newcommand{\bra}[1]{{\langle{#1}|}}",
    r"\newcommand{\ket}[1]{{|{#1}\rangle}}",
    r"\newcommand{\braket}[1]{{\langle{#1}\rangle}}",
    r"\newcommand{\bm}[1]{\boldsymbol{#1}}",
    r"\newcommand{\mathscr}[1]{\mathcal{#1}}",
);

/// The commands that set what room their argument takes or draw a frame round it, of which
/// pulldown-latex has no event, and the elements each puts it in. A lap moves what it holds by a
/// `transform`, as browsers dropped the `lspace` MathML 3 has for it.
const ROOMS: [(&str, &str, &str); 13] = [
    (
        "boxed",
        "<mrow style=\"border: 0.06em solid; padding: 0.3em\">",
        "</mrow>",
    ),
    ("phantom", "<mphantom>", "</mphantom>"),
    (
        "hphantom",
        "<mpadded height=\"0\" depth=\"0\"><mphantom>",
        "</mphantom></mpadded>",
    ),
    (
        "vphantom",
        "<mpadded width=\"0\"><mphantom>",
        "</mphantom></mpadded>",
    ),
    ("smash", "<mpadded height=\"0\" depth=\"0\">", "</mpadded>"),
    ("smash[t]", "<mpadded height=\"0\">", "</mpadded>"),
    ("smash[b]", "<mpadded depth=\"0\">", "</mpadded>"),
    ("mathrlap", "<mpadded width=\"0\">", "</mpadded>"),
    (
        "mathllap",
        "<mpadded width=\"0\"><mrow style=\"transform: translateX(-100%)\">",
        "</mrow></mpadded>",
    ),
    (
        "mathclap",
        "<mpadded width=\"0\"><mrow style=\"transform: translateX(-50%)\">",
        "</mrow></mpadded>",
    ),
    // What mhchem's bonds and arrows are put together with, by names no command has.
    (
        "0.1em up",
        "<mrow style=\"transform: translateY(-0.1em)\">",
        "</mrow>",
    ),
    (
        "0.1em down",
        "<mrow style=\"transform: translateY(0.1em)\">",
        "</mrow>",
    ),
    (
        "0.13em up",
        "<mrow style=\"transform: translateY(-0.13em)\">",
        "</mrow>",
    ),
];
/// How the MathML of the space that marks a group as one of [`ROOMS`] starts, a height no formula
/// asks for; the depth that ends it says which.
const ROOM: &str = "<mspace width=\"0em\" height=\"-8191em\" depth=\"";

/// How deep macros may expand inside each other's bodies, and how much they may write in all:
/// pulldown-latex's own bounds, which stop a macro that uses itself, one doubling itself too.
const DEPTH: usize = 64;
const BYTES: usize = 1 << 20;

/// How deep a formula's groups may nest: [`rewrite`] calls itself for each, and pulldown-latex
/// reads the whole of one again at every level.
const NESTING: usize = 256;

/// Why a formula nesting deeper fails.
const TOO_NESTED: &str = "groups nested too deep";

/// Why a formula whose macros do not stop fails.
const RECURSION: &str = "macro expansion limit exceeded (possible infinite recursion)";

/// The macros a formula is read after, each definition read once: a vault's `preamble.sty`,
/// then the definitions any formula of its page makes, as MathJax keeps those for the page. A
/// formula's own go over them, where it is read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Macros(Arc<HashMap<String, Macro>>);

impl Macros {
    /// The definitions of a `preamble.sty`, its comments taken out, each one that does not hold
    /// dropped alone and anything else, a `\usepackage` say, passed over.
    pub fn preamble(text: &str) -> Macros {
        Macros::default().with([uncommented(text).as_str()])
    }

    /// Whether it holds no macro, so a formula reads the same with it as without.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// These macros with the definitions `formulas` make over them, in their order: a page's.
    pub fn with<'a>(&self, formulas: impl IntoIterator<Item = &'a str>) -> Macros {
        let mut page = Scope::new(&self.0);
        for tex in formulas {
            page.read(tex);
        }
        if page.own.is_empty() {
            return self.clone();
        }
        let mut table = (*self.0).clone();
        table.extend(page.own);
        Macros(Arc::new(table))
    }
}

/// `text` without its comments: a `%` that is no `\%` to the end of its line, which TeX reads
/// as nothing, the line break too.
pub(super) fn uncommented(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                out.extend(chars.next());
            }
            '%' => {
                chars.by_ref().find(|&c| c == '\n');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Macros being defined over `base`, a page's over its preamble's or a formula's over its
/// page's: those defined so far, and the names a `\let` does not look up in `base`, those the
/// formula defines itself, whose meaning there is its own or a later formula's.
struct Scope<'b> {
    base: &'b HashMap<String, Macro>,
    own: HashMap<String, Macro>,
    hidden: HashSet<String>,
}

impl<'b> Scope<'b> {
    fn new(base: &'b HashMap<String, Macro>) -> Scope<'b> {
        Scope {
            base,
            own: HashMap::new(),
            hidden: HashSet::new(),
        }
    }

    /// The macro `name` is: its own, else its base's, else one of [`SHIM`].
    fn get(&self, name: &str) -> Option<&Macro> {
        (self.own.get(name))
            .or_else(|| self.base.get(name))
            .or_else(|| SHIM.get(name))
    }

    /// Takes in each definition `tex` makes, in order.
    fn read(&mut self, tex: &str) {
        let mut rest = tex;
        while let Some(i) = rest.find('\\') {
            let (cs, after) = control_sequence(&rest[i..]);
            rest = match DEFINE
                .contains(&&cs[1..])
                .then(|| definition(&cs[1..], after))
            {
                Some(Some((def, end))) => {
                    self.define(def);
                    end
                }
                _ => after,
            };
        }
    }

    /// Takes `def` in: `\providecommand` only for a name no macro has, and a `\let` of a macro
    /// as that macro is now.
    fn define(&mut self, def: Definition) {
        if def.provide && self.get(def.name).is_some() {
            return;
        }
        let token = def.mac.body.get(1..).filter(|_| def.mac.frozen);
        let mac = match token.filter(|t| !self.hidden.contains(*t) || self.own.contains_key(*t)) {
            Some(token) => self.get(token).cloned(),
            None => None,
        };
        self.own
            .insert(def.name.to_string(), mac.unwrap_or(def.mac));
    }
}

/// Where each definition in `tex` is written, and whether it is whole: one accent cannot read
/// runs to the end of `tex`, for pulldown-latex to say what is wrong with it.
pub(crate) fn definitions(tex: &str) -> Vec<(Range<usize>, bool)> {
    let mut out = Vec::new();
    let mut rest = tex;
    while let Some(i) = rest.find('\\') {
        let at = &rest[i..];
        let start = tex.len() - at.len();
        let (cs, after) = control_sequence(at);
        rest = match DEFINE
            .contains(&&cs[1..])
            .then(|| definition(&cs[1..], after))
        {
            Some(Some((_, end))) => {
                out.push((start..tex.len() - end.len(), true));
                end
            }
            Some(None) => {
                out.push((start..tex.len(), false));
                after
            }
            None => after,
        };
    }
    out
}

/// Whether `text` may hold a definition: a quick test before its formulas are read for
/// [`Macros::with`].
pub(crate) fn may_define(text: &str) -> bool {
    let commands = [
        "\\DeclareMathOperator",
        "\\DeclarePairedDelimiter",
        "newcommand",
        "\\providecommand",
        "\\def",
        "\\let",
    ];
    commands.iter().any(|c| text.contains(c))
}

/// `tex` with the macros it uses, `macros`' or its own, expanded and every class command
/// pulldown-latex would misread rewritten, or why its macros cannot be expanded.
pub(super) fn atoms<'t>(tex: &'t str, macros: &Macros) -> Result<Cow<'t, str>, &'static str> {
    if nested(tex, "{", "}") > NESTING {
        return Err(TOO_NESTED);
    }
    let shim = ["\\bra", "\\ket", "\\bm", "\\mathscr"];
    let tex = match macros.0.is_empty() && !may_define(tex) && !shim.iter().any(|c| tex.contains(c))
    {
        true => Cow::Borrowed(tex),
        false => expand(tex, macros)?,
    };
    let commands = [
        "\\math",
        "\\operatorname",
        "limits",
        "\\set",
        "\\boxed",
        "phantom",
        "\\smash",
        "\\prescript",
        "\\tag",
        "\\notag",
        "\\nonumber",
    ];
    let packaged = packages::used(&tex);
    if packaged.is_none() && !commands.iter().any(|c| tex.contains(c)) {
        return Ok(tex);
    }
    // physics nests in parentheses and brackets too.
    let (open, close) = if packaged.is_some() {
        ("{([", "})]")
    } else {
        ("{", "}")
    };
    if nested(&tex, open, close) > NESTING {
        return Err(TOO_NESTED);
    }
    if packaged.is_some() && tex.len() > packages::BYTES {
        return Err(packages::UNREAD);
    }
    let out = rewrite(&tex);
    match packaged.and_then(|_| packages::used(&out)) {
        Some(unread) => Err(unread),
        None => Ok(Cow::Owned(out)),
    }
}

/// How deep `tex` nests its groups, which one of `open` starts and one of `close` ends.
fn nested(tex: &str, open: &str, close: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0);
    let mut chars = tex.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            c if open.contains(c) => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            c if close.contains(c) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// A definition as accent reads it: the name it defines, without its backslash, whether it
/// defines it only where it is not yet, as `\providecommand` does, and the macro.
struct Definition<'a> {
    name: &'a str,
    provide: bool,
    mac: Macro,
}

/// A macro: the default of its first argument where that is optional, the parameter text the
/// rest are read by, as `\def` writes it, and its body. A declared operator is one too, standing
/// for `\operatorname` and its name, and so is a `\let` name for a command that is no macro,
/// whose body is `frozen`: written out as it stands, never read again, as TeX's `\let` keeps
/// what the command was. mathtools' paired delimiter is one whose body is the left one and `right`
/// the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Macro {
    default: Option<String>,
    params: String,
    body: String,
    frozen: bool,
    right: Option<String>,
}

impl Macro {
    /// The body with the arguments its parameters read from `after` put in, and what follows
    /// them; `None` where `after` does not hold them.
    fn expand<'a>(&self, after: &'a str) -> Option<(String, &'a str)> {
        if let Some(right) = &self.right {
            let (star, after) = star(after);
            let (size, after) = match star {
                true if optional(after).is_some() => return None,
                true => ("\\left", after),
                false => optional(after).unwrap_or(("", after)),
            };
            let (arg, rest) = argument(after)?;
            return Some((fence(size.trim(), &self.body, arg, right)?, rest));
        }
        let mut args = Vec::new();
        let mut rest = after;
        if let Some(default) = &self.default {
            match optional(rest) {
                Some((arg, after)) => {
                    args.push(arg);
                    rest = after;
                }
                None => args.push(default),
            }
        }
        // What stands before the first parameter and after each delimits it.
        let mut params = self.params.split('#');
        let lead = params.next().unwrap_or_default();
        if !lead.is_empty() {
            rest = rest.trim_start().strip_prefix(lead)?;
        }
        for param in params {
            let (arg, after) = match &param[1..] {
                "" => argument(rest)?,
                delimiter => delimited(rest, delimiter)?,
            };
            args.push(arg);
            rest = after;
        }
        Some((substitute(&self.body, &args)?, rest))
    }
}

/// The definition `\command` makes of what follows it, `after`, and what follows the definition;
/// `None` where it is not one accent can read, its parameters not numbered from one, say, or
/// its body using one it does not have.
fn definition<'a>(command: &str, after: &'a str) -> Option<(Definition<'a>, &'a str)> {
    let plain = |name, body: &str| Definition {
        name,
        provide: false,
        mac: Macro {
            body: body.to_string(),
            ..Macro::default()
        },
    };
    match command {
        "DeclareMathOperator" => {
            let (star, after) = star(after);
            let (cs, after) = argument(after)?;
            let (text, rest) = argument(after)?;
            let name = cs.trim().strip_prefix('\\')?;
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            let star = if star { "*" } else { "" };
            Some((
                plain(name, &format!("\\operatorname{star}{{{text}}}")),
                rest,
            ))
        }
        "DeclarePairedDelimiter" => {
            let (cs, after) = argument(after)?;
            let (name, _) = name(cs.trim()).filter(|(_, tail)| tail.is_empty())?;
            let (left, after) = argument(after)?;
            let (right, rest) = argument(after)?;
            let mut def = plain(&name[1..], left.trim());
            def.mac.right = Some(right.trim().to_string());
            Some((def, rest))
        }
        "newcommand" | "renewcommand" | "providecommand" => {
            let (cs, after) = argument(star(after).1)?;
            let (name, _) = name(cs.trim()).filter(|(_, tail)| tail.is_empty())?;
            let (count, after) = match optional(after) {
                Some((count, after)) => (count.trim().parse().ok().filter(|&n| n <= 9)?, after),
                None => (0, after),
            };
            let (default, after) = match optional(after) {
                Some((default, after)) if count > 0 => (Some(default.to_string()), after),
                Some(_) => return None,
                None => (None, after),
            };
            let (body, rest) = argument(after)?;
            substitute(body, &[""; 9][..count])?;
            let first = 1 + usize::from(default.is_some());
            let mac = Macro {
                default,
                params: (first..=count).map(|i| format!("#{i}")).collect(),
                body: body.to_string(),
                ..Macro::default()
            };
            let provide = command == "providecommand";
            let name = &name[1..];
            Some((Definition { name, provide, mac }, rest))
        }
        "def" => {
            let (name, after) = name(after.trim_start())?;
            let (params, _) = after.split_once('{')?;
            if params.contains(['}', '%']) {
                return None;
            }
            let (body, rest) = argument(&after[params.len()..])?;
            let params = params.trim_start();
            let numbered = (params.split('#').skip(1).zip(1..))
                .all(|(p, n): (&str, u8)| n <= 9 && p.as_bytes().first() == Some(&(b'0' + n)));
            if !numbered {
                return None;
            }
            substitute(body, &[""; 9][..params.matches('#').count()])?;
            let mac = Macro {
                params: params.to_string(),
                body: body.to_string(),
                ..Macro::default()
            };
            let name = &name[1..];
            let provide = false;
            Some((Definition { name, provide, mac }, rest))
        }
        "let" => {
            let (name, after) = name(after.trim_start())?;
            let after = after.trim_start();
            let after = after.strip_prefix('=').unwrap_or(after).trim_start();
            if after.starts_with(['{', '}']) {
                return None;
            }
            let (token, rest) = argument(after)?;
            let mut def = plain(&name[1..], token);
            def.mac.frozen = true;
            Some((def, rest))
        }
        _ => None,
    }
}

/// `body` with each `#n` the `n`th of `args` and each `##` one `#`, a command's name kept from
/// running on into a letter beside an argument; `None` where a `#` is neither.
pub(super) fn substitute(body: &str, args: &[&str]) -> Option<String> {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    let mut filled = false;
    while let Some(c) = chars.next() {
        let letter = c.is_ascii_alphabetic();
        if letter && filled && ends_in_word(&out) {
            out.push(' ');
        }
        filled = false;
        match c {
            '\\' => {
                out.push(c);
                out.extend(chars.next());
            }
            '#' => match chars.next()? {
                '#' => out.push('#'),
                n => {
                    let arg = args.get((n.to_digit(10)? as usize).checked_sub(1)?)?;
                    if arg.starts_with(|c: char| c.is_ascii_alphabetic()) && ends_in_word(&out) {
                        out.push(' ');
                    }
                    out.push_str(arg);
                    filled = true;
                }
            },
            _ => out.push(c),
        }
    }
    Some(out)
}

/// `tex` with every macro expanded, as TeX expands one: a definition sets nothing where it
/// stands, and a use stands for its body with the arguments it takes put in, read again with
/// what follows it after what precedes it. As the argument of what precedes it, it is that whole
/// argument, as TeX takes one. Fails where a use lacks an argument, or macros nest deeper than
/// [`DEPTH`] or write more than [`BYTES`].
fn expand<'t>(tex: &'t str, macros: &Macros) -> Result<Cow<'t, str>, &'static str> {
    let mut scope = Scope::new(&macros.0);
    if may_define(tex) {
        let none = HashMap::new();
        let mut own = Scope::new(&none);
        own.read(tex);
        scope.hidden = own.own.into_keys().collect();
    } else if !(tex.match_indices('\\'))
        .any(|(i, _)| scope.get(&control_sequence(&tex[i..]).0[1..]).is_some())
    {
        // It names no macro: most formulas, under a preamble too.
        return Ok(Cow::Borrowed(tex));
    }
    let mut out = String::with_capacity(tex.len());
    // Where each expansion still being read ends, as the length of the text after it, which
    // expanding what follows leaves as it is.
    let mut ends: Vec<usize> = Vec::new();
    let mut bytes = 0;
    let mut text = Cow::Borrowed(tex);
    let mut at = 0;
    // ponytail: each expansion copies the rest of the formula, quadratic in a formula's uses;
    // fine for formulas of a few kB, a rope if a longer one ever is slow.
    while let Some(i) = text[at..].find('\\') {
        out.push_str(&text[at..at + i]);
        let rest = &text[at + i..];
        let (cs, after) = control_sequence(rest);
        let name = &cs[1..];
        if let Some((def, after)) = DEFINE
            .contains(&name)
            .then(|| definition(name, after))
            .flatten()
        {
            scope.define(def);
            at = text.len() - after.len();
            continue;
        }
        let Some(mac) = scope.get(name) else {
            out.push_str(cs);
            at = text.len() - after.len();
            continue;
        };
        while ends.last().is_some_and(|&end| end >= rest.len()) {
            ends.pop();
        }
        let (body, after) = mac.expand(after).ok_or("expected an argument")?;
        bytes += body.len();
        if ends.len() >= DEPTH || bytes > BYTES {
            return Err(RECURSION);
        }
        let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphabetic());
        let mut body = match argument_after(&out) {
            true => format!("{{{body}}}"),
            false if letter(out.chars().last()) && letter(body.chars().next()) => {
                format!(" {body}")
            }
            false => body,
        };
        if ends_in_word(&body) && letter(after.chars().next()) {
            body.push(' ');
        }
        if mac.frozen {
            out.push_str(&body);
            at = text.len() - after.len();
            continue;
        }
        ends.push(after.len());
        text = Cow::Owned(body + after);
        at = 0;
    }
    out.push_str(&text[at..]);
    Ok(Cow::Owned(out))
}

/// `inner` between the delimiters `left` and `right`, a `.` for none, grown to it by `\left`, as
/// large as `\big` or one of its like says, or at their own size for no `size`, where a bar is the
/// opening or closing one, which pulldown-latex keeps from growing with what stands beside it.
/// `None` for another size.
pub(super) fn fence(size: &str, left: &str, inner: &str, right: &str) -> Option<String> {
    let bar = |c: &str, side: char| match c {
        "." => String::new(),
        "|" | "\\vert" => format!("\\{side}vert"),
        "\\|" | "\\Vert" => format!("\\{side}Vert"),
        c => c.to_string(),
    };
    Some(match size {
        "\\left" => format!("\\left{left} {inner}\\right{right}"),
        "" => format!("{} {inner}{}", bar(left, 'l'), bar(right, 'r')),
        "\\big" | "\\Big" | "\\bigg" | "\\Bigg" => {
            let sized = |c: &str, side: char| match c {
                "." => String::new(),
                c => format!("{size}{side}{c}"),
            };
            format!("{} {inner}{}", sized(left, 'l'), sized(right, 'r'))
        }
        _ => return None,
    })
}

/// The name of the control sequence `s` starts with, backslash and all, and what follows it.
fn name(s: &str) -> Option<(&str, &str)> {
    s.starts_with('\\')
        .then(|| control_sequence(s))
        .filter(|(cs, _)| cs.len() > 1)
}

/// An optional argument in brackets after any spaces, and what follows it.
pub(super) fn optional(s: &str) -> Option<(&str, &str)> {
    delimited(s.trim_start().strip_prefix('[')?, "]")
}

/// `tex`, or an argument in it, with each class command rewritten.
pub(super) fn rewrite(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    let mut rest = tex;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        let before = out.trim_end().chars().last();
        let (cs, after) = control_sequence(&rest[i..]);
        rest = match command(&cs[1..], after, before) {
            Some((rewritten, after)) => {
                out.push_str(&rewritten);
                after
            }
            None => {
                out.push_str(cs);
                after
            }
        };
    }
    out.push_str(rest);
    out
}

/// The command `\name` and what follows it rewritten, or `None` where pulldown-latex reads it
/// right as it is; `before` is the last of what stands before it.
fn command<'a>(name: &str, after: &'a str, before: Option<char>) -> Option<(String, &'a str)> {
    match name {
        "mathop" => {
            let (arg, rest) = argument(after)?;
            Some(op(arg, "mathord", "", rest))
        }
        "operatorname" => {
            let (star, after) = star(after);
            let (arg, rest) = argument(after)?;
            Some(operatorname(arg, star, rest))
        }
        // braket's `\set`, its first bar a `\mid` as MathJax's braket sets it, which no macro
        // can write.
        "set" => {
            let (arg, rest) = argument(after)?;
            let set = match bar(arg) {
                Some(i) => format!("{{{}}}\\mid{{{}}}", &arg[..i], &arg[i + 1..]),
                None => format!("{{{arg}}}"),
            };
            Some((format!("{{\\{{\\,{}\\,\\}}}}", rewrite(&set)), rest))
        }
        // mathtools' scripts before their base, set close to it: once unseen for the room of the
        // wider, then each lapped over it from the right.
        "prescript" => {
            let (sup, after) = argument(after)?;
            let (sub, after) = argument(after)?;
            let (base, rest) = argument(after)?;
            // Each holds its arguments twice, so one inside another would double with each level.
            if [sup, sub, base].iter().any(|a| a.contains("\\prescript")) {
                return None;
            }
            let scripts = |set| format!("^{{\\{set}{{{sup}}}}}_{{\\{set}{{{sub}}}}}");
            let (room, ink) = (scripts("hphantom"), scripts("mathllap"));
            let tex = format!("{{}}{room}{{\\vphantom{{{base}}}}}{ink}{{{base}}}");
            Some((rewrite(&tex), rest))
        }
        // amsmath's tag, text with formulas in it, marked for [`mtable::tagged`].
        "tag" => {
            let (star, after) = star(after);
            let (arg, rest) = argument(after)?;
            let label = if star { arg } else { &format!("({arg})") };
            let mut tex = format!("{{{}", mtable::TAG);
            for (i, piece) in label.split('$').enumerate() {
                match i % 2 {
                    0 if piece.contains(['\\', '{', '}']) => return None,
                    0 => tex += &format!("\\text{{{piece}}}"),
                    _ => tex += &format!("{{{}}}", rewrite(piece)),
                }
            }
            (label.matches('$').count() % 2 == 0).then(|| (tex + "}", rest))
        }
        // No line is numbered, so there is no number to leave out.
        "notag" | "nonumber" => Some((" ".to_string(), after)),
        "text" | "textrm" | "textbf" | "textit" | "textsf" | "texttt" => {
            let (arg, rest) = argument(after)?;
            Some((packages::text(name, arg)?, rest))
        }
        _ if CLASSES.contains(&name) => {
            let (arg, rest) = argument(after)?;
            // Nothing before it in its group, or an opening delimiter: no atom to space it from.
            let first = matches!(before, None | Some('{' | '&' | '(' | '[' | '\\'));
            Some(class(name, arg, rest, first))
        }
        // `\sin\limits`: pulldown-latex takes `\limits` after `\mathop` alone of the functions.
        _ => {
            if let Some(read) = packages::command(name, after, before).or_else(|| room(name, after))
            {
                return Some(read);
            }
            let next = after.trim_start();
            let modifier = next.starts_with('\\').then(|| control_sequence(next).0);
            if !matches!(modifier, Some("\\limits" | "\\nolimits")) {
                return None;
            }
            let function = content(&format!("\\{name}"), |c| match c {
                Content::Function(f) => Some(f.to_string()),
                _ => None,
            })?;
            Some((format!("\\mathop{{{function}}}"), after))
        }
    }
}

/// `\name{arg}`, one of [`ROOMS`], as a group its mark starts, and what follows it. `\smash` takes
/// a side and a lap a style in brackets, and a box is in display style. A lone operator is an
/// ordinary atom, which the space round an operator is not part of.
fn room<'a>(name: &str, after: &'a str) -> Option<(String, &'a str)> {
    ROOMS.iter().find(|(room, ..)| *room == name)?;
    let (option, after) = optional(after).unwrap_or(("", after));
    let (arg, rest) = argument(after)?;
    let (name, style) = match name {
        "smash" if !option.is_empty() => (&*format!("smash[{option}]"), ""),
        "boxed" => (name, "\\displaystyle"),
        _ => (name, option),
    };
    let arg = match symbol(arg) {
        Some((c, "mathbin" | "mathrel" | "mathpunct")) => format!("\\mathord{{{c}}}"),
        _ => rewrite(arg),
    };
    Some((marked(name, &format!("{style} {arg}"))?, rest))
}

/// `tex` as a group marked for the elements of [`ROOMS`]' `name`.
pub(super) fn marked(name: &str, tex: &str) -> Option<String> {
    let at = ROOMS.iter().position(|(room, ..)| *room == name)?;
    Some(format!("{{\\Space{{0em}}{{-8191em}}{{{at}em}}{tex}}}"))
}

/// `mathml` with the elements of [`ROOMS`] in place of each mark, round the rest of its row.
pub(super) fn roomed(mathml: String) -> String {
    if !mathml.contains(ROOM) {
        return mathml;
    }
    let mut out = String::with_capacity(mathml.len());
    // What closes before the end of each row open.
    let mut rows: Vec<&str> = Vec::new();
    let mut rest = mathml.as_str();
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let mark = rest
            .strip_prefix(ROOM)
            .and_then(|s| s.split_once("em\" />"));
        let room = mark.and_then(|(n, after)| Some((ROOMS.get(n.parse::<usize>().ok()?)?, after)));
        if let (Some(((_, open, close), after)), Some(row)) = (room, rows.last_mut()) {
            out.push_str(open);
            *row = close;
            rest = after;
            continue;
        }
        if rest.starts_with("<mrow") {
            rows.push("");
        } else if rest.starts_with("</mrow>") {
            out.push_str(rows.pop().unwrap_or_default());
        }
        out.push('<');
        rest = &rest[1..];
    }
    out + rest
}

/// `\operatorname`'s argument set upright, as MathJax sets it, with its limits beside it, or
/// above and below in display where starred, and what follows it. A plain name without the star
/// pulldown-latex reads right it
fn operatorname<'a>(arg: &str, star: bool, rest: &'a str) -> (String, &'a str) {
    let arg = arg.trim();
    if !star && plain(arg) {
        return (format!("\\operatorname{{{arg}}}"), rest);
    }
    op(arg, "mathrm", if star { "" } else { "\\nolimits" }, rest)
}

/// An operator of `arg` that pulldown-latex reads right, followed by `limits`, and what follows
/// it. A symbol is its character, made the operator itself; a name, plain or upright, is set as
/// `\sin` is; anything else, a single letter too, which pulldown-latex would make an operator
/// symbol, is a group in `font`, whose limits `\mathop` places as it does a symbol's.
fn op<'a>(arg: &str, font: &str, limits: &str, rest: &'a str) -> (String, &'a str) {
    let arg = arg.trim();
    if let Some((c, _)) = symbol(arg) {
        return (format!("\\mathop{{{c}}}{limits}"), rest);
    }
    if let Some(name) = upright(arg)
        .or(plain(arg).then_some(arg))
        .filter(|name| name.chars().nth(1).is_some())
    {
        return (format!("\\mathop{{{name}}}{limits}"), rest);
    }
    // pulldown-latex spaces a function's name from what follows, but not a group: the thin space
    // TeX sets between an operator and an ordinary atom goes after the group's limits.
    let (modifiers, rest) = modifiers(rest);
    let (scripts, rest) = scripts(rest);
    let thin = if ordinary_next(rest) { "\\," } else { "" };
    let group = rewrite(arg);
    let op = format!("\\mathop\\{font}{{{group}}}{limits}{modifiers}{scripts}{thin}");
    (op, rest)
}

/// `\name{arg}`, a class command but `\mathop`, and what follows it. A symbol of that class
/// already, or any symbol where the class takes no space, is that class's to pulldown-latex, and
/// one operator, as `\overset{!}{=}` is, is spaced as its core is. Anything else is an ordinary
/// atom with the space of the class on each side that has a neighbour, after its scripts: a run
/// of symbols set close, as TeX sets `:=`, or the group it is.
fn class<'a>(name: &str, arg: &str, rest: &'a str, first: bool) -> (String, &'a str) {
    let (before, after) = spaces(name);
    let pieces = pieces(arg).unwrap_or_default();
    match pieces[..] {
        [
            Piece {
                symbol: Some((c, class)),
                ..
            },
        ] if class == name || before.is_empty() && after.is_empty() => {
            return (format!("\\{name}{{{c}}}"), rest);
        }
        [
            Piece {
                symbol: None,
                operator: true,
            },
        ] => return (format!("\\{name}{{{}}}", rewrite(arg)), rest),
        _ if before.is_empty() && after.is_empty() => {
            return (format!("\\{name}{{{}}}", rewrite(arg)), rest);
        }
        _ => {}
    }
    let symbols: Option<String> = (pieces.iter())
        .map(|p| p.symbol.map(|(c, _)| format!("\\mathord{{{c}}}")))
        .collect();
    let atom = symbols
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| rewrite(arg));
    let (scripts, rest) = scripts(rest);
    let before = if first { "" } else { before };
    let after = if ends(rest) { "" } else { after };
    (format!("{before}\\mathord{{{atom}}}{scripts}{after}"), rest)
}

/// The scripts after an atom, their arguments rewritten, and what follows them.
fn scripts(mut rest: &str) -> (String, &str) {
    let mut out = String::new();
    loop {
        let next = rest.trim_start();
        let Some(mark) = next.chars().next().filter(|c| matches!(c, '_' | '^')) else {
            break;
        };
        let Some((arg, after)) = argument(&next[1..]) else {
            break;
        };
        out.push_str(&format!("{mark}{{{}}}", rewrite(arg)));
        rest = after;
    }
    (out, rest)
}

/// Whether what follows `out` is the argument of what precedes it: a script's, or a command's
/// that cannot stand alone, as `\hat` and `\frac` cannot.
fn argument_after(out: &str) -> bool {
    let before = out.trim_end();
    let word = before.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    if word.len() == before.len() {
        return before.ends_with(['^', '_']);
    }
    let storage = Storage::new();
    let cs = &before[word.len().saturating_sub(1)..];
    word.ends_with('\\') && Parser::new(cs, &storage).any(|e| e.is_err())
}

/// The `\limits` and `\nolimits` after an operator, and what follows them.
fn modifiers(mut rest: &str) -> (String, &str) {
    let mut out = String::new();
    loop {
        let next = rest.trim_start();
        let (cs, after) = match next.starts_with('\\') {
            true => control_sequence(next),
            false => break,
        };
        if !matches!(cs, "\\limits" | "\\nolimits") {
            break;
        }
        out.push_str(cs);
        rest = after;
    }
    (out, rest)
}

/// Whether an ordinary atom follows, which TeX sets a thin space before after an operator: not
/// a relation, a binary operator, a delimiter or punctuation, which space or fence themselves,
/// nor a function's name, which pulldown-latex spaces, nor a space or the end of the group.
pub(super) fn ordinary_next(rest: &str) -> bool {
    let next = rest.trim_start();
    if ends(next) {
        return false;
    }
    if next.starts_with('{') {
        return true;
    }
    let Some((token, _)) = argument(next) else {
        return false;
    };
    let storage = Storage::new();
    match Parser::new(token, &storage).collect::<Result<Vec<_>, _>>() {
        // A command that takes arguments: a fraction, a root, a font, `\left`.
        Err(_) => true,
        Ok(events) => matches!(
            events.first(),
            Some(Event::Content(
                Content::Ordinary { .. } | Content::Number(_) | Content::LargeOp { .. }
            ))
        ),
    }
}

/// The space TeX sets on either side of an atom of the class `\name` gives, between ordinary
/// atoms, as the commands pulldown-latex reads: a medium space round a binary operator, a thick
/// one round a relation, a thin one after punctuation and round an inner atom.
fn spaces(name: &str) -> (&'static str, &'static str) {
    match name {
        "mathbin" => ("\\:", "\\:"),
        "mathrel" => ("\\;", "\\;"),
        "mathpunct" => ("", "\\,"),
        "mathinner" => ("\\,", "\\,"),
        _ => ("", ""),
    }
}

/// Whether `rest` holds nothing more of its group to space an atom from: the end of the group,
/// of a cell or line, or a closing delimiter.
fn ends(rest: &str) -> bool {
    let next = rest.trim_start();
    next.is_empty()
        || next.starts_with(['}', '&', ')', ']'])
        || ["\\\\", "\\right", "\\end"]
            .iter()
            .any(|e| next.starts_with(e))
}

/// One atom of what pulldown-latex reads: its character and the class command of its class
/// where it is a single symbol, and whether it is an operator, decorated or not, which MathML
/// spaces as that operator.
#[derive(Clone, Copy)]
struct Piece {
    symbol: Option<(char, &'static str)>,
    operator: bool,
}

/// The atoms of `tex` at its top level; `None` where it does not parse.
fn pieces(tex: &str) -> Option<Vec<Piece>> {
    let storage = Storage::new();
    let events: Vec<Event> = Parser::new(tex, &storage)
        .filter(|e| !matches!(e, Ok(Event::StateChange(_))))
        .collect::<Result<_, _>>()
        .ok()?;
    let mut rest = &events[..];
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (p, after) = piece(rest)?;
        out.push(p);
        rest = after;
    }
    Some(out)
}

/// The first atom of `events`, and the events after it.
fn piece<'e, 'a>(events: &'e [Event<'a>]) -> Option<(Piece, &'e [Event<'a>])> {
    let plain = |operator| Piece {
        symbol: None,
        operator,
    };
    let (first, mut rest) = events.split_first()?;
    let piece = match first {
        Event::Content(c) => Piece {
            symbol: symbol_of(c),
            operator: !matches!(
                c,
                Content::Ordinary { .. }
                    | Content::Number(_)
                    | Content::Text(_)
                    | Content::Function(_)
            ),
        },
        // A base and its one or two scripts, decorating it.
        Event::Script { ty, .. } => {
            let (base, after) = piece(rest)?;
            rest = after;
            for _ in 0..if *ty == ScriptType::SubSuperscript {
                2
            } else {
                1
            } {
                rest = piece(rest)?.1;
            }
            plain(base.operator)
        }
        Event::Visual(visual) => {
            let (inner, after) = piece(rest)?;
            rest = after;
            if matches!(visual, Visual::Root | Visual::Fraction(_)) {
                rest = piece(rest)?.1;
            }
            plain(*visual == Visual::Negation && inner.operator)
        }
        Event::Begin(_) => {
            let mut inside = Vec::new();
            while !matches!(rest.first(), None | Some(Event::End)) {
                let (p, after) = piece(rest)?;
                inside.push(p);
                rest = after;
            }
            rest = rest.get(1..)?;
            plain(matches!(inside[..], [Piece { operator: true, .. }]))
        }
        _ => plain(false),
    };
    Some((piece, rest))
}

/// The one symbol `arg` is, such as `×` for `\times`, and the class command of its class.
fn symbol(arg: &str) -> Option<(char, &'static str)> {
    content(arg, symbol_of)
}

/// The symbol `c` is, and the class command of its class, though not a letter, which keeps its
/// look as the group pulldown-latex makes of it, nor a sized or small one such as `\big|`,
/// whose character is set at its natural size; a brace or another character special to TeX
/// cannot stand in for its command.
fn symbol_of(c: &Content) -> Option<(char, &'static str)> {
    let symbol = match *c {
        Content::BinaryOp {
            content,
            small: false,
        } => (content, "mathbin"),
        Content::LargeOp {
            content,
            small: false,
        } => (content, "mathop"),
        Content::Delimiter {
            content,
            size: None,
            ty,
        } => match ty {
            DelimiterType::Open => (content, "mathopen"),
            DelimiterType::Close => (content, "mathclose"),
            DelimiterType::Fence => (content, "mathord"),
        },
        Content::Punctuation(content) => (content, "mathpunct"),
        Content::Ordinary {
            content,
            stretchy: false,
        } if !content.is_alphanumeric() => (content, "mathord"),
        Content::Relation {
            content,
            small: false,
        } => {
            let mut buf = [0; 8];
            let text = std::str::from_utf8(content.encode_utf8_to_buf(&mut buf)).ok()?;
            let mut chars = text.chars();
            let c = chars.next()?;
            (chars.next().is_none().then_some(c)?, "mathrel")
        }
        _ => return None,
    };
    (!"{}%&#_^~\\$".contains(symbol.0)).then_some(symbol)
}

/// The name `\rm name` or `\mathrm{name}` sets upright.
fn upright(arg: &str) -> Option<&str> {
    let name = match arg.strip_prefix("\\rm") {
        Some(name) if name.starts_with(char::is_whitespace) => name.trim(),
        _ => arg.strip_prefix("\\mathrm{")?.strip_suffix('}')?,
    };
    plain(name).then_some(name)
}

/// Whether `s` is a name pulldown-latex can set as written.
fn plain(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-')
}

/// What `read` makes of `tex`, where pulldown-latex reads it as one piece of content.
fn content<T>(tex: &str, read: impl FnOnce(&Content) -> Option<T>) -> Option<T> {
    let storage = Storage::new();
    let events = Parser::new(tex, &storage)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    match &events[..] {
        [Event::Content(c)] => read(c),
        _ => None,
    }
}

/// The control sequence `s` starts with, backslash included, and what follows it: the run of
/// letters after the backslash, or the one character that is not a letter.
pub(super) fn control_sequence(s: &str) -> (&str, &str) {
    let name = &s[1..];
    let len = match name.find(|c: char| !c.is_ascii_alphabetic()) {
        Some(0) => name.chars().next().map_or(0, char::len_utf8),
        Some(n) => n,
        None => name.len(),
    };
    s.split_at(1 + len)
}

/// A command's argument, as TeX reads one after any spaces: a braced group's content, or a
/// single token; and what follows it. `None` at the end of a group or for an unclosed one.
pub(super) fn argument(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let Some(group) = s.strip_prefix('{') else {
        if s.starts_with('\\') {
            return Some(control_sequence(s));
        }
        let c = s.chars().next().filter(|&c| c != '}')?;
        return Some(s.split_at(c.len_utf8()));
    };
    let mut depth = 0;
    let mut chars = group.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '{' => depth += 1,
            '}' if depth == 0 => return Some((&group[..i], &group[i + 1..])),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// What `s` holds before `delimiter` outside any group, and what follows the delimiter, as TeX
/// reads a delimited argument: a group that is the whole of it loses its braces.
pub(super) fn delimited<'a>(s: &'a str, delimiter: &str) -> Option<(&'a str, &'a str)> {
    let mut depth = 0;
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        if depth == 0 && s[i..].starts_with(delimiter) {
            let arg = match argument(&s[..i]) {
                Some((group, "")) if s.trim_start().starts_with('{') => group,
                _ => &s[..i],
            };
            return Some((arg, &s[i + delimiter.len()..]));
        }
        match c {
            '\\' => {
                chars.next();
            }
            '{' => depth += 1,
            '}' if depth == 0 => return None,
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Where the first bar of `arg` is outside any group, not one a sizing command such as `\left`
/// or `\big` takes: braket's `\set` makes it a `\mid`.
fn bar(arg: &str) -> Option<usize> {
    let mut depth = 0;
    let mut i = 0;
    while let Some(c) = arg[i..].chars().next() {
        let mut next = i + c.len_utf8();
        match c {
            '\\' => {
                let (cs, after) = control_sequence(&arg[i..]);
                next = arg.len() - after.len();
                let name = &cs[1..];
                let sizing = ["left", "right", "middle"].contains(&name)
                    || name.starts_with("big")
                    || name.starts_with("Big");
                if sizing && after.trim_start().starts_with('|') {
                    next = arg.len() - after.trim_start().len() + 1;
                }
            }
            '{' => depth += 1,
            '}' => depth -= 1,
            '|' if depth == 0 => return Some(i),
            _ => {}
        }
        i = next;
    }
    None
}

/// Whether `s` ends in a command's name, which a letter after it would run on.
fn ends_in_word(s: &str) -> bool {
    let word = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let slashes = word.len() - word.trim_end_matches('\\').len();
    word.len() < s.len() && slashes % 2 == 1
}

/// Whether a starred form follows, as `\operatorname*`, and what follows the star.
fn star(s: &str) -> (bool, &str) {
    match s.trim_start().strip_prefix('*') {
        Some(rest) => (true, rest),
        None => (false, s),
    }
}
