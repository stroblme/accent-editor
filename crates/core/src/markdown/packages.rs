//! siunitx's numbers and units and mhchem's `\ce`, written as the TeX pulldown-latex reads, so a
//! formula has both without a definition wherever accent shows one.
//!
//! The syntax is that of siunitx's manual (v3) and of mhchem's for MathJax, and the look that of
//! siunitx's default settings and of MathJax's mhchem. Both guess at what they do not know, which
//! can print another unit or formula than the one meant, `\ce{Fe0.95O}` as Fe₀·95O say. Here
//! anything that is not surely read is `None`, for the formula to show its source with a warning.

use super::atoms::{argument, control_sequence, delimited, marked, optional, rewrite};
use super::physics;
use regex::{Captures, Regex};
use std::sync::LazyLock;

/// The commands read here.
const COMMANDS: [&str; 13] = [
    "num", "numlist", "numrange", "unit", "si", "qty", "SI", "qtylist", "SIlist", "qtyrange",
    "SIrange", "ang", "ce",
];

/// Why a formula one of [`COMMANDS`] is still in after [`command`] fails.
pub(super) const UNREAD: &str = "a number, unit or chemical formula accent cannot read";

/// How long a formula with one of [`COMMANDS`] may be, and how much one list in it may write, whose
/// every number takes the whole unit.
pub(super) const BYTES: usize = 1 << 14;

/// Why `tex` cannot be read where one of [`COMMANDS`] or a command of [`physics`] is left in it.
pub(super) fn used(tex: &str) -> Option<&'static str> {
    let mut rest = tex;
    while let Some(i) = rest.find('\\') {
        let (cs, after) = control_sequence(&rest[i..]);
        if COMMANDS.contains(&&cs[1..]) {
            return Some(UNREAD);
        }
        if physics::known(&cs[1..]) {
            return Some(physics::UNREAD);
        }
        rest = after;
    }
    None
}

/// The command `\name` and its arguments, `after`, as pulldown-latex reads them, and what follows
/// them; `None` for another command. One that cannot be read stays, with nothing after it, for
/// [`used`] to find: reading on would read what it holds once more at every level.
///
/// `before` is the last of what stands before the command.
pub(super) fn command<'a>(
    name: &str,
    after: &'a str,
    before: Option<char>,
) -> Option<(String, &'a str)> {
    let group = |(tex, rest)| (format!("{{{tex}}}"), rest);
    let read = match name {
        "ce" => {
            (argument(after)).and_then(|(arg, rest)| Some(group((chemistry(arg, false)?, rest))))
        }
        // physics' `\qty(…)`, `\qty\Big|…|` and `\qty*(…)`, no number of siunitx's.
        "qty" if after.trim_start().starts_with(['(', '|', '*', '\\']) => {
            physics::command(name, after, before)
        }
        _ if COMMANDS.contains(&name) => quantity(name, after).map(group),
        _ if physics::known(name) => physics::command(name, after, before),
        _ => return None,
    };
    Some(read.unwrap_or_else(|| (format!("\\{name}"), "")))
}

/// `\text`'s argument, `arg`, with the [`COMMANDS`] in it set as math between its pieces of text,
/// where pulldown-latex takes all of it as written; `None` where it holds none.
pub(super) fn text(name: &str, arg: &str) -> Option<String> {
    used(arg)?;
    let mut out = String::from("{");
    let (mut rest, mut from) = (arg, 0);
    while let Some(i) = rest.find('\\') {
        let at = arg.len() - rest.len() + i;
        let (cs, after) = control_sequence(&rest[i..]);
        rest = after;
        if let Some((tex, after)) = command(&cs[1..], after, None) {
            out += &format!("\\{name}{{{}}}{tex}", &arg[from..at]);
            rest = after;
            from = arg.len() - rest.len();
        }
    }
    Some(format!("{out}\\{name}{{{}}}}}", &arg[from..]))
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

/// The part `i` of a match, empty where it has none.
fn part<'t>(c: &Captures<'t>, i: usize) -> &'t str {
    c.get(i).map_or("", |m| m.as_str())
}

// siunitx

/// siunitx's prefixes, the binary ones last, and `\mu`, as a unit written out has it.
const PREFIXES: &str = "quecto q ronto r yocto y zepto z atto a femto f pico p nano n micro µ mu µ \
    milli m centi c deci d deca da deka da hecto h kilo k mega M giga G tera T peta P exa E \
    zetta Z yotta Y ronna R quetta Q \
    kibi Ki mebi Mi gibi Gi tebi Ti pebi Pi exbi Ei zebi Zi yobi Yi";

/// siunitx's units and those of its abbreviations not written as their symbol is.
const UNITS: &str = "ampere A candela cd kelvin K gram g kilogram kg metre m meter m mole mol \
    second s becquerel Bq degreeCelsius °C celsius °C coulomb C farad F gray Gy hertz Hz henry H \
    joule J lumen lm katal kat lux lx newton N ohm Ω Omega Ω pascal Pa radian rad siemens S \
    sievert Sv steradian sr tesla T volt V watt W weber Wb astronomicalunit au bel B dalton Da \
    day d decibel dB degree ° electronvolt eV hectare ha hour h litre L liter L minute min \
    neper Np tonne t arcminute {}^{\\prime} arcsecond {}^{\\prime\\prime} percent \\% % \\% \
    bit bit byte B angstrom Å bar bar mmHg mmHg l L ul µL uL µL ml mL hl hL \
    mohm mΩ kohm kΩ Mohm MΩ";

/// siunitx's abbreviations written as their symbol is, but for a `u` before another letter,
/// which is a µ.
const SHORT: &str = "fg pg ng ug mg g kg pm nm um mm cm dm m km as fs ps ns us ms s \
    fmol pmol nmol umol mmol mol kmol pA nA uA mA A kA mL L hL mHz Hz kHz MHz GHz THz \
    mN N kN MN Pa kPa MPa GPa pV nV uV mV V kV W nW uW mW kW MW GW J uJ mJ kJ \
    eV meV keV MeV GeV TeV kWh F fF pF nF uF mF H fH pH nH mH uH C nC mC uC T mT uT K dB";

