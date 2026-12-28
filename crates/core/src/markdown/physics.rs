//! The commands of LaTeX's physics package, each turned into the plain TeX pulldown-latex reads.
//!
//! What a page has without the package stays as it is: `\div` is ÷, `\bra`, `\ket`, `\braket` and
//! `\set` are braket's, `\sin(x)` keeps its parentheses at their size, and a `\qty` before a brace
//! or an option is siunitx's.

use super::atoms::substitute;
use super::atoms::{argument, control_sequence, fence, marked, optional, ordinary_next, rewrite};
use super::packages::BYTES;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Why a formula one of these commands is still in after [`command`] fails.
pub(super) const UNREAD: &str = "a physics command accent cannot read";

/// Each command by its names, how many arguments in braces it is read with, and what it is: `#9`
/// is the power in brackets after it, and `#8` what makes the brackets of Dirac's all as tall.
#[rustfmt::skip]
const COMMANDS: &[(&str, usize, &str)] = &[
    ("abs absolutevalue vqty", 1, r"\left|#1\right|"),
    ("norm", 1, r"\left\|#1\right\|"),
    ("pqty", 1, r"\left(#1\right)"),
    ("bqty", 1, r"\left[#1\right]"),
    ("Bqty", 1, r"\left\{#1\right\}"),
    ("eval evaluated", 1, r"\left.#1\right|"),
    ("order", 1, r"\mathcal{O}\left(#1\right)"),
    ("comm commutator", 2, r"\left[#1,#2\right]"),
    ("acomm anticommutator pb poissonbracket", 2, r"\left\{#1,#2\right\}"),
    ("vb vectorbold", 1, r"\mathbf{#1}"),
    ("va vectorarrow", 1, r"\vec{\mathbf{#1}}"),
    ("vu vectorunit", 1, r"\hat{\mathbf{#1}}"),
    ("vdot dotproduct", 0, r"\cdot "),
    ("cross cp crossproduct", 0, r"\times "),
    ("grad gradient", 0, r"\mathbf{\nabla}"),
    ("divergence", 0, r"\mathbf{\nabla}\cdot "),
    ("curl", 0, r"\mathbf{\nabla}\times "),
    ("laplacian", 0, r"\nabla^{2}"),
    ("tr trace", 0, r"\operatorname{tr}"),
    ("Tr Trace", 0, r"\operatorname{Tr}"),
    ("rank", 0, r"\operatorname{rank}"),
    ("erf", 0, r"\operatorname{erf}"),
    ("Res", 0, r"\operatorname{Res}"),
    ("pv principalvalue", 0, r"\mathcal{P}"),
    ("PV", 0, r"\text{P.V.}"),
    ("qq qqtext", 1, r"\quad\text{#1}\quad "),
    ("qc qcomma", 0, r",\quad "),
    ("dd differential", 0, r"\mathrm{d}#9"),
    ("dd differential", 1, r"\mathrm{d}#9#1"),
    ("var variation", 0, r"\delta #9"),
    ("var variation", 1, r"\delta #9#1"),
    ("dv derivative", 1, r"\frac{\mathrm{d}#9}{\mathrm{d}#1#9}"),
    ("dv derivative", 2, r"\frac{\mathrm{d}#9#1}{\mathrm{d}#2#9}"),
    ("pdv partialderivative pderivative", 1, r"\frac{\partial #9}{\partial #1#9}"),
    ("pdv partialderivative pderivative", 2, r"\frac{\partial #9#1}{\partial #2#9}"),
    ("pdv partialderivative pderivative", 3, r"\frac{\partial^{2}#1}{\partial #2\partial #3}"),
    ("fdv functionalderivative fderivative", 1, r"\frac{\delta #9}{\delta #1#9}"),
    ("fdv functionalderivative fderivative", 2, r"\frac{\delta #9#1}{\delta #2#9}"),
    ("ip innerproduct", 1, r"\left\langle #1\right|\left.#1\right\rangle"),
    ("ip innerproduct", 2, r"\left\langle #1#8\right|\left.#2#8\right\rangle"),
    ("dyad outerproduct ketbra op", 1, r"\left|#1\right\rangle\left\langle #1\right|"),
    ("dyad outerproduct ketbra op", 2, r"\left|#1#8\right\rangle\left\langle #2#8\right|"),
    ("ev expval expectationvalue", 1, r"\left\langle #1\right\rangle"),
    ("ev expval expectationvalue", 2, r"\left\langle #2#8\right|#1\left|#2#8\right\rangle"),
    ("mel matrixel matrixelement", 3, r"\left\langle #1#8\right|#2\left|#3#8\right\rangle"),
    ("mqty matrixquantity smqty smallmatrixquantity", 1, r"\begin{matrix}#1\end{matrix}"),
    ("pmqty spmqty", 1, r"\left(\begin{matrix}#1\end{matrix}\right)"),
    ("Pmqty sPmqty", 1, r"\left\lgroup\begin{matrix}#1\end{matrix}\right\rgroup"),
    ("bmqty sbmqty", 1, r"\left[\begin{matrix}#1\end{matrix}\right]"),
    ("vmqty svmqty mdet smdet matrixdeterminant", 1, r"\left|\begin{matrix}#1\end{matrix}\right|"),
];

