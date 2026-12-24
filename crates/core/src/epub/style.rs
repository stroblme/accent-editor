//! What of an ebook's styling carries meaning, read from the stylesheets its chapters link and
//! hold: italic, bold, small capitals, capitals, centred and right-aligned paragraphs, smaller
//! text, the room that sets a scene off and the indent that sets a poem's lines or a letter in. A
//! book exported from a page layout says all of these in classes alone. Fonts, colours and exact
//! sizes stay out, since those are the reader's.
//!
//! A selector names an element (`p`, `.note`, `p.note`, `#id`, `p#id`), by itself or inside others
//! (`div.poem p`, `.poem > p`), and any other is passed over. What it declares goes before what
//! the element's own `style` does ([`declared`]), so one reader takes both
//! (`markdown::from_html`). A size or a margin says nothing by itself, so it is held against what
//! most of the book has ([`usual`]).

use std::collections::HashMap;
use std::rc::Rc;

use accent_drawio::html::{Tag, attributes};

use crate::markdown::from_html::{Element, Node, Page, Usual, attr, find_ignoring_case, is_block};

/// How much CSS is read of one book, and how many sheets of one page.
pub(super) const MAX_CSS: usize = 4 << 20;
const MAX_SHEETS: usize = 64;

/// How many selectors that end in the same element are read, of a sheet and of a page's together,
/// and how many elements one may name before its last.
const MAX_RULES: usize = 256;
const MAX_ABOVE: usize = 8;

/// The properties read of a sheet.
const READ: &str = "font-size font-style font-variant font-variant-caps font-weight \
                    margin margin-bottom margin-left margin-top padding padding-left \
                    text-align text-indent text-transform";

/// A stylesheet: its rules under the last element their selectors name.
#[derive(Default)]
pub(super) struct Sheet(HashMap<String, Vec<Rule>>);

/// What a selector declares.
#[derive(Default)]
struct Rule {
    /// The elements it names before its last, outermost first, and whether the next one it names
    /// is a child of each.
    above: Vec<(String, bool)>,
    /// How many ids, classes and elements it names, which is how specific it is.
    weight: [usize; 3],
    /// What it declares last of each property, `name:value;`, and its place in the sheet.
    declared: HashMap<&'static str, (usize, String)>,
}

impl Rule {
    /// The rule of `selector`, of nothing yet, and the last element it names, where it is one of
    /// those read.
    fn read(selector: &str) -> Option<(String, Rule)> {
        let mut named: Vec<(String, bool)> = Vec::new();
        for word in selector.replace('>', " > ").split_whitespace() {
            match word {
                ">" => named.last_mut()?.1 = true,
                _ => named.push((simple(word)?, false)),
            }
        }
        let mut weight = [0; 3];
        for (name, _) in &named {
            weight[0] += usize::from(name.contains('#'));
            weight[1] += usize::from(name.contains('.'));
            weight[2] += usize::from(!name.starts_with(['#', '.']));
        }
        let (last, _) = named.pop().filter(|(_, parent)| !parent)?;
        let rule = Rule {
            above: named,
            weight,
            ..Rule::default()
        };
        (rule.above.len() <= MAX_ABOVE).then_some((last, rule))
    }