/// The symbol a table of names and symbols gives `name`.
fn listed(table: &'static str, name: &str) -> Option<&'static str> {
    let mut words = table.split_whitespace();
    while let (Some(key), Some(symbol)) = (words.next(), words.next()) {
        if key == name {
            return Some(symbol);
        }
    }
    None
}

/// The symbol of the unit macro `\name`.
fn symbol(name: &str) -> Option<String> {
    if let Some(symbol) = listed(UNITS, name) {
        return Some(symbol.to_string());
    }
    let short = SHORT.split_whitespace().find(|s| *s == name)?;
    let micro = short.strip_prefix('u').map(|rest| format!("µ{rest}"));
    Some(micro.unwrap_or_else(|| short.to_string()))
}

/// The siunitx command `\name`: its numbers, one, a range's two or a list's, each before its unit
/// where it takes one. Its options are read past, which set the same number and unit otherwise, but
/// for `per-mode`, which sets the unit as [`divided`] does, and those that say what is read:
/// `sticky-per`, under which `\per` divides by all that follows, and `input-ignore` and its like.
fn quantity<'a>(name: &str, after: &'a str) -> Option<(String, &'a str)> {
    let (options, after) = optional(after).unwrap_or(("", after));
    if ["sticky-per", "input-"].iter().any(|o| options.contains(o)) {
        return None;
    }
    let mut set = options.split(',').filter_map(|o| o.split_once('='));
    let mode = set.rfind(|(key, _)| key.trim() == "per-mode");
    let mode = mode.map_or("", |(_, mode)| mode.trim_matches([' ', '{', '}']));
    let (arg, mut rest) = argument(after)?;
    let (numbers, last) = match name {
        "unit" | "si" => return Some((units(arg, mode)?, rest)),
        "ang" => return Some((angle(arg)?, rest)),
        _ if name.ends_with("range") => {
            let (to, after) = argument(rest)?;
            rest = after;
            (vec![arg, to], "\\text{ to }")
        }
        _ if name.ends_with("list") => (arg.split(';').collect(), "\\text{ and }"),
        _ => (vec![arg], ""),
    };
    let mut unit = String::new();
    if !name.starts_with("num") {
        let (arg, after) = argument(rest)?;
        rest = after;
        // siunitx sets an angle's units close.
        let close = ["\\degree", "\\arcminute", "\\arcsecond", "°"].contains(&arg.trim());
        let set = units(arg, mode)?;
        unit = match set.strip_prefix("1\\mathord{/}") {
            // `1.99/kg`, the number over the unit.
            Some(under) => format!("\\mathord{{/}}{under}"),
            None => format!("{}{set}", if close { "" } else { "\\," }),
        };
    }
    let mut out = String::new();
    for (i, n) in numbers.iter().enumerate() {
        out += match i {
            0 => "",
            _ if i + 1 == numbers.len() => last,
            _ => "\\text{, }",
        };
        out += &number(n)?;
        out += &unit;
        if out.len() > BYTES {
            return None;
        }
    }
    Some((out, rest))
}

/// A number as siunitx takes one, its spaces out and its `+-` a `±`: a relation, a sign, the digits
/// before and after the point, an uncertainty in brackets or after `±`, and an exponent.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^(<|>|\\leq?|\\geq?|\\approx|\\sim|\\ll|\\gg)?([-+±])?(?:(\d+)(?:[.,](\d*))?|[.,](\d+))?",
        r"(?:\((\d+)\)|±(\d+)(?:[.,](\d*))?)?(?:[eEdD](?:\+|(-))?0*(\d+))?$"
    ))
});

/// A number as siunitx prints one: its digits in groups of three, its uncertainty in brackets
/// after them, in units of the last digit, and its exponent as a power of ten.
fn number(arg: &str) -> Option<String> {
    let mut s = (arg.replace("\\,", ""))
        .replace("\\pm", "±")
        .replace("+-", "±")
        .replace('−', "-");
    s.retain(|c| !c.is_whitespace() && c != '~');
    let c = NUMBER.captures(&s)?;
    let mut out = String::from(part(&c, 1));
    out += match part(&c, 2) {
        "-" => "\\mathord{−}",
        "±" => "\\mathord{±}",
        _ => "",
    };
    let mantissa = !(part(&c, 3).is_empty() && part(&c, 5).is_empty());
    let decimals = format!("{}{}", part(&c, 4), part(&c, 5));
    let places = decimals.len().max(part(&c, 8).len());
    if mantissa {
        let whole = part(&c, 3).trim_start_matches('0');
        out += &grouped(if whole.is_empty() { "0" } else { whole }, whole.len() % 3);
        if places > 0 {
            out += &format!(".{}", grouped(&format!("{decimals:0<places$}"), 0));
        }
    }
    if c.get(6).or(c.get(7)).is_some() {
        let digits = match c.get(6) {
            Some(digits) => digits.as_str().to_string(),
            None => format!("{}{:0<places$}", part(&c, 7), part(&c, 8)),
        };
        let digits = digits.trim_start_matches('0');
        if digits.is_empty() || !mantissa {
            return None;
        }
        out += &format!("({digits})");
    }
    match (part(&c, 10), mantissa) {
        ("" | "0", true) => {}
        ("", false) => return None,
        ("0", false) => out.push('1'),
        (n, _) => {
            let times = if mantissa { "\\times " } else { "" };
            out += &format!("{times}10^{{{}{n}}}", part(&c, 9));
        }
    }
    Some(out)
}

/// Five digits or more in groups of three after the `first` few.
fn grouped(digits: &str, first: usize) -> String {
    if digits.len() < 5 {
        return digits.to_string();
    }
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && i % 3 == first {
            out += "\\,";
        }
        out.push(c);
    }
    out
}

/// An angle in degrees, or in degrees, minutes and seconds between semicolons, any left out. A
/// sign is the whole angle's, so one before a zero that others follow is not read.
fn angle(arg: &str) -> Option<String> {
    let parts: Vec<&str> = arg.split(';').map(str::trim).collect();
    let marks = ["°", "^{\\prime}", "^{\\prime\\prime}"];
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
        let signed = !part.starts_with(|c: char| c.is_ascii_digit() || ".,".contains(c));
        let zero = !part.contains(|c: char| ('1'..='9').contains(&c));
        if signed && (!out.is_empty() || zero) || part.contains(['e', 'E', 'd', 'D', '\\']) {
            return None;
        }
        out += &number(part)?;
        out += marks.get(i)?;
    }
    (!out.is_empty()).then_some(out)
}

/// One unit: the product or slash and the brackets before it, `\per`, its power where that comes
/// first, a prefix, the unit in a font, as a macro or written out, in the braces a page's own macro
/// gets there, its power, and the brackets after it.
static UNIT: LazyLock<Regex> = LazyLock::new(|| {
    let prefixes: Vec<&str> = PREFIXES.split_whitespace().step_by(2).collect();
    pattern(&format!(
        r"(?x)^\s* ([.~/·]|\\,|\\cdot\b)? \s* (\(*) \s* (\\per\b)? \s*
            (?: (\\square|\\cubic)\b | \\raiseto\s*{0} )? \s*
            (?: \\({1})\b )? \s*
            \{{? (?: \\(?:mathrm|text)\{{({2})\}} | \\([a-zA-Z]+|%) | ({2}|\d+) ) \}}? \s*
            (?: (\\squared|\\cubed)\b | (?:\\tothe|\^)\s*(?: {0} | (\d) ) )? \s* (\)*)",
        r"\{\s*(-?\d+(?:\.\d+)?)\s*\}",
        prefixes.join("|"),
        r"[\p{L}°]+",
    ))
});

