//! What the tables of pulldown-latex's MathML ask of a stylesheet, written on their elements:
//! accent's pages, the exported and Android's, carry none for them.

/// What a class of pulldown-latex's sets by itself, as its `styles.css` has it.
const CLASSES: [(&str, &str); 8] = [
    ("menv-arraylike", "border-collapse:collapse;"),
    ("menv-hline", "border-top:0.06em solid;"),
    ("menv-hdashline", "border-top:0.06em dashed;"),
    ("menv-left-solid", "border-left:0.06em solid;"),
    ("menv-left-dashed", "border-left:0.06em dashed;"),
    ("menv-right-solid", "border-right:0.06em solid;"),
    ("menv-right-dashed", "border-right:0.06em dashed;"),
    ("menv-border-only", "width:0.1em;padding:0;"),
];

/// A cell's content on its left, and on its right, which a browser has a name of its own for.
const LEFT: &str = "text-align:left;";
const RIGHT: &str = "text-align:right;text-align:-webkit-right;text-align:-moz-right;";

/// `mathml` with the columns and lines of its tables where their classes put them, where a
/// browser centres every column and draws no line.
pub(super) fn styled(mathml: String) -> String {
    if !mathml.contains("<mtable") {
        return mathml;
    }
    let mut out = String::with_capacity(2 * mathml.len());
    // The tag of each table open and of its row, how many rows and cells it has begun, and where in
    // `out` its last cell's style starts.
    let mut open: Vec<(&str, &str, usize, usize, usize)> = Vec::new();
    let mut rest = mathml.as_str();
    while let Some((before, after)) = rest.split_once('<') {
        let (tag, after) = after.split_at(after.find('>').unwrap_or(after.len()));
        rest = after;
        let mut css: String = (CLASSES.iter())
            .filter(|(class, _)| tag.contains(class))
            .map(|(_, css)| *css)
            .collect();
        match (tag.split(' ').next(), open.last_mut()) {
            (Some("mtable"), _) => open.push((tag, "", 0, 0, 0)),
            // Which line of a `multline` is its last, only its end tells.
            (Some("/mtable"), _) => match open.pop() {
                Some((table, _, 2.., _, at)) if table.contains("menv-multline") => {
                    out.insert_str(at, RIGHT);
                }
                _ => {}
            },
            (Some("mtr"), Some(table)) => *table = (table.0, tag, table.2 + 1, 0, table.4),
            (Some("mtd"), Some((table, row, rows, cells, at))) => {
                let of = |class| table.split([' ', '"']).any(|c| c == class);
                css += match *cells % 2 {
                    _ if tag.contains("cell-left") || of("menv-cells-left") => LEFT,
                    _ if tag.contains("cell-right") || of("menv-cells-right") => RIGHT,
                    0 if of("menv-alignlike") => RIGHT,
                    _ if of("menv-alignlike") => LEFT,
                    _ if of("menv-multline") && *rows == 1 => LEFT,
                    _ => "",
                };
                css += match *cells {
                    _ if row.contains("menv-h") && tag.contains("menv-nonumber") => {
                        "padding:0.1em 0 0;"
                    }
                    _ if of("menv-arraylike") => "",
                    0 if of("menv-cases") => "padding-left:0;padding-right:1em;",
                    n if n > 0 && n % 2 == 0 && of("menv-align") => {
                        "padding-left:1em;padding-right:0;"
                    }
                    _ => "padding-left:0;padding-right:0;",
                };
                *cells += 1;
                *at = out.len() + before.len() + "<".len() + tag.len() + " style=\"".len();
            }
            _ => {}
        }
        out.extend([before, "<", tag]);
        // A row pulldown-latex gives a height has a style, its last attribute.
        match (css.as_str(), tag.contains("style=")) {
            ("", _) => {}
            (css, true) => {
                out.pop();
                out.extend([";", css, "\""]);
            }
            (css, false) => out.extend([" style=\"", css, "\""]),
        }
    }
    out + rest
}

/// What starts the group a `\tag` is, a height no formula asks for, as TeX and in the MathML.
pub(super) const TAG: &str = "\\Space{0em}{-8191em}{-1em}";
const MARK: &str = "<mspace width=\"0em\" height=\"-8191em\" depth=\"-1em\" />";