/// The functions LaTeX lacks, each shown by its own name and with a power in brackets.
const FUNCTIONS: &str = "csch sech asin acos atan acsc asec acot arccsc arcsec arccot";

/// What each command is by its name and how many arguments it is read with.
static TEMPLATES: LazyLock<HashMap<(&str, usize), String>> = LazyLock::new(|| {
    let function = |name| ((name, 0), format!("\\operatorname{{{name}}}#9"));
    let functions = FUNCTIONS.split(' ').map(function);
    let commands = COMMANDS.iter().flat_map(|(names, count, tex)| {
        (names.split(' ')).map(move |name| ((name, *count), tex.to_string()))
    });
    functions.chain(commands).collect()
});

/// Whether `\name` is one of the package's commands, but for `\qty`.
pub(super) fn known(name: &str) -> bool {
    (0..4).any(|n| TEMPLATES.contains_key(&(name, n)))
}

/// The command `\name`, one of the [`known`] or `\qty`, and its arguments, `after`, as
/// pulldown-latex reads them, and what follows it; `before` is what stands before it in its
/// group. `None` where accent cannot read it for certain.
pub(super) fn command<'a>(
    name: &str,
    after: &'a str,
    before: Option<char>,
) -> Option<(String, &'a str)> {
    let template = |n| TEMPLATES.get(&(name, n)).map(String::as_str);
    let has = |part: &str| (0..4).any(|n| template(n).is_some_and(|t| t.contains(part)));
    // What stands without arguments has no star, which would be a `*` after it.
    let stars = if template(0).is_some() { 0 } else { 2 };
    let s = after.trim_start();
    let stars = s.bytes().take(stars).take_while(|b| *b == b'*').count();
    let mut s = if stars > 0 { &s[stars..] } else { after };
    let mut power = String::new();
    if let Some((n, rest)) = optional(s).filter(|_| has("#9")) {
        (power, s) = (format!("^{{{}}}", rewrite(n)), rest);
    }
    let next = s.trim_start();
    let big = next.starts_with('\\').then(|| control_sequence(next));
    let big = big.filter(|(cs, _)| ["\\big", "\\Big", "\\bigg", "\\Bigg"].contains(cs));
    let (big, mut rest) = big.unwrap_or(("", s));

    let mut args = Vec::new();
    let matrix = has("\\begin");
    let pairs = if name == "eval" { "(|[|" } else { "()[]||" };
    let brackets = matches!(name, "qty" | "eval") || matrix && name.ends_with("mqty");
    let mut tex = match bracketed(rest, pairs).filter(|_| brackets) {
        // `\qty(…)`, `\eval(…|` and `\mqty(…)`, whose star asks for flattened parentheses.
        Some((left, inner, right, after)) => {
            args.push(rewrite(inner));
            rest = after;
            match template(1) {
                Some(_) if matrix && stars > 0 && left == "(" => TEMPLATES[&("Pmqty", 1)].clone(),
                Some(tex) if matrix => format!("\\left{left}{tex}\\right{right}"),
                _ => format!("\\left{left}#1\\right{right}"),
            }
        }
        None => {
            // `\vb a` takes a lone token, as a command with delimiters or a matrix does not.
            let token = template(0).is_none() && !has("\\left") && !matrix;
            let most = (1..4).rev().find(|n| template(*n).is_some()).unwrap_or(0);
            while args.len() < most
                && (token && args.is_empty() || rest.trim_start().starts_with('{'))
            {
                let (arg, after) = argument(rest)?;
                args.push(rewrite(arg));
                rest = after;
            }
            template(args.len())?.to_string()
        }
    };
    // `\qq`'s argument is text, in which a command would show as it is written.
    let text = tex.contains("\\text{#1}") && args[0].contains(['\\', '$']);
    if text || !power.is_empty() && !tex.contains("#9") {
        return None;
    }
    // An operator between two states makes their brackets no taller, unless there are two stars.
    let states = (0..args.len()).filter(|i| stars > 1 || !tex.contains(&format!("|#{}\\", i + 1)));
    let tall = states.map(|i| &*args[i]).collect::<String>();
    let tall = if stars == 1 {
        String::new()
    } else {
        marked("vphantom", &tall)?
    };
    if !big.is_empty() || stars == 1 && !matrix {
        tex = resized(&tex, big);
    }
    if matrix && name.starts_with('s') {
        tex.insert_str(0, "\\scriptstyle ");
    }
    let bare = args.is_empty();
    let differential = matches!(name, "dd" | "differential" | "var" | "variation");
    let mut spaced = differential && !bare;
    // What an operator is applied to, in brackets that grow to it.
    let mut applied = String::new();
    if bare || args.len() == 1 && tex.starts_with("\\frac") {
        let operator = tex.starts_with("\\operatorname");
        let pairs = if operator { "()[]" } else { "()" };
        if let Some((left, of, right, after)) = bracketed(rest, pairs) {
            applied = fence("\\left", left, &rewrite(of), right)?;
            tex += if operator { "\\!#7" } else { "#7" };
            (rest, spaced) = (after, differential);
        }
    }
    let arg = |i| args.get(i).map_or("", String::as_str);
    let all = [arg(0), arg(1), arg(2), "", "", "", &applied, &tall, &power];
    let mut tex = substitute(&tex, &all)?;
    // The thin space of an inner atom, but beside a sign or a bracket, once between two.
    if spaced {
        let next = rest.trim_start();
        if before.is_some_and(|c| c.is_alphanumeric() || ")]}".contains(c)) {
            tex.insert_str(0, "\\,");
        }
        let another = next.starts_with("\\dd") || next.starts_with("\\var");
        tex += if !another && ordinary_next(next) {
            "\\,"
        } else {
            ""
        };
    }
    let tex = if bare { tex } else { format!("{{{tex}}}") };
    (tex.len() <= BYTES).then_some((tex, rest))
}