/// A unit of siunitx's macros, as `\kilo\gram\per\second\squared`, what `\per` divides by as a
/// negative power, or one written out, as `kg.m/s^2`, printed as it stands with each `.` and `~` a
/// product. Two written side by side are not read: TeX drops the space of `kg m`, which would
/// print kgm. Macros alone are set by `mode`, siunitx's `per-mode`.
fn units(arg: &str, mode: &str) -> Option<String> {
    let mut out = String::new();
    let (mut rest, mut open, mut macros) = (arg.trim(), 0, true);
    let mut terms = Some(Vec::new());
    while !rest.is_empty() {
        let c = UNIT.captures(rest)?;
        rest = &rest[c[0].len()..];
        let is_macro = !part(&c, 8).is_empty();
        let first = out.is_empty();
        out += match part(&c, 1) {
            "" if first => "",
            // Only macros stand side by side.
            "" if macros && is_macro => "\\,",
            _ if first || part(&c, 1).is_empty() => return None,
            "/" => "\\mathord{/}",
            "\\cdot" | "·" => "\\cdot ",
            _ => "\\,",
        };
        macros = is_macro;
        out += part(&c, 2);
        let name = match is_macro {
            true => symbol(part(&c, 8))?,
            false => format!("{}{}", part(&c, 7), part(&c, 9)),
        };
        let prefix = listed(PREFIXES, part(&c, 6)).unwrap_or("");
        let unit = format!("\\mathrm{{{prefix}{name}}}");
        out += &unit;
        let powers = [4, 5, 10, 11, 12].map(|i| match part(&c, i) {
            "\\square" | "\\squared" => "2",
            "\\cubic" | "\\cubed" => "3",
            n => n,
        });
        let mut stated = powers.iter().filter(|p| !p.is_empty());
        let per = !part(&c, 3).is_empty();
        let power = match (per, stated.next()) {
            (true, Some(n)) => (n.strip_prefix('-')).map_or(format!("-{n}"), str::to_string),
            (true, None) => "-1".to_string(),
            (false, n) => n.map_or(String::new(), |n| n.to_string()),
        };
        // Two powers, and `\per` beside a slash, leave open what is meant.
        if stated.next().is_some() || per && arg.contains('/') {
            return None;
        }
        if !power.is_empty() {
            out += &format!("^{{{power}}}");
        }
        let alone = is_macro && [1, 2, 13].iter().all(|&i| part(&c, i).is_empty());
        terms = terms.filter(|_| alone).map(|mut terms| {
            terms.push((unit, power));
            terms
        });
        out += part(&c, 13);
        open += part(&c, 2).len();
        open = open.checked_sub(part(&c, 13).len())?;
    }
    if out.is_empty() || open > 0 {
        return None;
    }
    Some(terms.and_then(|t| divided(&t, mode)).unwrap_or(out))
}

/// `terms`, units and their powers, with those to a negative one under a bar or after a slash, as
/// the `per-mode` `mode` says: a slash for each, or one before them all, in brackets where they are
/// several. `None` for any other, siunitx's default among them, which sets the powers as they are.
fn divided(terms: &[(String, String)], mode: &str) -> Option<String> {
    let (under, over): (Vec<_>, Vec<_>) = terms.iter().partition(|(_, n)| n.starts_with('-'));
    let set = |terms: Vec<&(String, String)>| -> Vec<String> {
        let power = |n: &str| match n.trim_start_matches('-') {
            "" | "1" => String::new(),
            n => format!("^{{{n}}}"),
        };
        let terms = terms.iter();
        terms.map(|(unit, n)| unit.clone() + &power(n)).collect()
    };
    let (over, under) = (set(over).join("\\,"), set(under));
    let over = if over.is_empty() { "1" } else { &over };
    Some(match (mode, under.len()) {
        (_, 0) => return None,
        ("fraction", _) => format!("\\frac{{{over}}}{{{}}}", under.join("\\,")),
        ("symbol", 2..) => format!("{over}\\mathord{{/}}({})", under.join("\\,")),
        ("symbol" | "repeated-symbol", _) => {
            format!("{over}\\mathord{{/}}{}", under.join("\\mathord{/}"))
        }
        _ => return None,
    })
}

// mhchem

/// mhchem's arrows, each with its command and the character a labelled one stretches, but for the
/// two [`leaning`] puts together. One that starts as another does stands before it.
const ARROWS: [(&str, &str, char); 9] = [
    ("<=>>", "", '→'),
    ("<<=>", "", '←'),
    ("<-->", "\\rightleftarrows ", '⇄'),
    ("<->", "\\longleftrightarrow ", '↔'),
    ("<=>", "\\rightleftharpoons ", '⇌'),
    ("->", "\\longrightarrow ", '→'),
    ("<-", "\\longleftarrow ", '←'),
    ("→", "\\longrightarrow ", '→'),
    ("⇌", "\\rightleftharpoons ", '⇌'),
];

/// The Greek letters mhchem reads as letters.
const GREEK: &str = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi \
    omicron pi rho sigma tau upsilon phi chi psi omega Gamma Delta Theta Lambda Xi Pi Sigma \
    Upsilon Phi Psi Omega";

/// What stands right before the place `\ce` is read at, which decides what a digit, a sign or a
/// script there is.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// Nothing of a formula: the beginning, an operator, an arrow or an opening bracket.
    Start,
    /// How many there are of a formula, the 2 of `2H2O`.
    Amount,
    /// An element, a closing bracket, a text or math.
    Atom,
    /// A subscript.
    Sub,
    /// A superscript: whether braces end it, so that a digit after it is a subscript, and
    /// whether an `_` after it stands below it.
    Sup { braced: bool, stacks: bool },
    /// A bond.
    Bond,
}

/// What ends a formula, or its charge: nothing after it, a space or a closing bracket.
const END: &str = r"(?:$|[\s,;)\]}])";
/// A state of aggregation, `(aq)`.
static STATE: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"^\(([a-z]{{1,3}})\){END}")));
/// The v and ^ of a precipitate and a gas.
static MARK: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"^(\([v^]\)|[v^]){END}")));
/// What ends a charge: a formula's end, its state, an arrow, a slash or a subscript.
static CHARGED: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!(r"^(?:{END}|\([a-z]+\)|->|<|→|⇌|[/_])")));
/// The dot of an addition compound before what it adds. One before a number is a decimal point as
/// well, as in `Fe0.95O`, so there it has to be water that is added.
static ADDED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:(?:[*·•⋅]|\\cdot\b)\s*[^\s.]|\.\s*(?:[\pL(\[\\{$]|\d+(?:\.\d+)?\s*[HD]2O))")
});
/// How many there are of a formula, in brackets, or a number, a letter or both, over another.
static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:(\(\d+/\d+\))|(\d+(?:([.,])(\d+))?)?(?:([a-z])(?:/(\d+))?\s*[A-Z]|/(\d+))?)")
});
/// Names whose first letter counts nothing, as the x of `xH2O` does.
static UPRIGHT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:pH|pOH|pC|pK|iPr|iBu)(?:\PL|$)"));
/// A superscript without braces, `2+`, and a subscript.
static ABOVE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?:(?:\d+|[a-zA-Z*.])[+-]?|[+-]|\\(?:bullet|prime|times)\b)"));
static BELOW: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:[+-]?\d+|[a-zA-Z])"));
/// Numbers and letters that count, one at a time as in `2n+1`, which are italic.
static COUNT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[^A-Za-z]*(?:[a-z][^A-Za-z]+)*[a-z]?$"));
static DIGITS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\d+"));

