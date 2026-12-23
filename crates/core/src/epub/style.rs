//! What of an ebook's styling carries meaning, read from the stylesheets its chapters link and
//! hold: italic, bold, small capitals, capitals, centred and right-aligned paragraphs, smaller
//! text and the room that sets a scene off. A book exported from a page layout says all of these
//! in classes alone. Fonts, colours and exact sizes stay out, since those are the reader's.
//!
//! Only a selector naming an element by itself is read (`p`, `.note`, `p.note`, `#id`, `p#id`).
//! What it declares goes before what the element's own `style` does ([`declared`]), so one reader
//! takes both (`markdown::from_html`). A size or a margin says nothing by itself, so it is held
//! against what most of the book has ([`usual`]).

use std::collections::HashMap;
use std::rc::Rc;

use accent_drawio::html::{Tag, attributes};

use crate::markdown::from_html::{Element, Node, Page, Usual, attr, find_ignoring_case, is_block};

/// How much CSS is read of one book, and how many sheets of one page.
pub(super) const MAX_CSS: usize = 4 << 20;
const MAX_SHEETS: usize = 64;

/// The properties read of a sheet.
const READ: &str = "font-size font-style font-variant font-variant-caps font-weight \
                    margin margin-bottom margin-top text-align text-transform";

/// A stylesheet: what each selector declares last of each property, `name:value;`, and its place
/// in the sheet.
#[derive(Default)]
pub(super) struct Sheet(HashMap<String, HashMap<&'static str, (usize, String)>>);

impl Sheet {
    pub(super) fn read(css: &str) -> Sheet {
        let mut sheet = Sheet::default();
        let css: String = (css.split("/*").enumerate())
            .map(|(i, part)| match i {
                0 => part,
                _ => part.split_once("*/").map_or("", |(_, after)| after),
            })
            .collect();
        let (mut rest, mut place) = (css.as_str(), 0);
        while let Some(at) = rest.find(['{', ';']) {
            let (head, block) = (rest[..at].trim(), &rest[at..]);
            let end = block_end(block);
            rest = &block[end..];
            // An at-rule is for some screens or fonts alone, or names another sheet.
            if block.starts_with(';') || head.starts_with('@') {
                continue;
            }
            let declared = block[1..end].trim_end_matches('}').split(';');
            let declared: Vec<_> = declared.filter_map(kept).collect();
            for selector in head.split(',').filter_map(|s| simple(s.trim())) {
                let own = sheet.0.entry(selector).or_default();
                for (name, declaration) in &declared {
                    own.insert(*name, (place, declaration.clone()));
                    place += 1;
                }
            }
        }
        sheet
    }
}

/// How long the block or the lone `;` is that `css` starts with, a block in it included.
fn block_end(css: &str) -> usize {
    let mut depth = 0;
    let end = css.char_indices().find(|(_, c)| {
        depth += i32::from(*c == '{') - i32::from(*c == '}');
        depth <= 0
    });
    end.map_or(css.len(), |(i, _)| i + 1)
}

/// The property of `declaration` and the whole of it without its `!important`, where it is read.
fn kept(declaration: &str) -> Option<(&'static str, String)> {
    let (name, value) = declaration.split_once(':')?;
    let name = name.trim().to_ascii_lowercase();
    let name = READ.split(' ').find(|read| *read == name)?;
    let value = value.split('!').next().unwrap_or_default().trim();
    (value.len() <= 64).then(|| (name, format!("{name}:{value};")))
}

/// `selector` as a key of a [`Sheet`], its element lowercased, where it is one of those read.
fn simple(selector: &str) -> Option<String> {
    let at = selector.find(['.', '#']).unwrap_or(selector.len());
    let (element, name) = selector.split_at(at);
    let word = |s: &str| (s.chars()).all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    let plain = word(element) && word(name.get(1..).unwrap_or_default());
    plain.then(|| element.to_ascii_lowercase() + name)
}

/// The stylesheets of `page` in the order it names them, one it links to by its address `link`'s.
pub(super) fn sheets(
    page: &str,
    mut link: impl FnMut(&str) -> Option<Rc<Sheet>>,
) -> Vec<Rc<Sheet>> {
    let mut rest = &page[..find_ignoring_case(page, "<body").unwrap_or(page.len())];
    let mut out = Vec::new();
    while out.len() < MAX_SHEETS
        && let Some(at) = rest.find('<')
    {
        rest = &rest[at..];
        let Some((tag, after)) = Tag::read(rest) else {
            rest = &rest[1..];
            continue;
        };
        rest = after;
        let attrs = attributes(tag.attrs);
        match (tag.name.as_str(), attr(&attrs, "rel")) {
            ("style", _) if !tag.close => {
                let css = after.split("</").next().unwrap_or_default();
                out.push(Rc::new(Sheet::read(css)));
            }
            ("link", Some("stylesheet")) => {
                out.extend(attr(&attrs, "href").and_then(&mut link));
            }
            _ => {}
        }
    }
    out
}

/// What `sheets`, in the order their page names them, declare of the element `name` with `attrs`
/// and then what its own `style` does, so that the last of a property holds as the cascade has it.
pub(super) fn declared(sheets: &[Rc<Sheet>], name: &str, attrs: &[(String, String)]) -> String {
    let classes = attr(attrs, "class").unwrap_or_default().split_whitespace();
    let id = attr(attrs, "id").map(|id| (2, format!("#{id}")));
    let mut keys = vec![((0, true), name.to_string())];
    for (weight, key) in classes.map(|c| (1, format!(".{c}"))).chain(id) {
        keys.push(((weight, true), format!("{name}{key}")));
        keys.push(((weight, false), key));
    }
    let mut found = Vec::new();
    for (weight, key) in &keys {
        for (i, sheet) in sheets.iter().enumerate() {
            let own = sheet.0.get(key).into_iter().flat_map(HashMap::values);
            found.extend(own.map(|(place, css)| ((*weight, i, *place), css.as_str())));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    let own = attr(attrs, "style").unwrap_or_default();
    found.into_iter().map(|(_, css)| css).chain([own]).collect()
}

/// How most of the text of a book's `pages` is set, its titles, lists, quotes and tables aside. A
/// paragraph nothing is declared of has an em of room.
pub(super) fn usual(pages: &[Page]) -> Usual {
    let tenths = |ems: f32| (ems * 10.0).round() as i32;
    fn count(e: &Element, room: f32, found: &mut impl FnMut(f32, f32, usize)) {
        if ("h1 h2 h3 h4 h5 h6 ul ol dl blockquote table pre".split(' ')).any(|n| n == e.name) {
            return;
        }
        let room = match is_block(&e.name) {
            true => e.look.room.0.max(e.look.room.1),
            false => room,
        };
        for node in &e.children {
            match node {
                Node::Text(text) => found(e.look.size, room, text.trim().len()),
                Node::Element(child) => count(child, room, found),
                _ => {}
            }
        }
    }
    let mut found: HashMap<(i32, i32), usize> = HashMap::new();
    for Page(root) in pages {
        count(root, 0.0, &mut |size, room, letters| {
            *found.entry((tenths(size), tenths(room))).or_default() += letters;
        });
    }
    let most = (found.into_iter().filter(|(_, n)| *n > 0)).max_by_key(|(key, n)| (*n, *key));
    let ((size, room), _) = most.unwrap_or(((10, 10), 0));
    Usual {
        size: size as f32 / 10.0,
        room: room as f32 / 10.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(css: &[&str], name: &str, attrs: &[(&str, &str)]) -> String {
        let sheets: Vec<Rc<Sheet>> = css.iter().map(|c| Rc::new(Sheet::read(c))).collect();
        let own = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        declared(&sheets, name, &attrs.iter().map(own).collect::<Vec<_>>())
    }

    /// The more specific selector comes last and then the later one, and an element's own style
    /// after both; a selector of more than one element and an at-rule are passed over.
    #[test]
    fn a_sheet_is_applied_in_the_order_of_the_cascade() {
        let css = "/* a { */ @import 'x.css'; @media print { p { text-align: right } }\n\
                   P.lead, .lead { TEXT-ALIGN: center !important; color: red }\n\
                   p { text-align: left; margin: 0 } .lead { text-align: right }\n\
                   div p, p > i, p:first-child, * { font-style: italic }";
        assert_eq!(style(&[css], "p", &[]), "text-align:left;margin:0;");
        assert_eq!(
            style(
                &["p { margin: 1em; margin: 0 } p { margin: 2em }"],
                "p",
                &[]
            ),
            "margin:2em;"
        );
        assert_eq!(
            style(
                &[css],
                "p",
                &[("class", "x lead"), ("style", "margin: 1em")]
            ),
            "text-align:left;margin:0;text-align:right;text-align:center;margin: 1em"
        );
        let sheets = ["#a { margin: 2em } .b { margin: 1em }", ".b { margin: 3em"];
        assert_eq!(
            style(&sheets, "i", &[("id", "a"), ("class", "b")]),
            "margin:1em;margin:3em;margin:2em;"
        );
    }

    #[test]
    fn a_page_s_sheets_are_those_it_links_and_holds() {
        let page = "<head><link rel='stylesheet' href='a.css'/><link rel='icon' href='b.png'/>\
                    <style>i { margin: 0 }</STYLE></head><body><link rel='stylesheet' href='c'/>";
        let linked = |href: &str| Some(Rc::new(Sheet::read(&format!("i {{ margin: {href} }}"))));
        assert_eq!(
            declared(&sheets(page, linked), "i", &[]),
            "margin:a.css;margin:0;"
        );
    }
}