/// The template `tex` with its delimiters as large as `big`, one of `\big` and its like, says, or
/// for a star, `big` being empty, as it is with those of their own size, a bold in italics, a
/// fraction in one line and no space before a text.
fn resized(tex: &str, big: &str) -> String {
    let own = |change: &[(&str, &str)]| {
        (change.iter()).fold(tex.replace("\\left.", ""), |tex, (from, to)| {
            tex.replace(from, to)
        })
    };
    if !big.is_empty() {
        return own(&[
            ("\\left", &format!("{big}l")),
            ("\\right", &format!("{big}r")),
        ]);
    }
    // Between two states a bar has no side.
    let bars = match tex.contains("\\rangle") {
        true => ["\\mathord{|}"; 2],
        false => ["\\lvert ", "\\rvert "],
    };
    own(&[
        ("\\left|", bars[0]),
        ("\\right|", bars[1]),
        ("\\left\\|", "\\lVert "),
        ("\\right\\|", "\\rVert "),
        ("\\left", ""),
        ("\\right", ""),
        ("\\mathbf", "\\boldsymbol"),
        ("\\quad\\text", "\\text"),
        ("}{", "}\\mathord{/}{"),
        ("\\frac", ""),
    ])
}

/// What `s` holds from the bracket it starts with to the one that closes it, those two, and what
/// follows, for the brackets `pairs` lists, each before its closing one.
fn bracketed<'a, 'p>(s: &'a str, pairs: &'p str) -> Option<(&'p str, &'a str, &'p str, &'a str)> {
    let s = s.trim_start();
    let pair = (0..pairs.len())
        .step_by(2)
        .find(|&i| s.starts_with(&pairs[i..i + 1]))?;
    let (open, close) = (&pairs[pair..pair + 1], &pairs[pair + 1..pair + 2]);
    let (mut depth, mut braces) = (0, 0usize);
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '{' => braces += 1,
            '}' => braces = braces.checked_sub(1)?,
            _ if braces > 0 => {}
            _ if s[i..].starts_with(close) && depth == 0 => {
                return Some((open, &s[1..i], close, &s[i + 1..]));
            }
            _ if s[i..].starts_with(close) => depth -= 1,
            _ if s[i..].starts_with(open) => depth += 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::markdown::{Macros, math_errors, mathml};

    fn read(tex: &str) -> Option<String> {
        mathml(tex, false, &Macros::default())
    }

    /// Each command shows what the TeX beside it does.
    #[test]
    fn commands_are_physics_s() {
        for (tex, plain) in [
            (r"\qty(\frac ab(c))", r"{\left(\frac ab(c)\right)}"),
            (r"\qty\Big|x|", r"{\Bigl|x\Bigr|}"),
            (r"\abs{x} \abs*{x}", r"{\left|x\right|} {\lvert x\rvert}"),
            (r"\norm\big{x}", r"{\bigl\|x\bigr\|}"),
            (r"\eval{x}_0^1", r"{\left.x\right|}_0^1"),
            (r"\eval[x|_0", r"{\left[x\right|}_0"),
            (r"\order{x^2}", r"{\mathcal{O}\left(x^2\right)}"),
            (
                r"\comm{A}{B} \pb{A}{B}",
                r"{\left[A,B\right]}{\left\{A,B\right\}}",
            ),
            (r"\vb a \va*{b}", r"{\mathbf{a}}{\vec{\boldsymbol{b}}}"),
            (r"a \cross b \vdot c", r"a \times b \cdot c"),
            (r"\grad\Psi", r"\mathbf{\nabla}\Psi"),
            (r"\curl(a+b)", r"\mathbf{\nabla}\times \left(a+b\right)"),
            (r"\tr\rho", r"\operatorname{tr}\rho"),
            (r"\Res[f(z)]", r"\operatorname{Res}\!\left[f(z)\right]"),
            (r"\asin[2](x)", r"\operatorname{asin}^{2}\!\left(x\right)"),
            (r"\int f \dd{x} = 5", r"\int f {\,\mathrm{d}x} = 5"),
            (
                r"\dd{x}\dd[2]{y} f",
                r"{\mathrm{d}x}{\,\mathrm{d}^{2}y\,} f",
            ),
            (r"\dd x", r"\mathrm{d}x"),
            (
                r"\dv{x}(f)",
                r"{\frac{\mathrm{d}}{\mathrm{d}x}\left(f\right)}",
            ),
            (
                r"\dv[n]{f}{x}",
                r"{\frac{\mathrm{d}^{n}f}{\mathrm{d}x^{n}}}",
            ),
            (
                r"\pdv{f}{x}{y}",
                r"{\frac{\partial^{2}f}{\partial x\partial y}}",
            ),
            (r"\fdv*{F}{g}", r"{{\delta F}\mathord{/}{\delta g}}"),
            (r"\ip*{a}{b}", r"{\langle a\mathord{|}b\rangle}"),
            (
                r"\mel*{n}{A}{m}",
                r"{\langle n\mathord{|}A\mathord{|}m\rangle}",
            ),
            (r"\ev{A}", r"{\left\langle A\right\rangle}"),
            (
                r"\mqty(a & b \\ c & d)",
                r"{\left(\begin{matrix}a & b \\ c & d\end{matrix}\right)}",
            ),
            (
                r"x \qq{if} y \qq*{b}",
                r"x {\quad\text{if}\quad} y {\text{b}\quad}",
            ),
            (r"\text{of \abs{x}}", r"{\text{of }{\left|x\right|}\text{}}"),
            // One inside another, and the page's own before the package's.
            (
                r"\abs{\dv{f}{x}}",
                r"{\left|{\frac{\mathrm{d}f}{\mathrm{d}x}}\right|}",
            ),
            (r"\newcommand{\abs}[1]{#1!}\abs{x}", "x!"),
        ] {
            assert!(read(plain).is_some(), "{plain}");
            assert_eq!(read(tex), read(plain), "{tex}");
        }
        for bad in [
            r"\pdv[3]{f}{x}{y}",
            r"\qty(x",
            r"\abs x",
            r"\comm{A}",
            r"\mel{a}{b}",
            r"\abs{\ce{?}}",
            r"\qq{\alpha}",
        ] {
            assert_eq!(
                math_errors(&format!("${bad}$"), &Macros::default()).len(),
                1,
                "{bad}"
            );
        }
        assert_eq!(
            math_errors(r"$\qty(x$", &Macros::default())[0].1,
            super::super::packages::UNREAD
        );
        assert_eq!(
            math_errors(r"$\abs x$", &Macros::default())[0].1,
            super::UNREAD
        );
    }

    /// Dirac's brackets are as tall as both states, and as the operator too with two stars.
    #[test]
    fn brackets_are_as_tall_as_the_states() {
        let mark = |tex: &str| super::marked("vphantom", tex).unwrap();
        for (tex, room) in [(r"\mel{n}{A}{m}", "nm"), (r"\mel**{n}{A}{m}", "nAm")] {
            let (tall, room) = (
                super::command(&tex[1..4], &tex[4..], None).unwrap().0,
                mark(room),
            );
            assert_eq!(
                tall,
                format!(r"{{\left\langle n{room}\right|A\left|m{room}\right\rangle}}")
            );
        }
    }

    /// No command here is one pulldown-latex or braket's forms have, whose meaning it would change.
    #[test]
    fn no_command_had_a_meaning() {
        let storage = pulldown_latex::Storage::new();
        for (name, _) in super::TEMPLATES.keys() {
            let tex = format!("\\{name}{{a}}{{b}}{{c}}");
            assert!(
                pulldown_latex::Parser::new(&tex, &storage).any(|e| e.is_err()),
                "{name}"
            );
        }
        for name in ["div", "bra", "ket", "braket", "set", "sin", "Re", "exp"] {
            assert!(!super::known(name), "{name}");
        }
    }
}