/// What `\ce{tex}` shows, `script` in an arrow's label.
fn chemistry(tex: &str, script: bool) -> Option<String> {
    let tex = tex.replace(['−', '–', '‐'], "-");
    let mut out = String::new();
    let (mut at, mut open) = (At::Start, 0);
    // Whether the formula being read begins with a bond, so that a `-` ending it is one too.
    let mut bonded = false;
    let mut rest = tex.trim();
    while let Some(c) = rest.trim_start().chars().next() {
        let spaced = rest.starts_with(char::is_whitespace);
        rest = rest.trim_start();
        if let Some((tex, after)) = arrow(rest, script) {
            out += &tex?;
            (rest, at) = (after, At::Start);
            continue;
        }
        let (cs, after) = match c {
            '\\' => control_sequence(rest),
            _ => rest.split_at(c.len_utf8()),
        };
        let begins = matches!(at, At::Start | At::Amount);
        if let Some(mark) = MARK.captures(rest).filter(|_| spaced || begins) {
            if begins {
                return None;
            }
            let gas = mark[1].contains('^');
            // Not `\uparrow`, which stretches to the labels of an arrow beside it.
            out += if gas {
                "\\;\\mathord{↑}\\;"
            } else {
                "\\;\\mathord{↓}\\;"
            };
            (rest, at) = (&rest[mark[1].len()..], At::Atom);
            continue;
        }
        // An operator between formulas.
        let gap = after.is_empty() || after.starts_with(char::is_whitespace);
        let plus = spaced && matches!(cs, "+" | "\\pm");
        if matches!(cs, "+" | "-" | "=" | "\\pm")
            && at != At::Amount
            && (plus || (spaced || begins) && gap)
        {
            out += &format!("{{}}{cs}{{}}");
            (rest, at) = (after, At::Start);
            continue;
        }
        // Another formula, unless what the space precedes goes with the last one.
        let joins = STATE.is_match(rest) || ADDED.is_match(rest) || ")],;".contains(c);
        if spaced && !begins && !joins {
            out += "\\kern0.33em ";
            at = At::Start;
        }
        if at == At::Start {
            bonded = c == '-';
            if let Some((n, after)) = amount(rest, script) {
                // `2 ^14C` is two of an isotope, where the 14 of `2^14C` might be the 2's.
                let next = after.trim_start();
                let isotope = next.len() < after.len() && next.starts_with(['^', '_']);
                if !isotope && next.starts_with(|c| "+-=#*/.,;^_)]".contains(c)) {
                    return None;
                }
                out += &n;
                out += if next.is_empty() { "" } else { "\\," };
                (rest, at) = (after, At::Amount);
                continue;
            }
        }
        if let Some((name, after)) = letters(rest) {
            // `H2n` and `X_2n`, whose n belongs to the 2, and `\beta +` and `\beta 2`, a charge
            // and a subscript to mhchem, which drops the space.
            let next = after.trim_start();
            let dropped = name.ends_with(' ') && next.len() < after.len() && !next.is_empty();
            if at == At::Sub && c.is_ascii_lowercase()
                || dropped && !ARROWS.iter().any(|a| next.starts_with(a.0))
            {
                return None;
            }
            // The locant of `n-Pr` and `\alpha-D`, before a hyphen.
            let one = name.len() == 1 && c.is_ascii_lowercase();
            let locant = one || c == '\\' && !name.trim_end().contains(' ');
            let bound = after.strip_prefix('-').filter(|a| letters(a).is_some());
            out += &if one && bound.is_some() {
                name
            } else {
                format!("\\mathrm{{{name}}}")
            };
            (rest, at) = match bound.filter(|_| locant && at == At::Start) {
                Some(after) => (after, At::Bond),
                None => (after, At::Atom),
            };
            out += if at == At::Bond { "\\text{-}" } else { "" };
            continue;
        }
        let atom = matches!(at, At::Atom | At::Sub | At::Sup { .. });
        let primes = rest.len() - rest.trim_start_matches('\'').len();
        let digits = DIGITS.find(after).map_or("", |d| d.as_str());
        (rest, at) = match cs {
            _ if c.is_ascii_digit() && matches!(at, At::Atom | At::Sup { braced: true, .. }) => {
                let n = DIGITS.find(rest)?;
                out += &format!("{{}}_{{{}}}", n.as_str());
                (&rest[n.end()..], At::Sub)
            }
            "-" if bonded && atom && CHARGED.is_match(after) => {
                out += "\\mathord{−}";
                (after, At::Bond)
            }
            // `(Cl-)` and the `Cl-` of `Cl-->` end in a bond to mhchem, and a charge has one sign.
            "+" | "-" if CHARGED.is_match(after) => {
                let bond = cs == "-" && after.starts_with([')', '-', '<', '→', '⇌']);
                if !matches!(at, At::Atom | At::Sub) || bond {
                    return None;
                }
                out += &format!("{{}}^{{{}}}", signed(c));
                let (braced, stacks) = (false, false);
                (after, At::Sup { braced, stacks })
            }
            // `U-235`.
            "-" if at == At::Atom && !digits.is_empty() => {
                out += &format!("\\text{{-}}{digits}");
                (&after[digits.len()..], At::Bond)
            }
            "-" | "=" | "#" if (atom || at == At::Start) && !gap => {
                out += match cs {
                    "-" => "\\mathord{−}",
                    "=" => "\\mathord{=}",
                    _ => "\\mathord{≡}",
                };
                (after, At::Bond)
            }
            "\\bond" if !spaced && (atom || at == At::Start) => {
                let (kind, after) = argument(after)?;
                out += &bond(kind)?;
                (after, At::Bond)
            }
            // The charge of a defect in Kröger-Vink notation, `V_{Li}'`.
            "'" if matches!(at, At::Atom | At::Sub) => {
                out += &format!("{{}}^{{{}}}", "\\prime".repeat(primes));
                let (braced, stacks) = (false, at == At::Atom);
                (&rest[primes..], At::Sup { braced, stacks })
            }
            "(" | "[" | "\\{" => match STATE.captures(rest) {
                Some(state) => {
                    out += &format!("\\kern0.11em(\\mathrm{{{}}})", &state[1]);
                    (&after[state[1].len() + 1..], At::Atom)
                }
                None => {
                    out += cs;
                    open += 1;
                    (after, At::Start)
                }
            },
            ")" | "]" | "\\}" if (atom || at == At::Bond) && open > 0 => {
                out += cs;
                open -= 1;
                (after, At::Atom)
            }
            "," | ";" if atom => {
                let space = if gap && open == 0 { 0.33 } else { 0.17 };
                out += &format!("\\mathord{{{cs}}}\\kern{space}em ");
                (after, At::Start)
            }
            _ if atom && ADDED.is_match(rest) => {
                out += "\\,\\mathord{⋅}\\,";
                (after, At::Start)
            }
            "/" if atom && !gap && digits.is_empty() => {
                out += "\\mathord{/}";
                (after, At::Start)
            }
            // `X^2-Y`, whose `-` might be a bond, a charge or a hyphen.
            "^" if !digits.is_empty()
                && (after[digits.len()..].strip_prefix('-'))
                    .is_some_and(|bound| letters(bound).is_some()) =>
            {
                return None;
            }
            // Of `H^3HO` too, whose 3 is the next element's.
            "^" | "_" if !atom || cs == "^" && nuclide(rest).is_some() => {
                let (scripts, after) = nuclide(rest)?;
                out += if atom { "\\kern0.11em" } else { "" };
                out += &scripts;
                (after, At::Bond)
            }
            "^" if matches!(at, At::Atom | At::Sub) => {
                let (tex, below) = self::script(after, true)?;
                out += &format!("{{}}^{{{tex}}}");
                let braced = after.starts_with(['{', '$']);
                // An oxidation state stands before the subscript, not over it.
                let stacks = at == At::Atom && !tex.contains(['I', 'V', 'X']);
                (below, At::Sup { braced, stacks })
            }
            "_" if atom && at != At::Sub => {
                let (tex, below) = self::script(after, false)?;
                let stacked = matches!(at, At::Sup { stacks: true, .. }) && !tex.starts_with('(');
                out += &format!("{}_{{{tex}}}", if stacked { "" } else { "{}" });
                (below, At::Sub)
            }
            "{" if atom && rest.starts_with("{}^") => {
                out += "\\kern0.11em";
                (&rest[2..], At::Start)
            }
            "{" | "\\text" | "\\mathrm" | "\\mathbf" | "\\mathit" | "\\mathsf" => {
                let (arg, end) = argument(if cs == "{" { rest } else { after })?;
                let plain = !arg.is_empty() && !arg.contains(['\\', '{', '}', '$', '%']);
                if !plain || c == '\\' && arg.contains(|c: char| c.is_ascii_digit()) {
                    return None;
                }
                out += &format!("{}{{{arg}}}", if cs == "{" { "\\text" } else { cs });
                (end, At::Atom)
            }
            "$" => {
                let (math, after) = delimited(after, "$")?;
                // `$x$2`, a subscript or the 2 of `x2`, and `$x$-`, a charge or a minus.
                let sign = after.strip_prefix(['+', '-']);
                if DIGITS.is_match(after) || sign.is_some_and(|after| CHARGED.is_match(after)) {
                    return None;
                }
                out += &format!("{{{}}}", rewrite(math));
                (after, At::Atom)
            }
            _ => return None,
        };
    }
    (open == 0).then_some(out)
}

