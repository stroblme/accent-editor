//! An ebook's MathML as the TeX a note writes a formula in: the TeX a formula says it was made
//! from, where it says so, else what its Presentation MathML shows, written out. A formula with
//! an element this does not know, or one a note would not render, has none, and keeps its text.

use pulldown_cmark::{Event, Parser};

use super::atoms::{may_define, uncommented};
use super::from_html::{Element, Node, attr, collapse};
use super::{Macros, mathml, options};

/// The formula of `math`, a `<math>` element, and whether it is a display.
pub(super) fn formula(math: &Element) -> Option<(String, bool)> {
    let display = attr(&math.attrs, "display") == Some("block");
    let alt = || attr(&math.attrs, "alttext").filter(|alt| alt.contains('\\'));
    let shown = |tex: &String| reads(tex, display);
    (annotation(math).map(|tex| bare(&tex)).filter(shown))
        .or_else(|| alt().map(bare).filter(shown))
        .or_else(|| row(math).map(|tex| collapse(&tex)).filter(shown))
        .map(|tex| (tex, display))
}

/// The TeX a `<semantics>` in `e` keeps beside the formula.
fn annotation(e: &Element) -> Option<String> {
    let tex = attr(&e.attrs, "encoding").is_some_and(|kind| kind.contains("tex"));
    match e.name == "annotation" && tex {
        true => Some(text(e)),
        false => elements(e).find_map(annotation),
    }
}

/// `tex` on one line, without its comments and the dollars or brackets a page's text wraps it in.
fn bare(tex: &str) -> String {
    let tex = collapse(&uncommented(tex));
    let pairs = [("$$", "$$"), ("$", "$"), (r"\(", r"\)"), (r"\[", r"\]")];
    let inner = (pairs.iter())
        .find_map(|(open, close)| tex.strip_prefix(open)?.strip_suffix(close))
        .unwrap_or(&tex);
    inner.trim().to_string()
}

/// The longest formula taken, in bytes: braces in each other cost pulldown-latex the square of
/// their number, each time the note is shown.
const LONGEST: usize = 8 << 10;

/// Whether a note renders `tex` and reads it back as the one formula it is. One that defines a
/// macro would define it for the whole note, and a few letters of it could write a megabyte.
fn reads(tex: &str, display: bool) -> bool {
    if tex.len() > LONGEST || may_define(tex) {
        return false;
    }
    let md = dollars(tex, display);
    let mut inside = Parser::new_ext(&md, options()).skip(1);
    let formula = match inside.next() {
        Some(Event::InlineMath(read) | Event::DisplayMath(read)) => &*read == tex,
        _ => false,
    };
    formula && inside.count() == 1 && mathml(tex, display, &Macros::default()).is_some()
}

/// `tex` between its dollars.
pub(super) fn dollars(tex: &str, display: bool) -> String {
    match display {
        true => format!("$${tex}$$"),
        false => format!("${tex}$"),
    }
}

/// `tex` without a `|`, which would split a table's row: `\vert`, and `\Vert` for `\|`.
pub(super) fn without_bars(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    let mut chars = tex.chars();
    while let Some(c) = chars.next() {
        match c {
            '|' => out.push_str(r"\vert "),
            '\\' => match chars.next() {
                Some('|') => out.push_str(r"\Vert "),
                next => out.extend([Some(c), next].into_iter().flatten()),
            },
            _ => out.push(c),
        }
    }
    collapse(&out)
}

/// The functions TeX has a command for.
const FUNCTIONS: &str = "sin cos tan cot sec csc arcsin arccos arctan sinh cosh tanh coth log ln \
                         lg exp lim limsup liminf max min sup inf det gcd deg dim ker hom arg Pr";

/// The operators whose limits stand over and under them.
const LARGE: &str = r"∑ \sum ∏ \prod ∐ \coprod ⋃ \bigcup ⋂ \bigcap ⋁ \bigvee ⋀ \bigwedge ⨁ \bigoplus
    ⨂ \bigotimes ⨆ \bigsqcup ∫ \int ∬ \iint ∭ \iiint ∮ \oint";