/// Why a formula whose tag is not at the end of a line of its own fails.
pub(super) const UNTAGGED: &str = "a \\tag stands once in a line of a display formula";

/// `mathml` with each `\tag` at the right edge of the page's text, its line in the middle: the
/// formula, or the table it is, becomes a table as wide as the text, a column before it and one of
/// the tags after it sharing what it leaves. `None` where a tag stands in an inline formula, in a
/// part of a line, beside another, or in a line of a `multline` but the last, where TeX has it.
pub(super) fn tagged(mathml: String) -> Option<String> {
    if !mathml.contains(MARK) {
        return Some(mathml);
    }
    let (math, all, _) = element(&mathml)?;
    let table = element(all).filter(|(tag, rows, rest)| {
        let lines = tag.starts_with("mtable") && !tag.contains("menv-arraylike");
        lines && rest.is_empty() && rows.contains(MARK)
    });
    let mut lines = String::new();
    let mut line = |row: &str, cells: &str, tag: &str| {
        let side = "style=\"width:50%;padding:0";
        lines += &format!("<{row}><mtd {side};\"></mtd>{cells}");
        if !tag.is_empty() {
            lines += &format!("<mtd class=\"menv-tag\" {side} 0 0 0.8em;{RIGHT}\">{tag}</mtd>");
        }
        lines += "</mtr>";
    };
    let mut class = "";
    if let Some((table, mut rows, _)) = table {
        class = table.split('"').nth(1).unwrap_or_default();
        while let Some((row, cells, rest)) = element(rows) {
            let (cells, tag) = untag(cells)?;
            if class.contains("menv-multline") && !tag.is_empty() && !rest.is_empty() {
                return None;
            }
            line(row, &cells, &tag);
            rows = rest;
        }
    } else {
        let (body, tag) = untag(all)?;
        let body = format!("<mrow displaystyle=\"true\">{body}</mrow>");
        line(
            "mtr",
            &format!("<mtd style=\"padding:0;\">{body}</mtd>"),
            &tag,
        );
    }
    math.contains("block").then(|| {
        format!(
            "<{math} style=\"container-type:inline-size;\"><mtable class=\"menv-tagged {class}\" \
             style=\"width:100cqw;\">{lines}</mtable></math>"
        )
    })
}

/// `line` without its tag, and the tag, empty where it has none; `None` where that stands in
/// anything but a cell and groups, or is not the only one.
fn untag(line: &str) -> Option<(String, String)> {
    let Some(mark) = line.find(MARK) else {
        return Some((line.to_string(), String::new()));
    };
    let start = line[..mark].rfind('<')?;
    let (row, tag, rest) = element(&line[start..])?;
    let tag = format!("<{row}>{}</mrow>", tag.strip_prefix(MARK)?);
    let mut open = Vec::new();
    for piece in line[..start].split('<').skip(1) {
        let name = piece.split('>').next()?;
        match name.strip_prefix('/') {
            Some(_) => drop(open.pop()),
            None if !name.ends_with('/') => open.push(name),
            None => {}
        }
    }
    let line = format!("{}{rest}", &line[..start]);
    let alone = open
        .iter()
        .all(|n| n.starts_with("mrow") || n.starts_with("mtd"));
    (alone && !line.contains(MARK) && !tag.contains(MARK)).then_some((line, tag))
}