    /// Whether an element inside those `open`, the page's `<body>` first, is in the ones the
    /// selector names before it.
    fn holds(&self, open: &[Element]) -> bool {
        // Bit `n` where the first `n` named are met, in any of the elements so far, and with the
        // last of them in the last of those.
        let (mut any, mut last) = (1_u32, 0_u32);
        let met = |n: usize, any: u32, last: u32| {
            let child = n > 0 && self.above[n - 1].1;
            (if child { last } else { any }) >> n & 1 == 1
        };
        for e in open {
            let named = self.above.iter().enumerate();
            last = named
                .filter(|(n, (name, _))| met(*n, any, last) && names(name, e))
                .fold(0, |bits, (n, _)| bits | 2 << n);
            any |= last;
        }
        met(self.above.len(), any, last)
    }
}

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
            for (last, rule) in head.split(',').filter_map(Rule::read) {
                let rules = sheet.0.entry(last).or_default();
                let at = rules.iter().position(|r| r.above == rule.above);
                if at.is_none() && rules.len() >= MAX_RULES && !rule.above.is_empty() {
                    continue;
                }
                let at = at.unwrap_or_else(|| {
                    rules.push(rule);
                    rules.len() - 1
                });
                for (name, declaration) in &declared {
                    let own = &mut rules[at].declared;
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

/// The one element `selector` names as a key of a [`Sheet`], its name lowercased, where it is
/// written as one of those read.
fn simple(selector: &str) -> Option<String> {
    let at = selector.find(['.', '#']).unwrap_or(selector.len());
    let (element, name) = selector.split_at(at);
    let word = |s: &str| (s.chars()).all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    let plain = word(element) && word(name.get(1..).unwrap_or_default());
    plain.then(|| element.to_ascii_lowercase() + name)
}

/// Whether `selector`, a [`simple`] one, names the element `e`, the root being the page's `<body>`.
fn names(selector: &str, e: &Element) -> bool {
    let at = selector.find(['.', '#']).unwrap_or(selector.len());
    let (element, name) = selector.split_at(at);
    let own = if e.name.is_empty() { "body" } else { &e.name };
    let named = match name.split_at_checked(1) {
        Some((".", class)) => (attr(&e.attrs, "class")
            .unwrap_or_default()
            .split_whitespace())
        .any(|c| c == class),
        Some((_, id)) => attr(&e.attrs, "id") == Some(id),
        None => true,
    };
    named && (element.is_empty() || element == own)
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
/// inside those `open`, and then what its own `style` does, so that the last of a property holds
/// as the cascade has it.
pub(super) fn declared(
    sheets: &[Rc<Sheet>],
    name: &str,
    attrs: &[(String, String)],
    open: &[Element],
) -> String {
    let classes = attr(attrs, "class").unwrap_or_default().split_whitespace();
    let id = attr(attrs, "id").map(|id| format!("#{id}"));
    let mut keys = vec![name.to_string()];
    for key in classes.map(|c| format!(".{c}")).chain(id) {
        keys.push(format!("{name}{key}"));
        keys.push(key);
    }
    let mut found = Vec::new();
    for key in &keys {
        let rules = (sheets.iter().enumerate())
            .flat_map(|(i, sheet)| sheet.0.get(key).into_iter().flatten().map(move |r| (i, r)));
        for (i, rule) in rules.take(MAX_RULES).filter(|(_, rule)| rule.holds(open)) {
            let own = rule.declared.values();
            found.extend(own.map(|(place, css)| ((rule.weight, i, *place), css.as_str())));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    let own = attr(attrs, "style").unwrap_or_default();
    found.into_iter().map(|(_, css)| css).chain([own]).collect()
}

/// How most of the text of a book's `pages` is set, its titles, lists, quotes and tables aside. A
/// paragraph nothing is declared of has an em of room.
pub(super) fn usual(pages: &[Page]) -> Usual {
    type Room = (f32, f32);
    fn count(e: &Element, room: Room, left: f32, found: &mut impl FnMut([f32; 5], usize)) {
        if ("h1 h2 h3 h4 h5 h6 ul ol dl blockquote table pre".split(' ')).any(|n| n == e.name) {
            return;
        }
        let (room, left) = match is_block(&e.name) || e.holds_block {
            true => (e.look.room, left + e.look.left),
            false => (room, left),
        };
        for node in &e.children {
            match node {
                Node::Text(text) => {
                    let (most, least) = (room.0.max(room.1), room.0.min(room.1));
                    let look = [e.look.size, most, least, left, e.look.first];
                    found(look, text.trim().len());
                }
                Node::Element(child) => count(child, room, left, found),
                _ => {}
            }
        }
    }
    let mut found: HashMap<[i32; 5], usize> = HashMap::new();
    for Page(root) in pages {
        count(root, (0.0, 0.0), 0.0, &mut |look, letters| {
            let tenths = look.map(|ems| (ems * 10.0).round() as i32);
            *found.entry(tenths).or_default() += letters;
        });
    }
    let most = (found.into_iter().filter(|(_, n)| *n > 0)).max_by_key(|(key, n)| (*n, *key));
    let [size, room, least, left, first] = most.map_or([10, 10, 10, 0, 0], |(key, _)| key);
    Usual {
        size: size as f32 / 10.0,
        room: room as f32 / 10.0,
        least: least as f32 / 10.0,
        left: left as f32 / 10.0,
        first: first as f32 / 10.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(css: &[&str], name: &str, attrs: &[(&str, &str)]) -> String {
        under(css, &[], name, attrs)
    }

    /// What `css` declares of an element in those of `open`, each a name and a class.
    fn under(css: &[&str], open: &[(&str, &str)], name: &str, attrs: &[(&str, &str)]) -> String {
        let sheets: Vec<Rc<Sheet>> = css.iter().map(|c| Rc::new(Sheet::read(c))).collect();
        let own = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        let open = [("", "")].iter().chain(open);
        let open: Vec<Element> = (open.map(|(name, class)| Element {
            name: name.to_string(),
            attrs: vec![("class".to_string(), class.to_string())],
            ..Element::default()
        }))
        .collect();
        declared(
            &sheets,
            name,
            &attrs.iter().map(own).collect::<Vec<_>>(),
            &open,
        )
    }

    /// The more specific selector comes last and then the later one, and an element's own style
    /// after both; a sibling's or a pseudo-class's selector and an at-rule are passed over.
    #[test]
    fn a_sheet_is_applied_in_the_order_of_the_cascade() {
        let css = "/* a { */ @import 'x.css'; @media print { p { text-align: right } }\n\
                   P.lead, .lead { TEXT-ALIGN: center !important; color: red }\n\
                   p { text-align: left; margin: 0 } .lead { text-align: right }\n\
                   p + p, p:first-child, * { font-style: italic }";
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

    /// A selector of several elements names the last, in any of the others or, after a `>`, in the
    /// one right around it, and all it names count for how specific it is.
    #[test]
    fn a_selector_of_several_elements_holds_inside_them() {
        let css = "div.poem p { margin: 1em } p { margin: 0 } p.i2 { margin: 2em }\n\
                   body > div > p.i2 { margin: 3em } section > div p { text-indent: 1em }\n\
                   .poem > p { text-indent: 0 } div.poem + p { margin: 9em }";
        let of = |open: &[(&str, &str)], class| under(&[css], open, "p", &[("class", class)]);
        assert_eq!(of(&[], "i2"), "margin:0;margin:2em;");
        assert_eq!(
            of(&[("div", "poem")], "i2"),
            "margin:0;margin:2em;text-indent:0;margin:1em;margin:3em;"
        );
        // The nearest `div` is no section's child, and a further one is.
        let deep = [("section", ""), ("div", "poem"), ("div", ""), ("i", "")];
        assert_eq!(of(&deep, ""), "margin:0;text-indent:1em;margin:1em;");
        assert_eq!(
            of(&[("section", ""), ("i", ""), ("div", "")], ""),
            "margin:0;"
        );
    }

    #[test]
    fn a_page_s_sheets_are_those_it_links_and_holds() {
        let page = "<head><link rel='stylesheet' href='a.css'/><link rel='icon' href='b.png'/>\
                    <style>i { margin: 0 }</STYLE></head><body><link rel='stylesheet' href='c'/>";
        let linked = |href: &str| Some(Rc::new(Sheet::read(&format!("i {{ margin: {href} }}"))));
        assert_eq!(
            declared(&sheets(page, linked), "i", &[], &[]),
            "margin:a.css;margin:0;"
        );
    }
}
