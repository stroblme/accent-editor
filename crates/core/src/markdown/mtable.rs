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
    // The tag of each table open and of its row, and how many rows and cells it has begun.
    let mut open: Vec<(&str, &str, usize, usize)> = Vec::new();
    let mut rest = mathml.as_str();
    while let Some((before, after)) = rest.split_once('<') {
        let (tag, after) = after.split_at(after.find('>').unwrap_or(after.len()));
        rest = after;
        let mut css: String = (CLASSES.iter())
            .filter(|(class, _)| tag.contains(class))
            .map(|(_, css)| *css)
            .collect();
        match (tag.split(' ').next(), open.last_mut()) {
            (Some("mtable"), _) => open.push((tag, "", 0, 0)),
            (Some("/mtable"), _) => drop(open.pop()),
            (Some("mtr"), Some(table)) => *table = (table.0, tag, table.2 + 1, 0),
            (Some("mtd"), Some((table, row, rows, cells))) => {
                let of = |class| table.split([' ', '"']).any(|c| c == class);
                let last = || {
                    !after
                        .split("</mtable")
                        .next()
                        .is_some_and(|t| t.contains("<mtr"))
                };
                css += match *cells % 2 {
                    _ if tag.contains("cell-left") || of("menv-cells-left") => LEFT,
                    _ if tag.contains("cell-right") || of("menv-cells-right") => RIGHT,
                    0 if of("menv-alignlike") => RIGHT,
                    _ if of("menv-alignlike") => LEFT,
                    _ if of("menv-multline") && *rows == 1 => LEFT,
                    _ if of("menv-multline") && last() => RIGHT,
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

#[cfg(test)]
mod tests {
    use crate::markdown::mathml;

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
}