/// The arrow `s` starts with, its labels set above and below, `None` where they are not read, and
/// what follows it. One with labels is not read in a label, `script`, where it would nest without
/// a brace to count.
fn arrow(s: &str, script: bool) -> Option<(Option<String>, &str)> {
    let (sign, plain, stretched) = ARROWS.iter().find(|a| s.starts_with(a.0))?;
    let mut labels = [""; 2];
    let mut rest = &s[sign.len()..];
    for label in &mut labels {
        let Some(inside) = rest.strip_prefix('[') else {
            break;
        };
        let Some((_, after)) = delimited(inside, "]") else {
            return Some((None, ""));
        };
        // With the braces of a label that is one text, which `delimited` takes off.
        *label = &inside[..inside.len() - after.len() - 1];
        rest = after;
    }
    // An arrow that goes on is none of them, and a label with a bracket of its own ends at the
    // wrong one.
    if rest.starts_with(['-', '<', '>', '=']) || labels.concat().contains('[') {
        return Some((None, rest));
    }
    let (plain, stretched) = match plain.is_empty() {
        true => {
            let arrow = leaning(*stretched)?;
            (format!("{{}}{arrow}{{}}"), format!("\\mathord{{{arrow}}}"))
        }
        false => (plain.to_string(), format!("{{{stretched}}}")),
    };
    let tex = match labels {
        ["", ""] => Some(plain),
        _ if script => None,
        [above, below] => (chemistry(above, true).zip(chemistry(below, true)))
            .map(|(a, b)| format!("\\mathop{stretched}\\limits_{{\\;{b}\\;}}^{{\\;{a}\\;}}")),
    };
    Some((tex, rest))
}

/// An equilibrium that leans `to` a side: the harpoon to that side drawn out by a minus, over or
/// under the middle of which stands the other one.
fn leaning(to: char) -> Option<String> {
    let (long, longer, short, shorter) = match to {
        '→' => (
            "\\mathord{−}\\kern-0.2em\\mathord{⇀}",
            "up",
            "\\mathord{↽}",
            "down",
        ),
        _ => (
            "\\mathord{↽}\\kern-0.2em\\mathord{−}",
            "down",
            "\\mathord{⇀}",
            "up",
        ),
    };
    let long = marked(&format!("0.1em {longer}"), long)?;
    let short = marked(&format!("0.1em {shorter}"), short)?;
    let over = marked("mathrlap", &format!("\\kern0.28em {short}"))?;
    Some(format!("{{\\,{over}{long}\\,}}"))
}

/// mhchem's `\bond{kind}`: lines as long as a `−`, dashed for a `~`, above each other in the order
/// `kind` has them, or the dots or the arrow it is. Two dashes stand with a line, since three are
/// longer than it in a font of wide hyphens and would run into the next atom.
fn bond(kind: &str) -> Option<String> {
    let line = "\\mathord{−}";
    let dash = "{\\scriptscriptstyle\\text{-}}";
    let dashed = |n| {
        let dashes = vec![dash; n].join("\\kern0.03em");
        marked("0.13em up", &format!("\\kern0.08em{dashes}\\kern0.08em"))
    };
    let up = |line: &str| marked("0.1em up", line);
    let down = |line: &str| marked("0.1em down", line);
    let over = |line: Option<String>| marked("mathrlap", &line?);
    Some(match kind {
        "-" | "1" => line.to_string(),
        "=" | "2" => "\\mathord{=}".to_string(),
        "#" | "3" => "\\mathord{≡}".to_string(),
        "~" => dashed(3)?,
        "~-" => over(up(&dashed(2)?))? + &down(line)?,
        "~--" | "~=" => over(up(&up(&dashed(2)?)?))? + &over(down(&down(line)?))? + line,
        "-~-" => over(up(&up(line)?))? + &over(dashed(2))? + &down(&down(line)?)?,
        "..." | "...." => "\\mathord{⋅}".repeat(kind.len()),
        "->" => "\\mathord{→}".to_string(),
        "<-" => "\\mathord{←}".to_string(),
        _ => return None,
    })
}

/// The sign `c` with no space beside it, as a charge has it.
fn signed(c: char) -> String {
    format!("\\mathord{{{}}}", if c == '-' { '−' } else { c })
}

/// The letters `s` starts with, Greek ones as the commands they are with a space after each, or
/// the `{}` that ends one, and what follows them.
fn letters(s: &str) -> Option<(String, &str)> {
    let mut name = String::new();
    let mut rest = s;
    loop {
        let end = rest.find(|c: char| !c.is_alphabetic());
        let (run, after) = rest.split_at(end.unwrap_or(rest.len()));
        name += run;
        rest = after;
        let greek = rest.starts_with('\\').then(|| control_sequence(rest));
        let Some((cs, after)) =
            greek.filter(|(cs, _)| GREEK.split_whitespace().any(|g| g == &cs[1..]))
        else {
            return (!name.is_empty()).then_some((name, rest));
        };
        name += cs;
        let next = after.trim_start();
        (name, rest) = match after.strip_prefix("{}") {
            Some(after) => (name + "{}", after),
            None if next.starts_with(char::is_alphabetic) => (name + " ", next),
            None => (name + " ", after),
        };
    }
}

/// How many of a formula `s` starts with, `2`, `0.5`, `1/2`, `(1/2)`, `n` or `2n`, and what
/// follows it.
fn amount(s: &str, script: bool) -> Option<(String, &str)> {
    let c = AMOUNT.captures(s).filter(|_| !UPRIGHT.is_match(s))?;
    // The last thing read, but for the capital that makes a letter count.
    let end = (1..8).filter_map(|i| c.get(i)).map(|m| m.end()).max()?;
    if let Some(inside) = c.get(1) {
        return Some((inside.as_str().to_string(), &s[end..]));
    }
    let point = match part(&c, 3) {
        "" => part(&c, 2).to_string(),
        mark => part(&c, 2).replace(mark, &format!("{{{mark}}}")),
    };
    let over = point + part(&c, 5);
    let under = format!("{}{}", part(&c, 6), part(&c, 7));
    let tex = match under.is_empty() {
        true => over,
        false if over.is_empty() => return None,
        false => format!(
            "\\{}{{{over}}}{{{under}}}",
            if script { "frac" } else { "tfrac" }
        ),
    };
    Some((tex, &s[end..]))
}