/// The other characters a formula writes as something else; any not here stands for itself.
const SYMBOLS: &str = r"\ \backslash { \{ } \} % \% # \# & \& $ \$ _ \_ ~ \sim ^ \hat{} | \vert
    ‖ \Vert − - ∕ / ′ \prime ″ \prime\prime … \ldots";

/// The alphabets a `mathvariant` names.
const ALPHABETS: &str = r"normal \mathrm bold \mathbf bold-italic \boldsymbol double-struck \mathbb
    script \mathcal bold-script \mathcal fraktur \mathfrak bold-fraktur \mathfrak";

/// The marks over a letter and over more than one, and those under either.
const OVER: &str = r"^ \hat ˆ \hat ̂ \hat ~ \tilde ˜ \tilde ¯ \bar ‾ \bar → \vec ⃗ \vec ˙ \dot . \dot
    ¨ \ddot ˇ \check ⏞ \overbrace";
const OVER_MANY: &str = r"^ \widehat ˆ \widehat ̂ \widehat ~ \widetilde ˜ \widetilde ¯ \overline
    ‾ \overline → \overrightarrow ⃗ \overrightarrow ⏞ \overbrace";
const UNDER: &str = r"_ \underline ¯ \underline ‾ \underline ̲ \underline ⏟ \underbrace";