/// The element `xml` starts with: its tag, what it holds, and what follows it.
fn element(xml: &str) -> Option<(&str, &str, &str)> {
    let (tag, inner) = xml.strip_prefix('<')?.split_once('>')?;
    let name = tag.split(' ').next()?;
    let mut depth = 0;
    for (at, _) in inner.match_indices('<') {
        let next = &inner[at + 1..];
        let closes = next.starts_with('/');
        let Some(after) = next[usize::from(closes)..].strip_prefix(name) else {
            continue;
        };
        match closes {
            true if depth == 0 => return Some((tag, &inner[..at], after.strip_prefix('>')?)),
            true => depth -= 1,
            // `<mtable>` starts as `<mtd>` does not, but no name starts another's here.
            false => depth += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::markdown::{math_errors, mathml};

    /// Each cell holds its own side and space, a row that has a height keeping it in its one
    /// `style`, and a table inside a cell counts its own.
    #[test]
    fn columns_stand_where_their_classes_say() {
        let math = |tex| mathml(tex, true, &Default::default()).unwrap();
        let sides = |tex| -> String {
            let math = math(tex);
            let cells = math.split("<mtd").skip(1).map(|c| match c.split_once('>') {
                Some((c, _)) if c.contains("text-align:right") => 'r',
                Some((c, _)) if c.contains("text-align:left") => 'l',
                _ => 'c',
            });
            cells.collect()
        };
        for (tex, want) in [
            (r"\begin{align} a &= b & c &= d \end{align}", "rlrl"),
            (r"\begin{cases} a & b \end{cases}", "ll"),
            (r"\begin{array}{lcr} a & b & c \end{array}", "lcr"),
            (r"\begin{multline} a \\ b \\ c \end{multline}", "lcr"),
            (
                r"\begin{multline} a \\ b \\ \begin{matrix} c \\ d \end{matrix} \end{multline}",
                "lcrcc",
            ),
            (
                r"\begin{aligned} \begin{matrix} a & b & c \end{matrix} &= b \end{aligned}",
                "rcccl",
            ),
            (r"\begin{gather*} a \\ b \end{gather*}", "cc"),
        ] {
            assert_eq!(sides(tex), want, "{tex}");
        }
        let ruled = math(r"\begin{array}{c|c} a & b \\[1em] \hline c & d \end{array}");
        assert!(ruled.contains("border-top") && ruled.contains("border-right"));
        for tag in ruled.split('<') {
            assert!(tag.matches("style=").count() < 2, "{tag}");
        }
    }

    /// A tag stands in the last cell of its line, whatever group it is written in, and one with no
    /// line to end shows the formula's source and says why.
    #[test]
    fn a_tag_ends_its_line() {
        let tags = |tex: &str| -> Vec<bool> {
            let math = mathml(tex, true, &Default::default()).expect(tex);
            assert!(!math.contains("8191em"), "{tex}");
            let rows = math.split("</mtr>").filter(|r| r.contains("width:50%"));
            rows.map(|r| r.contains("menv-tag\"")).collect()
        };
        for (tex, want) in [
            (r"x \tag{1}", &[true][..]),
            (r"\left( \color{red} x \tag*{$\ast$ a} \right)", &[true]),
            (
                r"\begin{align} a &= b \tag{1} \\ c \nonumber \\ \tag{2} d &= e \end{align}",
                &[true, false, true],
            ),
            (
                r"\begin{multline} a \\ b \tag{1} \end{multline}",
                &[false, true],
            ),
        ] {
            assert_eq!(tags(tex), want, "{tex}");
        }
        let plain = |tex| mathml(tex, true, &Default::default()).unwrap();
        let whole = plain(r"\begin{aligned} a \\ b \end{aligned} \tag{1}");
        assert_eq!(whole.matches("menv-tag\"").count(), 1);
        assert!(whole.ends_with("<mrow><mtext>(1)</mtext></mrow></mtd></mtr></mtable></math>"));
        assert_eq!(plain(r"a \notag + \nonumber b"), plain("a + b"));
        for bad in [
            r"$x \tag{1}$",
            r"$$x \tag{1} \tag{2}$$",
            r"$$\frac{x \tag{1}}{2}$$",
            r"$$\begin{matrix} x \tag{1} \end{matrix}$$",
            r"$$\begin{multline} a \tag{1} \\ b \end{multline}$$",
        ] {
            let errors = math_errors(bad, &Default::default());
            assert_eq!(errors.len(), 1, "{bad}");
            assert_eq!(errors[0].1, super::UNTAGGED, "{bad}");
        }
        for bad in [r"$$x \tag{\ref{a}}$$", r"$$x \tag{$a}$$"] {
            assert_eq!(math_errors(bad, &Default::default()).len(), 1, "{bad}");
        }
    }
}