/// The scripts before an element, its mass and its charge number in either order.
static NUCLIDE: LazyLock<Regex> = LazyLock::new(|| {
    let mass = r"\^(?:(\d+)|\{(\d+)\})";
    pattern(&format!(
        r"^(?:{mass})?(?:_(?:(-?\d+)|\{{(-?\d+)\}}))?(?:{mass})?"
    ))
});

/// The mass over the charge number `s` starts with, before the letters of an element, and what
/// follows them: the narrower one is moved right by the digits it lacks, so both end there.
fn nuclide(s: &str) -> Option<(String, &str)> {
    let c = NUCLIDE.captures(s)?;
    let rest = &s[c[0].len()..];
    letters(rest)?;
    let mass: String = [1, 2, 5, 6].map(|i| part(&c, i)).concat();
    let number: String = [3, 4].map(|i| part(&c, i)).concat();
    if c[0].matches('^').count() > 1 {
        return None;
    }
    // A digit is half an em wide in a formula's fonts and a minus 0.7.
    let width = |s: &str| s.len() as f32 * 0.5 + if s.starts_with('-') { 0.2 } else { 0.0 };
    let short = width(&mass) - width(&number);
    let mut out = String::from("{}");
    for (mark, n, short) in [('^', mass, -short), ('_', number, short)] {
        out += &match (n.is_empty(), short > 0.0) {
            (true, _) => String::new(),
            (_, true) => format!(
                "{mark}{{\\kern{short:.1}em {}}}",
                n.replace('-', &signed('-'))
            ),
            _ => format!("{mark}{{{}}}", n.replace('-', &signed('-'))),
        };
    }
    Some((out, rest))
}

/// The script `s` starts with, in braces, math or a bare number, letter or sign, above the line
/// if `sup`, as TeX, and what follows it.
fn script(s: &str, sup: bool) -> Option<(String, &str)> {
    let (content, rest) = match s.starts_with(['{', '$']) {
        true if s.starts_with('$') => {
            let (_, rest) = delimited(&s[1..], "$")?;
            s.split_at(s.len() - rest.len())
        }
        true => argument(s)?,
        false => {
            let bare = if sup { &ABOVE } else { &BELOW }.find(s)?;
            let (content, rest) = s.split_at(bare.end());
            // `^III`, of which TeX takes the first letter alone.
            let letter = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic());
            if letter(content) && letter(rest) {
                return None;
            }
            (content, rest)
        }
    };
    let content = content.trim();
    if let Some(math) = content.strip_prefix('$') {
        let (math, after) = delimited(math, "$")?;
        return after.is_empty().then(|| (rewrite(math), rest));
    }
    if content.is_empty() {
        return None;
    }
    // A lone x above is the × of a neutral defect in Kröger-Vink notation.
    if sup && content == "x" {
        return Some(("\\mathord{×}".to_string(), rest));
    }
    // Each part of a list, `Li,1-2x`, by itself, the i of an interstitial site being no count.
    let counts = |s: &str| {
        let part = s.split(',').next().unwrap_or(s);
        COUNT.is_match(part) && !part.starts_with('(') && (sup || part != "i")
    };
    let mut count = counts(content);
    let mut out = String::new();
    let mut left = content;
    while let Some(c) = left.chars().next() {
        let (cs, after) = match c {
            '\\' if sup => control_sequence(left),
            _ => ("", left),
        };
        if let Some(sign) = match cs {
            "\\bullet" => Some("\\mathord{∙}"),
            "\\prime" => Some("\\prime "),
            "\\times" => Some("\\mathord{×}"),
            _ => None,
        } {
            out += sign;
            left = after.trim_start();
            continue;
        }
        if let Some((name, after)) = letters(left) {
            out += &match count && c != '\\' {
                true => name,
                false => format!("\\mathrm{{{name}}}"),
            };
            left = after;
            continue;
        }
        left = &left[c.len_utf8()..];
        let point = out.ends_with(|c: char| c.is_ascii_digit()) && DIGITS.is_match(left);
        match c {
            '0'..='9' | '(' | ')' => out.push(c),
            '+' | '-' => out += &signed(c),
            '.' if point => out.push('.'),
            '.' if sup => out += "\\mathord{∙}",
            '*' if sup => out += "\\mathord{∗}",
            '\'' if sup => out += "\\prime ",
            // After a digit it might be a decimal one.
            ',' if !sup && !left.is_empty() && out.ends_with(|c: char| !c.is_ascii_digit()) => {
                out += "\\mathord{,}\\kern0.056em ";
                left = left.trim_start();
                count = counts(left);
            }
            _ => return None,
        }
    }
    Some((out, rest))
}

#[cfg(test)]
mod tests {
    use crate::markdown::{Macros, math_errors, mathml};

    /// Each formula shows what the TeX beside it does.
    fn shows(formulas: &[(&str, &str)]) {
        for (tex, plain) in formulas {
            let read = |tex| mathml(tex, false, &Macros::default());
            let plain = read(plain).unwrap_or_else(|| panic!("{plain} does not parse"));
            assert_eq!(read(tex).as_ref(), Some(&plain), "{tex}");
        }
    }

    /// Each formula shows its source, with a warning that says why.
    fn refuses(formulas: &[&str]) {
        for tex in formulas {
            assert_eq!(mathml(tex, false, &Macros::default()), None, "{tex}");
            let errors = math_errors(&format!("${tex}$"), &Macros::default());
            assert_eq!(errors.len(), 1, "{tex}: {errors:?}");
            assert_eq!(errors[0].1, super::UNREAD, "{tex}");
        }
    }

    /// Numbers as siunitx 3 prints them by default.
    #[test]
    fn numbers_are_siunitx_s() {
        shows(&[
            (r"\num{1234}", "{1234}"),
            (r"\num{12345.6789}", r"{12\,345.6789}"),
            (r"\num{1234567.1234567}", r"{1\,234\,567.123\,456\,7}"),
            (r"\num{,5}", "{0.5}"),
            (r"\num{007}", "{7}"),
            (
                r"\num{-3.45d-04}",
                r"{\mathord{−}3.45\times 10^{\mathord{−}4}}",
            ),
            (r"\num{e10}", "{10^{10}}"),
            (r"\num{1e0}", "{1}"),
            (r"\num[round-mode = none]{+ 5}", "{5}"),
            // An uncertainty counts in units of the last digit, which it may add.
            (r"\num{1.23(4)e5}", r"{1.23(4)\times 10^{5}}"),
            (r"\num{1.2 +- 0.15}", "{1.20(15)}"),
            (r"\num{1.234 \pm 1}", "{1.234(1000)}"),
            (r"\num{<+-5}", r"{<\mathord{\pm}5}"),
            (r"\numlist{1;2;3}", r"{1\text{, }2\text{ and }3}"),
            (r"\numrange{1}{2}", r"{1\text{ to }2}"),
            (r"\ang{-1;;3}", r"{\mathord{−}1°3^{\prime\prime}}"),
            (r"\ang{4,5}", "{4.5°}"),
        ]);
        refuses(&[
            r"\num{}",
            r"\num{.}",
            r"\num{.e5}",
            r"\num{1.2.3}",
            r"\num{1e5.5}",
            r"\num{1.0+-0}",
            r"\num{\pi}",
            r"\numlist{1;;3}",
            r"\ang{;;}",
            r"\ang{1;-2;3}",
            r"\ang{-0;1;}",
            r"\ang{1;2;3;4}",
        ]);
    }