/// What `table`, pairs between spaces, writes for `key`.
fn command(table: &'static str, key: &str) -> Option<&'static str> {
    let mut words = table.split_ascii_whitespace();
    while let (Some(name), Some(tex)) = (words.next(), words.next()) {
        if name == key {
            return Some(tex);
        }
    }
    None
}

fn elements(e: &Element) -> impl Iterator<Item = &Element> {
    e.children.iter().filter_map(|node| match node {
        Node::Element(e) => Some(e),
        _ => None,
    })
}

/// The characters straight inside `e`, an annotation or a token.
fn text(e: &Element) -> String {
    let texts = e.children.iter().filter_map(|node| match node {
        Node::Text(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

/// Pieces of TeX in a row, a space after a command the next one's letter would run into.
fn joined(pieces: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let letter = |c: char| c.is_ascii_alphabetic();
    let mut out = String::new();
    for piece in pieces {
        // No command is as long as forty letters, which a formula of letters alone may be.
        let end = &out[out.floor_char_boundary(out.len().saturating_sub(40))..];
        let command = end.ends_with(letter) && end.trim_end_matches(letter).ends_with('\\');
        if command && piece.as_ref().starts_with(letter) {
            out.push(' ');
        }
        out.push_str(piece.as_ref());
    }
    out
}

/// A token's characters, without those that write what nobody sees (a function applied, a
/// product).
fn symbols(token: &str) -> String {
    joined(token.chars().map(|c| match c {
        '\u{2061}'..='\u{2064}' => String::new(),
        // The CJK brackets books write for mathematical ones.
        '\u{2329}' | '\u{3008}' => "⟨".into(),
        '\u{232a}' | '\u{3009}' => "⟩".into(),
        c => {
            let c = c.to_string();
            let tex = command(SYMBOLS, &c).or(command(LARGE, &c));
            tex.map_or(c, String::from)
        }
    }))
}

/// An identifier or an operator: a function by its command, another word upright, a letter in
/// the alphabet `variant` names.
fn named(token: &str, variant: Option<&str>) -> String {
    let word = token.chars().count() > 1 && token.chars().all(char::is_alphabetic);
    match variant.and_then(|v| command(ALPHABETS, v)) {
        _ if FUNCTIONS.split(' ').any(|f| f == token) => format!(r"\{token}"),
        Some(alphabet) if token.chars().all(char::is_alphanumeric) => {
            format!("{alphabet}{{{token}}}")
        }
        _ if word => format!(r"\operatorname{{{token}}}"),
        _ => symbols(token),
    }
}

/// `inner` between two fences, which grow around a fraction or a table; an empty one is none.
fn fenced(open: &str, inner: &str, close: &str) -> String {
    if ![r"\frac", r"\genfrac", r"\begin"]
        .iter()
        .any(|tall| inner.contains(tall))
    {
        return joined([open, inner, close]);
    }
    let side = |fence: &str| if fence.is_empty() { "." } else { fence }.to_string();
    joined([
        &format!(r"\left{}", side(open)),
        inner,
        &format!(r"\right{}", side(close)),
    ])
}

/// What `e` holds, one after another, as [`fenced`] where fences stand at both ends, or a brace
/// before the cases it opens on.
fn row(e: &Element) -> Option<String> {
    const FENCES: &str = r"( ) [ ] \{ \} \vert \Vert ⌊ ⌋ ⌈ ⌉ ⟨ ⟩";
    let mut pieces: Vec<String> = Vec::new();
    for child in elements(e) {
        let piece = tex(child)?;
        let sign = matches!(piece.as_str(), "=" | "+" | "-" | "<" | ">");
        let spaced = sign && child.name == "mo" && !pieces.is_empty();
        pieces.push(if spaced { format!(" {piece} ") } else { piece });
    }
    let fence = |piece: &String| FENCES.split(' ').any(|f| f == piece);
    Some(match pieces.as_slice() {
        [open, inner @ .., close] if fence(open) && fence(close) && !inner.iter().any(fence) => {
            fenced(open, &joined(inner), close)
        }
        [open, inner] if open == r"\{" => fenced(open, inner, ""),
        all => joined(all),
    })
}

/// `e` as TeX, `None` where it or anything in it is an element this does not know.
fn tex(e: &Element) -> Option<String> {
    let children: Vec<&Element> = elements(e).collect();
    let part = |i: usize| children.get(i).and_then(|e| tex(e));
    let token = collapse(&text(e));
    let number = |name: &str| {
        let value = attr(&e.attrs, name)?;
        value
            .trim_end_matches(|c: char| c.is_ascii_alphabetic())
            .parse::<f64>()
            .ok()
    };
    Some(match e.name.as_str() {
        "mrow" | "mstyle" | "mpadded" | "mtd" => row(e)?,
        "semantics" => part(0)?,
        "mi" | "mo" => named(&token, attr(&e.attrs, "mathvariant")),
        "mn" => symbols(&token).replace(',', "{,}"),
        "mtext" if token.contains(['\\', '{', '}', '%', '#', '&', '$', '~', '^']) => return None,
        "mtext" => format!(r"\text{{{}}}", text(e).replace('\u{a0}', " ")),
        "mspace" if number("width").is_some_and(|w| w >= 1.0) => r"\quad ".into(),
        "mspace" => r"\,".into(),
        "msub" => scripts(group(&part(0)?), Some(part(1)?), None),
        "msup" => scripts(group(&part(0)?), None, Some(part(1)?)),
        "msubsup" => scripts(group(&part(0)?), Some(part(1)?), Some(part(2)?)),
        "munder" => limits(part(0)?, Some(part(1)?), None),
        "mover" => limits(part(0)?, None, Some(part(1)?)),
        "munderover" => limits(part(0)?, Some(part(1)?), Some(part(2)?)),
        "mfrac" if number("linethickness") == Some(0.0) => {
            format!(
                r"\genfrac{{}}{{}}{{0pt}}{{}}{{{}}}{{{}}}",
                part(0)?,
                part(1)?
            )
        }
        "mfrac" => format!(r"\frac{{{}}}{{{}}}", part(0)?, part(1)?),
        "msqrt" => format!(r"\sqrt{{{}}}", row(e)?),
        "mroot" => format!(r"\sqrt[{{{}}}]{{{}}}", part(1)?, part(0)?),
        "mfenced" => {
            let given = |name, default| symbols(attr(&e.attrs, name).unwrap_or(default).trim());
            let parts: Option<Vec<String>> = children.iter().map(|e| tex(e)).collect();
            let inner = parts?.join(&given("separators", ","));
            fenced(&given("open", "("), &inner, &given("close", ")"))
        }
        "mtable" => table(&children)?,
        _ => return None,
    })
}

/// `tex` as the base of a script or under a mark: a character or a command by itself, else in
/// braces.
fn group(tex: &str) -> String {
    let command = tex.strip_prefix('\\').unwrap_or("0");
    match tex.chars().count() == 1 || command.chars().all(|c| c.is_ascii_alphabetic()) {
        true => tex.to_string(),
        false => format!("{{{tex}}}"),
    }
}

/// `base` with its scripts, a prime as TeX's own.
fn scripts(base: String, sub: Option<String>, sup: Option<String>) -> String {
    let prime = sup.as_deref() == Some(r"\prime");
    let mut out = base + if prime { "'" } else { "" };
    out.extend(sub.map(|sub| format!("_{{{sub}}}")));
    out.extend(sup.filter(|_| !prime).map(|sup| format!("^{{{sup}}}")));
    out
}

/// `base` with something under and over it: an operator's limits, what a brace says, a mark, or
/// one thing set against another.
fn limits(base: String, under: Option<String>, over: Option<String>) -> String {
    let name = base.strip_prefix('\\').unwrap_or_default();
    let large = LARGE.split_ascii_whitespace().any(|w| w == base)
        || FUNCTIONS.split(' ').any(|f| f == name)
        || name.starts_with("operatorname{");
    let marked = (over.as_deref()).is_some_and(|over| command(OVER, over).is_some());
    if large && !marked {
        return scripts(base + r"\limits", under, over);
    }
    if name.starts_with("underbrace{") || name.starts_with("overbrace{") {
        return scripts(base, under, over);
    }
    let mut out = base;
    if let Some(under) = under {
        out = match command(UNDER, under.trim_start_matches('\\')) {
            Some(mark) => format!("{mark}{{{out}}}"),
            None => format!(r"\underset{{{under}}}{{{out}}}"),
        };
    }
    if let Some(over) = over {
        let marks = if group(&out) == out { OVER } else { OVER_MANY };
        out = match command(marks, &over.replace(r"\sim", "~").replace(r"\hat{}", "^")) {
            Some(mark) => format!("{mark}{{{out}}}"),
            None => format!(r"\overset{{{over}}}{{{out}}}"),
        };
    }
    out
}

/// A table of `rows`: a matrix, or an array where its first row's cells are not all centred.
fn table(rows: &[&Element]) -> Option<String> {
    let side = |cell: &Element| match attr(&cell.attrs, "columnalign") {
        Some("left") => 'l',
        Some("right") => 'r',
        _ => 'c',
    };
    let columns: String = rows.first().map(|tr| elements(tr).map(side).collect())?;
    let width = rows.iter().map(|tr| elements(tr).count()).max()?;
    let (name, columns) = match columns.contains(['l', 'r']) {
        true => ("array", format!("{{{columns:c<width$}}}")),
        false => ("matrix", String::new()),
    };
    let lines: Option<Vec<String>> = (rows.iter())
        .map(|tr| {
            let cells: Option<Vec<String>> = elements(tr).map(tex).collect();
            (tr.name == "mtr").then_some(cells?.join(" & "))
        })
        .collect();
    let lines = lines?.join(r" \\ ");
    Some(format!(r"\begin{{{name}}}{columns} {lines} \end{{{name}}}"))
}

#[cfg(test)]
mod tests {
    use crate::markdown::{Book, Page};

    /// What a paragraph of an ebook holding `math` is written as.
    fn note(math: &str) -> String {
        let book = Book {
            resolve: &|_| None,
            drawing: &|_| None,
            usual: None,
        };
        Page::read(&format!("<p>{math}</p>"), &|_, _, _| String::new())
            .write(&book)
            .0
    }

    #[test]
    fn a_formula_is_the_tex_it_says_it_was_made_from() {
        for (math, md) in [
            (
                r#"<m:math display="block"><m:semantics><m:mi>x</m:mi><m:annotation
encoding="application/x-tex">\frac{a}{b} % half
 + c</m:annotation></m:semantics></m:math>"#,
                r"$$\frac{a}{b} + c$$",
            ),
            (r#"<math alttext="$\alpha$"><mi>x</mi></math>"#, r"$\alpha$"),
            // One in words, one that does not parse, and one that would end the formula early.
            (r#"<math alttext="an x"><mi>x</mi></math>"#, "$x$"),
            (r#"<math alttext="\nothing{x}"><mi>x</mi></math>"#, "$x$"),
            (r#"<math alttext="\alpha$ and $x"><mi>x</mi></math>"#, "$x$"),
        ] {
            assert_eq!(note(math), md, "{math}");
        }
    }

    #[test]
    fn presentation_mathml_is_written_as_tex() {
        for (mathml, tex) in [
            (
                "<mi>a</mi><mo>=</mo><mi>α</mi><mo>\u{2062}</mo><mi>b</mi>",
                "a = αb",
            ),
            (
                "<mi>sin</mi><mo>\u{2061}</mo><mi>x</mi><mo>−</mo><mi>rank</mi>",
                r"\sin x - \operatorname{rank}",
            ),
            (
                "<msup><mi>f</mi><mo>′</mo></msup><msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup>",
                "f'x_{i}^{2}",
            ),
            (
                "<mfrac><mn>1</mn><msqrt><mn>2</mn></msqrt></mfrac><mroot><mi>x</mi><mn>3</mn></mroot>",
                r"\frac{1}{\sqrt{2}}\sqrt[{3}]{x}",
            ),
            (
                "<munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover><mi>i</mi>",
                r"\sum\limits_{i = 1}^{n}i",
            ),
            (
                "<mover><mi>x</mi><mo>^</mo></mover><mover><mi>AB</mi><mo>→</mo></mover><munder><mi>x</mi><mi>y</mi></munder>",
                r"\hat{x}\overrightarrow{\operatorname{AB}}\underset{y}{x}",
            ),
            (
                "<mrow><mo>(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>)</mo></mrow><mfenced open='|' close='|'><mi>x</mi></mfenced>",
                r"\left(\frac{a}{b}\right)\vert x\vert",
            ),
            (
                "<mfenced><mi>x</mi><mi>y</mi></mfenced><mo>&amp;</mo><mi mathvariant='bold'>v</mi>",
                r"(x,y)\&\mathbf{v}",
            ),
            (
                "<mrow><mo>{</mo><mtable><mtr><mtd columnalign='left'><mi>a</mi></mtd><mtd><mtext> if </mtext></mtd></mtr></mtable></mrow>",
                r"\left\{\begin{array}{lc} a & \text{ if } \end{array}\right.",
            ),
            (
                "<mtable><mtr><mtd><mn>1</mn></mtd><mtd/></mtr><mtr><mtd/><mtd><mn>1</mn></mtd></mtr></mtable>",
                r"\begin{matrix} 1 & \\ & 1 \end{matrix}",
            ),
        ] {
            assert_eq!(
                note(&format!("<math>{mathml}</math>")),
                format!("${tex}$"),
                "{mathml}"
            );
        }
        // An element it does not know keeps the formula's text.
        let unknown = "<math><menclose><mi>x</mi></menclose><mo>=</mo><mn>1</mn></math>";
        assert_eq!(note(unknown), "x=1");
    }

    #[test]
    fn formulas_stand_beside_prices_and_each_other_and_in_a_cell() {
        let x = "<math><mi>x</mi></math>";
        assert_eq!(note(&format!("$5, {x}{x} and $6")), r"\$5, $x$ $x$ and \$6");
        assert_eq!(note("$5 and $6"), "$5 and $6");
        let bars = r#"<math display="block" alttext="|x| \|y\| \alpha"></math>"#;
        assert_eq!(
            note(&format!(
                "<table><tr><td>{bars}</td><td>b</td></tr></table>"
            )),
            "| $\\vert x\\vert \\Vert y\\Vert \\alpha$ | b |\n| --- | --- |"
        );
        assert_eq!(
            note(&format!(
                "<switch><case>{x}</case><default>x in words</default></switch>"
            )),
            "$x$"
        );
    }
}
