//! What a web or mail address pasted over selected note text becomes, a link round that text, in
//! the desktop's editor and the phone's (DESIGN.md, Editing).

use crate::markdown::link_destination;
use crate::note::Syntax;

/// The link in `syntax` that a `clipboard` of one address, blanks round it aside, makes of the
/// `selection` it goes over, or `None` for the ordinary paste.
pub fn link(clipboard: &str, selection: &str, syntax: Syntax) -> Option<String> {
    let url = clipboard.trim();
    (linkable(selection) && is_url(url)).then(|| match syntax {
        Syntax::Org => crate::org::link(url, Some(selection)),
        Syntax::Markdown => format!("[{}]({})", link_text(selection), link_destination(url)),
    })
}

/// Whether an address over `selection` links it, whatever the address: one line, not blank and no
/// address itself.
pub fn linkable(selection: &str) -> bool {
    !selection.contains('\n') && !selection.trim().is_empty() && !is_url(selection.trim())
}

/// Escape link-text brackets and trailing backslashes that could close
/// the link incorrectly. Preserve existing Markdown escapes and code spans.
fn link_text(selection: &str) -> String {
    let mut out = String::with_capacity(selection.len());
    let mut rest = selection;
    // How many backslashes run up to here: an odd count escapes the next character.
    let mut slashes = 0;
    while let Some(c) = rest.chars().next() {
        if c == '`' && slashes % 2 == 0 {
            let taken = code_span(rest);
            out.push_str(&rest[..taken]);
            rest = &rest[taken..];
            slashes = 0;
            continue;
        }
        if matches!(c, '[' | ']') && slashes % 2 == 0 {
            out.push('\\');
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if slashes % 2 == 1 {
        out.push('\\');
    }
    out
}

/// Find the matching backtick run closing `rest`'s code span. Without one,
/// return the opening run length because it is plain text.
fn code_span(rest: &str) -> usize {
    let run = rest.len() - rest.trim_start_matches('`').len();
    let mut at = run;
    while let Some(found) = rest[at..].find('`') {
        let start = at + found;
        let len = rest[start..].len() - rest[start..].trim_start_matches('`').len();
        if len == run {
            return start + len;
        }
        at = start + len;
    }
    run
}

/// One web or mail address and nothing else. Balanced parentheses in it are fine: CommonMark
/// allows them in a link destination, and they are what an address has in practice.
fn is_url(text: &str) -> bool {
    !text.contains(char::is_whitespace)
        && ["http://", "https://", "mailto:"].iter().any(|scheme| {
            text.len() > scheme.len()
                && text
                    .get(..scheme.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_pasted_over_prose_links_it() {
        let linked = |clip, sel| link(clip, sel, Syntax::Markdown);
        assert_eq!(
            linked(" https://example.org/a_(b)\n", "the page").as_deref(),
            Some("[the page](https://example.org/a_(b))"),
            "trimmed, parentheses kept"
        );
        assert_eq!(
            linked("mailto:me@example.org", "me").as_deref(),
            Some("[me](mailto:me@example.org)")
        );
        assert!(linked("HTTP://example.org", "x").is_some(), "any case");
        // Everything else is the ordinary paste.
        assert_eq!(linked("https://a.org https://b.org", "x"), None, "two");
        assert_eq!(linked("see https://a.org", "x"), None, "text");
        assert_eq!(linked("ftp://a.org", "x"), None, "scheme");
        assert_eq!(linked("https://", "x"), None, "no address");
        assert_eq!(linked("https://a.org", "two\nlines"), None, "lines");
        assert_eq!(linked("https://a.org", "https://b.org"), None, "a url");
        assert_eq!(linked("https://a.org", "  "), None, "blank");
        assert_eq!(
            link("https://a.org/[x]", "the page", Syntax::Org).as_deref(),
            Some(r"[[https://a.org/\[x\]][the page]]"),
            "org writes its own link"
        );
    }

    /// A bracket in the selection or a parenthesis the address leaves open would end the link
    /// early: the text's are escaped, and such an address goes between `<` and `>`.
    #[test]
    fn a_link_is_written_so_it_reads_back_whole() {
        let linked = |clip, sel| link(clip, sel, Syntax::Markdown).unwrap();
        let cases = [
            (
                "https://a.org/x",
                "see [1]",
                r"[see \[1\]](https://a.org/x)",
                "see [1]",
            ),
            ("https://a.org/x", r"a\", r"[a\\](https://a.org/x)", r"a\"),
            (
                "https://a.org/x",
                r"kept \]",
                r"[kept \]](https://a.org/x)",
                "kept ]",
            ),
            (
                "https://a.org/x",
                "`a[0]` b",
                "[`a[0]` b](https://a.org/x)",
                "<code>a[0]</code> b",
            ),
            (
                "https://a.org/f(x",
                "open",
                "[open](<https://a.org/f(x>)",
                "open",
            ),
            (
                "https://a.org/x)",
                "shut",
                "[shut](<https://a.org/x)>)",
                "shut",
            ),
            (
                "https://a.org/<b>",
                "angle",
                r"[angle](<https://a.org/\<b\>>)",
                "angle",
            ),
            (
                "https://a.org/f(x)",
                "plain",
                "[plain](https://a.org/f(x))",
                "plain",
            ),
        ];
        for (url, selection, written, shown) in cases {
            assert_eq!(linked(url, selection), written);
            // What the preview makes of it: one link, to the address, around the selection.
            let html = crate::markdown::to_html(&linked(url, selection), &Default::default());
            assert_eq!(html.matches("<a ").count(), 1, "{html}");
            let href = url.replace('<', "%3C").replace('>', "%3E");
            assert!(html.contains(&format!("href=\"{href}\"")), "{html}");
            assert!(html.contains(&format!(">{shown}</a>")), "{html}");
        }
    }
}