    /// Units of siunitx's macros and written out, and never one that was not meant.
    #[test]
    fn units_are_siunitx_s() {
        shows(&[
            (
                r"\unit{\kilo\gram\metre\per\second\squared}",
                r"{\mathrm{kg}\,\mathrm{m}\,\mathrm{s}^{\mathord{−}2}}",
            ),
            (
                r"\si{\per\cubic\centi\metre}",
                r"{\mathrm{cm}^{\mathord{−}3}}",
            ),
            (r"\unit{\metre\tothe{-2}}", r"{\mathrm{m}^{\mathord{−}2}}"),
            (r"\unit{\per\raiseto{-2}\um}", r"{\mathrm{µm}^{2}}"),
            (
                r"\unit{kg.m/s^2}",
                r"{\mathrm{kg}\,\mathrm{m}\mathord{/}\mathrm{s}^{2}}",
            ),
            (
                r"\unit{J/(mol~K)}",
                r"{\mathrm{J}\mathord{/}(\mathrm{mol}\,\mathrm{K})}",
            ),
            (r"\unit{\mu m}", r"{\mathrm{µm}}"),
            (r"\qty{5}{\kohm}", r"{5\,\mathrm{kΩ}}"),
            (r"\qty{20}{\percent}", r"{20\,\mathrm{\%}}"),
            (r"\qty{20}{\degree}", r"{20\mathrm{°}}"),
            (r"\SI{20}{\celsius}", r"{20\,\mathrm{°C}}"),
            (
                r"\SIrange{1}{2}{\volt}",
                r"{1\,\mathrm{V}\text{ to }2\,\mathrm{V}}",
            ),
            (
                r"\qtylist{1;2}{\volt}",
                r"{1\,\mathrm{V}\text{ and }2\,\mathrm{V}}",
            ),
            // `per-mode`, by the examples of siunitx's manual, every positive power first.
            (
                r"\unit[per-mode = symbol]{\joule\per\mole\per\kelvin}",
                r"{\mathrm{J}\mathord{/}(\mathrm{mol}\,\mathrm{K})}",
            ),
            (
                r"\unit[per-mode=symbol]{\metre\per\second\squared}",
                r"{\mathrm{m}\mathord{/}\mathrm{s}^{2}}",
            ),
            (
                r"\unit[per-mode = repeated-symbol]{\joule\per\mole\per\kelvin}",
                r"{\mathrm{J}\mathord{/}\mathrm{mol}\mathord{/}\mathrm{K}}",
            ),
            (
                r"\unit[per-mode = {fraction}, sep = x]{\ampere\per\mole\second}",
                r"{\frac{\mathrm{A}\,\mathrm{s}}{\mathrm{mol}}}",
            ),
            (
                r"\unit[per-mode = symbol]{\per\second}",
                r"{1\mathord{/}\mathrm{s}}",
            ),
            (
                r"\qty[per-mode = symbol]{1.99}{\per\kilogram}",
                r"{1.99\mathord{/}\mathrm{kg}}",
            ),
            (
                r"\qty[per-mode = fraction]{5}{\per\second}",
                r"{5\,\frac{1}{\mathrm{s}}}",
            ),
            (
                r"\unit[per-mode = power]{\metre\per\second}",
                r"{\mathrm{m}\,\mathrm{s}^{\mathord{−}1}}",
            ),
            // Written out it stands as it is.
            (
                r"\unit[per-mode = fraction]{m/s}",
                r"{\mathrm{m}\mathord{/}\mathrm{s}}",
            ),
        ]);
        refuses(&[
            // TeX would print kgm, and s⁻ before a 1.
            r"\unit{kg m}",
            r"\unit{s^-1}",
            r"\unit{\metres}",
            r"\unit{\kilo}",
            r"\unit{\kilo\kilo\gram}",
            r"\unit{\per}",
            r"\unit{\cubed\metre}",
            r"\unit{\square\metre\squared}",
            r"\unit{\metre/\per\second}",
            r"\unit{kg/}",
            r"\unit{(kg}",
            r"\unit{\bra{x}}",
            // physics' `\qty`.
            r"\unit[sticky-per]{\per\ohm\metre}",
            r"\qty[input-ignore = {,}]{1,234}{\metre}",
            r"\qty{\frac12}{x}",
        ]);
    }

    /// `\ce` as MathJax's mhchem reads it, by the examples of its manual.
    #[test]
    fn chemistry_is_mhchem_s() {
        shows(&[
            (r"\ce{H2O}", r"{\mathrm{H}{}_{2}\mathrm{O}}"),
            (r"\ce{SO4^2-}", r"{\mathrm{SO}{}_{4}{}^{2\mathord{−}}}"),
            (r"\ce{SO^{2-}_4}", r"{\mathrm{SO}{}^{2\mathord{−}}_{4}}"),
            (
                r"\ce{Fe^{II}Fe^{III}2O4}",
                concat!(
                    r"{\mathrm{Fe}{}^{\mathrm{II}}\mathrm{Fe}{}^{\mathrm{III}}{}_{2}",
                    r"\mathrm{O}{}_{4}}"
                ),
            ),
            (
                r"\ce{NO_x + Fe^n+}",
                r"{\mathrm{NO}{}_{x}{}+{}\mathrm{Fe}{}^{n\mathord{+}}}",
            ),
            (
                r"\ce{1/2 H2 + nHe + $n$He}",
                r"{\tfrac{1}{2}\,\mathrm{H}{}_{2}{}+{}n\,\mathrm{He}{}+{}{n}\mathrm{He}}",
            ),
            (r"\ce{pH}", r"{\mathrm{pH}}"),
            (
                r"\ce{NaOH(aq) + 2e-}",
                r"{\mathrm{NaOH}\kern0.11em(\mathrm{aq}){}+{}2\,\mathrm{e}{}^{\mathord{−}}}",
            ),
            // A sign is a charge at a formula's end, a bond within it and an operator between.
            (
                r"\ce{CH3-CH=CH2 - X-}",
                concat!(
                    r"{\mathrm{CH}{}_{3}\mathord{−}\mathrm{CH}\mathord{=}\mathrm{CH}{}_{2}",
                    r"{}-{}\mathrm{X}{}^{\mathord{−}}}"
                ),
            ),
            (r"\ce{-CH2-}", r"{\mathord{−}\mathrm{CH}{}_{2}\mathord{−}}"),
            (r"\ce{HC#N}", r"{\mathrm{HC}\mathord{\equiv}\mathrm{N}}"),
            (r"\ce{n-Pr}", r"{n\text{-}\mathrm{Pr}}"),
            (r"\ce{U-235}", r"{\mathrm{U}\text{-}235}"),
            // Mass over charge number, both ending at the element.
            (
                r"\ce{^{227}_{90}Th+}",
                r"{{}^{227}_{\kern0.5em 90}\mathrm{Th}{}^{\mathord{+}}}",
            ),
            (
                r"\ce{^0_-1n-}",
                r"{{}^{\kern0.7em 0}_{\mathord{−}1}\mathrm{n}{}^{\mathord{−}}}",
            ),
            (r"\ce{H^3HO}", r"{\mathrm{H}\kern0.11em{}^{3}\mathrm{HO}}"),
            (
                r"\ce{A <=> B}",
                r"{\mathrm{A}\rightleftharpoons \mathrm{B}}",
            ),
            (
                r"\ce{A ->[H2O][{by heat}] B v}",
                concat!(
                    r"{\mathrm{A}\mathop{→}\limits_{\;\text{by heat}\;}^{\;\mathrm{H}{}_{2}\mathrm{O}\;}",
                    r"\mathrm{B}\;\mathord{↓}\;}"
                ),
            ),
            (
                r"\ce{CuSO4.5H2O}",
                r"{\mathrm{CuSO}{}_{4}\,\mathord{\cdot}\,5\,\mathrm{H}{}_{2}\mathrm{O}}",
            ),
            (
                r"\ce{BF3*OEt2}",
                r"{\mathrm{BF}{}_{3}\,\mathord{\cdot}\,\mathrm{OEt}{}_{2}}",
            ),
            (r"\ce{NaCl($\infty$)}", r"{\mathrm{NaCl}({\infty})}"),
            (
                r"\ce{A^i_i B_n}",
                r"{\mathrm{A}{}^{i}_{\mathrm{i}}\kern0.33em \mathrm{B}{}_{n}}",
            ),
            (
                r"\ce{A <--> B\bond{2}C\bond{...}D}",
                concat!(
                    r"{\mathrm{A}\rightleftarrows \mathrm{B}\mathord{=}\mathrm{C}",
                    r"\mathord{⋅}\mathord{⋅}\mathord{⋅}\mathrm{D}}"
                ),
            ),
        ]);
        refuses(&[
            // Read by mhchem as Fe₀·95O, Fe⁺₃, A⁺B, bonds, CO₂ and X₂n.
            r"\ce{Fe0.95O}",
            r"\ce{Fe^+3}",
            r"\ce{A+B}",
            r"\ce{(Cl-)}",
            r"\ce{Cl-->AgCl}",
            r"\ce{A-<=>B}",
            r"\ce{$x$-}",
            r"\ce{CO2^}",
            r"\ce{X_2n}",
            r"\ce{1s^2-N}",
            r"\ce{2^14C}",
            r"\ce{A <=>>> B}",
            r"\ce{(H2O}",
            r"\ce{A=}",
            r"\ce{A\bond{%}B}",
            r"\ce{A \bond{-} B}",
            r"\ce{A ->[B}",
            // A decimal comma, a list with nothing in it, and a prime's subscript.
            r"\ce{C_{0,5}}",
            r"\ce{C_{Li,}}",
            r"\ce{V'2}",
        ]);
    }

    /// Defects in Kröger-Vink notation: their charges over their sites, whose lists have the names
    /// of elements and of an interstitial upright and what counts italic, as mhchem's manual has
    /// them.
    #[test]
    fn defects_are_kroeger_and_vink_s() {
        shows(&[
            (
                r"\ce{Li^x_{Li,1-2x}Mg^._{Li,x}}",
                concat!(
                    r"{\mathrm{Li}{}^{\mathord{×}}_{\mathrm{Li}\mathord{,}\kern0.056em 1\mathord{−}2x}",
                    r"\mathrm{Mg}{}^{\mathord{∙}}_{\mathrm{Li}\mathord{,}\kern0.056em x}}"
                ),
            ),
            (
                r"\ce{$V$'_{Li,x} + O''_{i,x}}",
                concat!(
                    r"{{V}{}^{\prime}_{\mathrm{Li}\mathord{,}\kern0.056em x}{}+{}",
                    r"\mathrm{O}{}^{\prime\prime}_{\mathrm{i}\mathord{,}\kern0.056em x}}"
                ),
            ),
            (
                r"\ce{$V$^{4'}_{Ti}V_{C,0.8}V_O^{\bullet\bullet}Al_{Mg}'}",
                concat!(
                    r"{{V}{}^{4\prime}_{\mathrm{Ti}}\mathrm{V}{}_{\mathrm{C}\mathord{,}\kern0.056em 0.8}",
                    r"\mathrm{V}{}_{\mathrm{O}}{}^{\mathord{∙}\mathord{∙}}",
                    r"\mathrm{Al}{}_{\mathrm{Mg}}{}^{\prime}}"
                ),
            ),
        ]);
    }

    /// The commands are read wherever a formula holds them, in `\text` too, and one of the page's
    /// or a preamble's own goes before them, as the units it names do in an argument.
    #[test]
    fn definitions_go_before_packages() {
        shows(&[
            (r"x^\num{5}", "x^{5}"),
            (r"\qty 5 m", r"{5\,\mathrm{m}}"),
            (
                r"n_{\text{of \ce{N2}!}}",
                r"n_{{\text{of }{\mathrm{N}{}_{2}}\text{!}}}",
            ),
            (r"\newcommand{\num}[1]{n#1}\num{\pi}", r"n\pi"),
            (
                r"\newcommand{\rpm}{\text{rpm}}\qty{5}{\kilo\rpm}",
                r"{5\,\mathrm{krpm}}",
            ),
            (
                r"\newcommand{\Me}{\mathrm{Me}}\ce{\Me-OH}",
                r"{\mathrm{Me}\mathord{−}\mathrm{OH}}",
            ),
            (
                r"\sin\sigma\sim\angle\text{\foo}",
                r"\sin σ∼\angle\text{\foo}",
            ),
        ]);
        refuses(&[r"\newcommand{\N}{\mathbb{N}}\qty{5}{\N}", r"\text{\ce{?}}"]);
    }

    /// Input made to overflow the stack or run forever is refused, or read, in no time: nested,
    /// long, or read once more at every level.
    #[test]
    fn hostile_formulas_end() {
        let nest =
            |open: &str, n: usize, close: &str| format!("{}x{}", open.repeat(n), close.repeat(n));
        let read = |tex: &str| mathml(tex, false, &Macros::default());
        for (open, close) in [
            ("{", "}"),
            (r"\ce{", "}"),
            (r"\ce{$", "$}"),
            (r"\text{\ce{$", "$}}"),
            (r"\ce{\alpha ->[$", "$]}"),
            (r"\ce{H^{$", "$}}"),
            (r"\ce{A ->[$", "$][$x$]?}"),
            (r"\tag{$", "$}"),
            (r"\abs{", "}"),
            (r"\ip{", "}"),
            (r"\qty(", ")"),
            (r"\dv{", "}(x)"),
        ] {
            assert_eq!(read(&nest(open, 100_000, close)), None, "{open}");
            // Past what doubling at each level could finish.
            read(&nest(open, 80, close));
        }
        read(&nest(r"\ce{A ->[", 100_000, "]}"));
        read(&nest(r"\ce{", 1, &"(".repeat(100_000)));
        read(&format!(r"\num{{{}}}", "1".repeat(200_000)));
        assert!(read(&format!(r"\ce{{{}H}}", "H2O + ".repeat(2_000))).is_some());
        // One list of 3,000 numbers with a unit as long, and a formula of many shorter ones.
        let list = |n| format!(r"\qtylist{{1{}}}{{m{}}}", ";1".repeat(n), ".m".repeat(n));
        assert_eq!(read(&list(3_000)), None);
        assert_eq!(read(&list(30).repeat(1_000)), None);
        read(&list(30).repeat(100));
    }
}
