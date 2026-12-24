//! Clipboard HTML as the Markdown a note is written in: what `Ctrl+V` and a drop put into a
//! markdown note when another application offers formatted text (DESIGN.md, Editing).
//!
//! The HTML is read with the tolerant tag reader labels use (`accent_drawio::html`) into a small
//! tree, which is written block by block in a note's [`Syntax`], Markdown here and org in
//! `crate::org::from_html`: headings, paragraphs, lists, quotes, code blocks, tables and rules,
//! with emphasis, strikethrough, code, links and pictures inline. What Markdown has no syntax for
//! is kept as the raw HTML a note may hold (`<u>`, `<sub>`, `<sup>`) or left out (colours, fonts,
//! sizes). Text is escaped only where it would read as markup.

use accent_drawio::Marks;
use accent_drawio::html::{Tag, attributes, html_char};
use std::collections::HashMap;

use super::from_mathml::formula;
use write::{Markdown, Writer, join};

mod write;

pub use write::link_destination;
pub(crate) use write::{Syntax, after_markup, escape, escape_pipes, heading, holds_math};

/// The Markdown `html` reads as, or `None` where it carries no formatting worth keeping (see
/// [`formatted`]), so the paste takes the clipboard's plain text instead.
pub fn from_html(html: &str) -> Option<String> {
    convert::<Markdown>(html)
}

/// What `html` reads as in the syntax `S`, or `None` where it carries no formatting worth keeping
/// (see [`formatted`]).
pub(crate) fn convert<S: Syntax>(html: &str) -> Option<String> {
    let root = parse(copied(html), None);
    if !carries_formatting(&root) {
        return None;
    }
    let mut writer = Writer::<S>::default();
    let out = join(&writer.blocks(&root.children, &root), false);
    // A link alone that shows its own address, as a browser's Copy Link copies one, is that
    // address, which the plain text is.
    (!out.is_empty() && writer.address.as_ref() != Some(&out)).then_some(out)
}

/// An ebook's page, read once and written once a pass (`epub::note`).
pub(crate) struct Page(pub(crate) Element);

/// Where a page's ids lead.
#[derive(Default)]
pub(crate) struct Anchors {
    /// How many headings the page has.
    pub headings: usize,
    /// The heading each id is on or stands under, the page's first for one before them all.
    pub at: HashMap<String, usize>,
}

/// What a page asks the book it is in.
pub(crate) struct Book<'a> {
    /// The destination of a link or a picture at a relative address; `None` keeps the link's
    /// text or the picture's description.
    pub resolve: &'a dyn Fn(&str) -> Option<String>,
    /// The picture a drawing (`<svg>`) is kept as and what describes it.
    pub drawing: &'a dyn Fn(&str) -> Option<(String, String)>,
    /// What text in this book usually looks like, for a page that carries what of its styling
    /// Markdown has no syntax for as HTML; `None` keeps the italic, the bold and the capitals.
    pub usual: Option<Usual>,
}

/// The size most of a book's text has, the room most of its paragraphs keep on the side with more
/// of it and at `least`, how far in they stand and how much further their first line does, in ems
/// of a page's text.
#[derive(Clone, Copy)]
pub(crate) struct Usual {
    pub size: f32,
    pub room: f32,
    pub least: f32,
    pub left: f32,
    pub first: f32,
}

/// What an ebook's stylesheets and an element's own `style` declare of it, by its name, its
/// attributes and the elements it is in, the page's root first.
pub(crate) type Styles<'a> = &'a dyn Fn(&str, &[(String, String)], &[Element]) -> String;

impl Page {
    pub(crate) fn read(html: &str, styles: Styles) -> Page {
        Page(parse(copied(html), Some(styles)))
    }

    /// The page as Markdown, and where its ids lead. Unlike a paste it is written whatever
    /// formatting it carries.
    pub(crate) fn write(&self, book: &Book) -> (String, Anchors) {
        let mut writer = Writer::<Markdown> {
            book: Some(book),
            math: holds_math(&self.0),
            // A page's first paragraph is off from the page before, where no title leads it.
            room: Some(f32::INFINITY),
            ..Writer::default()
        };
        let out = join(&writer.blocks(&self.0.children, &self.0), false);
        writer.place();
        (out, writer.anchors)
    }

    /// Make the page's first text its heading, of `level`, where it is a paragraph saying what
    /// the table of contents calls the page, whatever its case, spaces and punctuation.
    pub(crate) fn title(&mut self, level: usize, label: &str) -> bool {
        /// The first block of `e` with text in it, and that text.
        fn first(e: &mut Element) -> Option<(&mut Element, String)> {
            if !e.holds_block {
                let mut text = String::new();
                raw_text(e, &mut text);
                return (!text.trim().is_empty()).then_some((e, text));
            }
            e.children.iter_mut().find_map(|node| match node {
                Node::Element(child) => first(child),
                _ => None,
            })
        }
        let folded = |s: &str| -> String {
            (s.chars().filter(|c| c.is_alphanumeric()))
                .flat_map(char::to_lowercase)
                .collect()
        };
        let label = folded(label);
        match first(&mut self.0) {
            Some((e, text))
                if matches!(e.name.as_str(), "p" | "div")
                    && !label.is_empty()
                    && folded(&text) == label =>
            {
                e.name = format!("h{level}");
                // As a heading's own look is, so no part of it is marked bold in it.
                e.look.bold = true;
                true
            }
            _ => false,
        }
    }
}

/// The part of clipboard HTML that holds what was copied, without the document around it, where
/// it carries formatting: a heading, a list, a quote, code, a table, a rule, a link or a picture,
/// or text styled bold, italic, struck, underlined, sub- or superscript, by tag or inline style.
/// `None` for text alone, and for code copied from an editor, all of whose text keeps its
/// whitespace (`<pre>`, `white-space: pre`): its plain text is the better paste.
pub fn formatted(html: &str) -> Option<&str> {
    let body = copied(html);
    carries_formatting(&parse(body, None)).then_some(body)
}

/// How text looks, as far as Markdown can say it, and whether its whitespace is kept.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Look {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    sub: bool,
    pub(crate) sup: bool,
    pre: bool,
    /// An ebook's alone ([`Look::styled`]): capitals, small ones, how large it is, the room above
    /// and below it, how far in it stands from what it is in and how much further its paragraph's
    /// first line does, in ems of the page's text, and which side its paragraph is aligned to,
    /// where that is not the left.
    caps: bool,
    small_caps: bool,
    pub(crate) size: f32,
    pub(crate) room: (f32, f32),
    pub(crate) left: f32,
    pub(crate) first: f32,
    align: Option<&'static str>,
}

impl Look {
    /// Which of [`Syntax::MARKS`] this look has where `base` does not: a heading is bold already,
    /// and a link underlined. Small text is under nine tenths of the `usual` size.
    fn marks(self, base: Look, usual: Option<Usual>) -> [bool; 8] {
        let mark = |on: bool, had: bool| on && !had;
        let small = |look: Look| {
            usual.is_some_and(|usual| look.size < 0.9 * usual.size && !look.sub && !look.sup)
        };
        [
            mark(usual.is_some() && self.small_caps, base.small_caps),
            mark(small(self), small(base)),
            mark(self.underline, base.underline),
            mark(self.sup, base.sup),
            mark(self.sub, base.sub),
            mark(self.strike, base.strike),
            mark(self.bold, base.bold),
            mark(self.italic, base.italic),
        ]
    }

    /// The look inside `tag`, an element of `parent`'s: its tag and inline style, a style
    /// winning over the tag as in a browser.
    fn of(tag: &Tag, attrs: &[(String, String)], parent: Look) -> Look {
        let mut marks = Marks {
            bold: parent.bold,
            italic: parent.italic,
            underline: parent.underline,
            ..Marks::default()
        };
        tag.apply(&mut marks);
        let mut look = Look {
            bold: marks.bold,
            italic: marks.italic,
            underline: marks.underline,
            ..parent
        };
        match tag.name.as_str() {
            "s" | "strike" | "del" => look.strike = true,
            "sub" => look.sub = true,
            "sup" => look.sup = true,
            "pre" => look.pre = true,
            _ => {}
        }
        for declaration in attr(attrs, "style").unwrap_or_default().split(';') {
            let Some((property, value)) = declaration.split_once(':') else {
                continue;
            };
            let value = value.trim().to_ascii_lowercase();
            match property.trim().to_ascii_lowercase().as_str() {
                "text-decoration" | "text-decoration-line" => {
                    look.strike |= value.contains("line-through");
                }
                "vertical-align" if value == "sub" => look.sub = true,
                "vertical-align" if value == "super" => look.sup = true,
                // Google Docs sets `pre` and then `pre-wrap` on every run of text: the last wins.
                "white-space" => look.pre = value == "pre",
                _ => {}
            }
        }
        look
    }

    /// This look of an ebook's element `name` as `style` sets it, all that is declared of it. A
    /// paste keeps to its tags and its own marks.
    fn styled(mut self, name: &str, style: &str, parent: Look) -> Look {
        let mut marks = Marks {
            bold: self.bold,
            italic: self.italic,
            ..Marks::default()
        };
        marks.style(style);
        (self.bold, self.italic) = (marks.bold, marks.italic);
        if name == "small" {
            self.size = 0.8 * parent.size;
        }
        let declared: Vec<(&str, String)> = (style.split(';'))
            .filter_map(|d| d.split_once(':'))
            .map(|(name, value)| (name.trim(), value.trim().to_ascii_lowercase()))
            .collect();
        for (name, value) in &declared {
            match (*name, value.as_str()) {
                ("font-variant" | "font-variant-caps", v) => {
                    self.small_caps = v.contains("small-caps");
                }
                ("text-transform", v) => self.caps = v == "uppercase",
                ("text-align", "center") => self.align = Some("center"),
                ("text-align", "right" | "end") => self.align = Some("right"),
                ("text-align", _) => self.align = None,
                ("font-size", "small" | "smaller") => self.size = 0.8 * parent.size,
                ("font-size", v) => self.size = length(v, parent.size).unwrap_or(self.size),
                _ => {}
            }
        }
        // In ems of the element's own size, so after it.
        let usual = if name == "p" { self.size } else { 0.0 };
        self.room = (usual, usual);
        let (mut margin, mut padding) = (0.0, 0.0);
        for (name, value) in &declared {
            let sides: Vec<&str> = value.split_whitespace().collect();
            // The left one of four sides, of two or of one.
            let left = || {
                let value = sides.get(3).or(sides.get(1)).or(sides.first())?;
                match value.strip_suffix('%') {
                    Some(share) => Some(share.parse::<f32>().ok()? / 100.0 * COLUMN),
                    None => length(value, self.size),
                }
            };
            match *name {
                "margin" | "margin-left" => margin = left().unwrap_or(0.0),
                "padding" | "padding-left" => padding = left().unwrap_or(0.0),
                "text-indent" => self.first = left().unwrap_or(self.first),
                _ => {}
            }
            let side = |i: usize| length(sides.get(i)?, self.size);
            let (above, below) = match *name {
                "margin" => (side(0), side(2).or(side(0))),
                "margin-top" => (side(0), None),
                "margin-bottom" => (None, side(0)),
                _ => continue,
            };
            self.room = (above.unwrap_or(self.room.0), below.unwrap_or(self.room.1));
        }
        self.left = margin + padding;
        self
    }
}

/// How wide a page's text is taken to be where an indent is a share of it, in ems.
const COLUMN: f32 = 30.0;

/// A CSS length in ems of the page's text, one in ems of its own being `em` large each. A share
/// is one of them, as a font's size has it.
fn length(value: &str, em: f32) -> Option<f32> {
    let unit = value.trim_start_matches(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    let n: f32 = value[..value.len() - unit.len()].parse().ok()?;
    Some(match unit {
        "em" => n * em,
        "%" => n / 100.0 * em,
        "rem" => n,
        "px" => n / 16.0,
        "pt" => n / 12.0,
        "" if n == 0.0 => 0.0,
        _ => return None,
    })
}

/// An element read off the HTML, with the look of the text inside it.
#[derive(Default)]
pub(crate) struct Element {
    /// Lowercased; empty for the root.
    pub(crate) name: String,
    pub(crate) attrs: Vec<(String, String)>,
    pub(crate) look: Look,
    /// Whether a block element is among its descendants.
    pub(crate) holds_block: bool,
    pub(crate) children: Vec<Node>,
}

pub(crate) enum Node {
    /// Text with its character references decoded and its whitespace as written.
    Text(String),
    Element(Element),
    /// A formula in an ebook's page, its TeX and whether it is a display.
    Formula(String, bool),
    /// A drawing in an ebook's page, its `<svg>` as written.
    Drawing(String),
    /// The mark of an ebook's footnote, and a footnote, by its number (`epub::footnotes`).
    Mark(usize),
    Note(usize, Element),
}

/// How deep elements may nest, which the walks over them recurse to: one deeper is read as if it
/// were not there, its text kept.
const MAX_DEPTH: usize = 200;

/// How deep lists and quotes are written in each other, each making every line in it longer: one
/// deeper is its content alone.
const MAX_NESTED: usize = 32;

/// The empty cells a table is given to keep its columns in line, at most.
const MAX_CELLS: usize = 1 << 20;

/// The tags without an end that are looked for, each to the end of the page: past them a `<` is
/// text.
const UNFINISHED: usize = 32;

/// The elements whose content is never text: skipped whole.
const SKIPPED: [&str; 9] = [
    "head", "title", "style", "script", "template", "noscript", "svg", "math", "iframe",
];

/// The elements that have no end tag.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// The elements that start a block of their own.
pub(crate) fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "blockquote"
            | "pre"
            | "table"
            | "caption"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "hr"
            | "section"
            | "article"
            | "main"
            | "header"
            | "footer"
            | "nav"
            | "aside"
            | "figure"
            | "figcaption"
            | "address"
            | "details"
            | "summary"
            | "center"
            | "form"
            | "fieldset"
            | "body"
            | "html"
    )
}

/// The value of attribute `name`.
pub(crate) fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    accent_drawio::model::attr(attrs, name)
}

/// The part of clipboard HTML that holds what was copied: between the `StartFragment` and
/// `EndFragment` comments Windows' clipboard format marks it with, else inside `<body>`, else all
/// of it. A document's doctype, head and title stay out, which a label would read as text.
fn copied(html: &str) -> &str {
    let (start, end) = ("<!--StartFragment-->", "<!--EndFragment-->");
    if let (Some(from), Some(to)) = (html.find(start), html.find(end))
        && from < to
    {
        return &html[from + start.len()..to];
    }
    let Some(open) = find_ignoring_case(html, "<body") else {
        return html;
    };
    let from = html[open..]
        .find('>')
        .map_or(html.len(), |end| open + end + 1);
    let to = find_ignoring_case(&html[from..], "</body").map_or(html.len(), |end| from + end);
    &html[from..to]
}

/// Where `needle`, ASCII, is in `s`, letters matching in either case.
pub(crate) fn find_ignoring_case(s: &str, needle: &str) -> Option<usize> {
    (s.as_bytes().windows(needle.len())).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The tag `s` starts with and the text after it, `tries` counting those without an end down
/// ([`UNFINISHED`]).
fn read_tag<'a>(s: &'a str, tries: &mut usize) -> Option<(Tag<'a>, &'a str)> {
    let opens =
        |s: &str| (s.trim_start_matches(['<', '/'])).starts_with(|c: char| c.is_ascii_alphabetic());
    if *tries == 0 || !s.starts_with('<') || !opens(&s[..s.floor_char_boundary(3)]) {
        return None;
    }
    let tag = Tag::read(s);
    *tries -= usize::from(tag.is_none());
    tag
}

/// Read `tag` by its local name, as XHTML may write one with a prefix (`<svg:svg>`).
fn unprefixed(tag: &mut Tag) {
    if let Some(name) = tag.attrs.strip_prefix(':') {
        let end = name.find(|c: char| !c.is_ascii_alphanumeric());
        let (name, attrs) = name.split_at(end.unwrap_or(name.len()));
        (tag.name, tag.attrs) = (name.to_ascii_lowercase(), attrs);
    }
}

/// Where the drawing ends that `rest` starts with, past its own end tag.
fn drawing_end(rest: &str) -> Option<usize> {
    let (mut depth, mut at, mut tries) = (0, 0, UNFINISHED);
    loop {
        at += rest[at..].find('<')?;
        let Some((mut tag, after)) = read_tag(&rest[at..], &mut tries) else {
            at += 1;
            continue;
        };
        at = rest.len() - after.len();
        unprefixed(&mut tag);
        if tag.name == "svg" {
            match (tag.close, tag.attrs.trim_end().ends_with('/')) {
                (true, _) => depth -= 1,
                (false, false) => depth += 1,
                (false, true) => {}
            }
            if depth <= 0 {
                return Some(at);
            }
        }
    }
}

/// The HTML as a tree under a nameless root. Comments, declarations and the skipped elements go;
/// an end tag closes the nearest element of its name and all inside it, and one matching none is
/// ignored, as a browser does; a list item, a cell or a row closes the one still open before it.
/// An ebook's page, read with its `styles`, may have prefixed names, its formulas are read, and
/// its drawings are kept as they are written.
fn parse(html: &str, styles: Option<Styles>) -> Element {
    let ebook = styles.is_some();
    let mut stack = vec![Element::default()];
    stack[0].look.size = 1.0;
    let mut rest = html;
    let mut drawings = ebook;
    let mut tries = UNFINISHED;
    while let Some((c, len)) = html_char(rest) {
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
        } else if let Some((mut tag, after)) = read_tag(rest, &mut tries) {
            if ebook {
                unprefixed(&mut tag);
            }
            let name = tag.name.as_str();
            if drawings && name == "svg" && !tag.close {
                if let Some(end) = drawing_end(rest) {
                    let drawing = Node::Drawing(rest[..end].to_string());
                    let open = stack.last_mut().expect("the root stays");
                    open.children.push(drawing);
                    rest = &rest[end..];
                    continue;
                }
                // One without an end leaves none after it with one.
                drawings = false;
            }
            rest = after;
            if tag.close {
                if let Some(at) = stack.iter().rposition(|e| e.name == name)
                    && at > 0
                {
                    close(&mut stack, at);
                }
            } else if SKIPPED.contains(&name)
                && !(ebook && matches!(name, "svg" | "math"))
                && !tag.attrs.trim_end().ends_with('/')
            {
                // Left to be read as an end tag that matches nothing.
                let end = find_ignoring_case(rest, &format!("</{name}"));
                rest = &rest[end.unwrap_or(rest.len())..];
            } else if stack.len() <= MAX_DEPTH {
                let (item, scope): (&[&str], &[&str]) = match name {
                    "li" => (&["li"], &["ul", "ol"]),
                    "dt" | "dd" => (&["dt", "dd"], &["dl"]),
                    "td" | "th" => (&["td", "th"], &["tr", "table"]),
                    "tr" => (&["tr"], &["table", "thead", "tbody", "tfoot"]),
                    "p" => (&["p"], &["div", "li", "td", "th", "blockquote", "table"]),
                    _ => (&[], &[]),
                };
                let open = stack.iter().rposition(|e| {
                    item.contains(&e.name.as_str()) || scope.contains(&e.name.as_str())
                });
                if let Some(at) =
                    open.filter(|&at| at > 0 && item.contains(&stack[at].name.as_str()))
                {
                    close(&mut stack, at);
                }
                let mut attrs = attributes(tag.attrs);
                attrs.iter_mut().for_each(|(_, value)| value.retain(kept));
                let parent = stack.last().map_or(Look::default(), |e| e.look);
                let mut look = Look::of(&tag, &attrs, parent);
                if let Some(styles) = styles {
                    look = look.styled(name, &styles(name, &attrs, &stack), parent);
                }
                let element = Element {
                    look,
                    name: tag.name.clone(),
                    attrs,
                    holds_block: false,
                    children: Vec::new(),
                };
                let void = VOID.contains(&name) || tag.attrs.trim_end().ends_with('/');
                stack.push(element);
                if void {
                    let at = stack.len() - 1;
                    close(&mut stack, at);
                }
            }
        } else {
            let children = &mut stack.last_mut().expect("the root stays").children;
            match children.last_mut() {
                _ if !kept(c) => {}
                Some(Node::Text(text)) => text.push(c),
                _ => children.push(Node::Text(c.to_string())),
            }
            rest = &rest[len..];
        }
    }
    close(&mut stack, 1);
    stack.pop().expect("the root stays")
}

/// Close the open elements from `at` on, each into the one it is in.
fn close(stack: &mut Vec<Element>, at: usize) {
    while stack.len() > at.max(1) {
        let mut element = stack.pop().expect("longer than at");
        // An `<epub:switch>` says a formula again in other words, for a reader without MathML.
        if element.name == "switch" && holds_math(&element) {
            (element.children).retain(|n| !matches!(n, Node::Element(e) if e.name == "default"));
        }
        let parent = stack.last_mut().expect("the root stays");
        parent.holds_block |= element.holds_block || is_block(&element.name);
        let formula = (element.name == "math").then(|| formula(&element));
        parent.children.push(match formula.flatten() {
            Some((tex, display)) => Node::Formula(tex, display),
            None => Node::Element(element),
        });
    }
}

/// See [`formatted`].
fn carries_formatting(root: &Element) -> bool {
    /// Whether any text or picture is not in kept whitespace, and whether anything is formatted.
    #[derive(Default)]
    struct Found {
        free: bool,
        formatted: bool,
    }
    fn scan(element: &Element, found: &mut Found) {
        for node in &element.children {
            match node {
                Node::Text(text) if !text.trim().is_empty() => {
                    let look = element.look;
                    found.free |= !look.pre;
                    found.formatted |= look.marks(Look::default(), None).contains(&true);
                }
                Node::Text(_) => {}
                Node::Element(child) => {
                    let picture = child.name == "img" && web_src(child).is_some();
                    found.free |= picture && !child.look.pre;
                    found.formatted |= picture
                        || matches!(
                            child.name.as_str(),
                            "h1" | "h2"
                                | "h3"
                                | "h4"
                                | "h5"
                                | "h6"
                                | "ul"
                                | "ol"
                                | "table"
                                | "pre"
                                | "code"
                                | "kbd"
                                | "samp"
                                | "tt"
                                | "blockquote"
                                | "hr"
                        )
                        || (child.name == "a"
                            && address(child, "href").is_some_and(|href| linkable(&href)));
                    scan(child, found);
                }
                // Only an ebook's page has any other.
                _ => {}
            }
        }
    }
    let mut found = Found::default();
    scan(root, &mut found);
    found.free && found.formatted
}

/// Whether a note keeps `c`: no control character, of which GTK takes a NUL for the text's end.
fn kept(c: char) -> bool {
    !c.is_control() || c.is_ascii_whitespace()
}

/// The address attribute `name` holds, without the line breaks a browser drops too.
fn address(e: &Element, name: &str) -> Option<String> {
    let address = attr(&e.attrs, name)?.trim();
    Some(address.chars().filter(|c| !c.is_control()).collect())
}

/// Whether a link to `href` is kept: one to the web or a mail address. Any other leads into a
/// program, accent itself among them (`accent://task/1` ticks a box).
pub(crate) fn linkable(href: &str) -> bool {
    on_web(href) || starts_as(href, "mailto:")
}

/// Whether `address` is on the web.
pub(crate) fn on_web(address: &str) -> bool {
    starts_as(address, "https://") || starts_as(address, "http://")
}

fn starts_as(address: &str, scheme: &str) -> bool {
    (address.get(..scheme.len())).is_some_and(|head| head.eq_ignore_ascii_case(scheme))
}

/// A picture's address, where it is on the web; one held in the HTML (`data:`) or in a file the
/// copying application made has none a note could keep.
fn web_src(img: &Element) -> Option<String> {
    address(img, "src").filter(|src| on_web(src))
}

/// Whitespace as HTML shows it outside `<pre>`: each stretch of it one space.
pub(super) fn collapse(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text inside `element` as written, `<br>` a newline, for `<pre>` and inline code.
fn raw_text(element: &Element, out: &mut String) {
    for node in &element.children {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element(br) if br.name == "br" => out.push('\n'),
            Node::Element(child) => raw_text(child, out),
            Node::Formula(tex, _) => out.push_str(tex),
            Node::Drawing(_) | Node::Mark(_) | Node::Note(..) => {}
        }
    }
}

/// The text an HTML page shows, without its whitespace and the zero-width spaces org escapes
/// with: what a paste keeps, however it is marked up.
#[cfg(test)]
pub(crate) fn shown(html: &str) -> String {
    fn walk(e: &Element, out: &mut String) {
        for node in &e.children {
            match node {
                Node::Text(text) => {
                    out.extend(
                        text.chars()
                            .filter(|&c| !c.is_whitespace() && c != '\u{200B}'),
                    );
                }
                Node::Element(child) => walk(child, out),
                _ => {}
            }
        }
    }
    let mut out = String::new();
    walk(&parse(html, None), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{Macros, to_html};

    /// `html` converts to `md`, which a note shows as the text `html` showed.
    fn converts(html: &str, md: &str) {
        let got = from_html(html).unwrap_or_else(|| panic!("no Markdown for {html}"));
        assert_eq!(got, md, "{html}");
        assert_eq!(
            shown(&to_html(&got, &Macros::default())),
            shown(html),
            "{got}"
        );
    }

    /// A page nested past what the walks over it recurse to keeps its text.
    #[test]
    fn a_deeply_nested_page_is_read() {
        for tag in ["div", "b", "blockquote", "li"] {
            let html = format!("<h1>top</h1>{}<i>deep", format!("<{tag}>").repeat(50_000));
            assert!(from_html(&html).unwrap().contains("deep"), "{tag}");
        }
    }

    /// Nothing of a page acts: no address but the web's and mail's, which none can end early or
    /// break off, no saved search, and no character a note cannot hold.
    #[test]
    fn a_page_brings_nothing_that_acts() {
        for (html, md) in [
            ("<b>b</b> <a href='accent://task/1'>t</a>", "**b** t"),
            ("<b>b</b> <a href='zotero://x'>t</a>", "**b** t"),
            ("<b>b</b> <a href='java\nscript:x'>t</a>", "**b** t"),
            (
                "<a href='ht\ntp://a.org/&#10;b'>t</a>",
                "[t](http://a.org/b)",
            ),
            ("<a href='http://a.org/&#0;b'>t</a>", "[t](http://a.org/b)"),
            (
                r"<a href='http://a.org/(\)'>t</a>",
                r"[t](<http://a.org/(\\)>)",
            ),
            ("<a href='MAILTO:a@b.org'>t</a>", "[t](MAILTO:a@b.org)"),
            ("<b>a&#0;&#27;b</b>", "**ab**"),
            (
                "<img src='http://a.org/&#0;' alt='a&#0;'>",
                "![a](http://a.org/)",
            ),
            (
                "<p>a</p><pre class='language-Search'>path:x</pre>",
                "a\n\n```\npath:x\n```",
            ),
            (
                "<p>a</p><pre lang='c\n```\n[x](y)'>path:x</pre>",
                "a\n\n```\npath:x\n```",
            ),
            (
                "<ol start=18446744073709551615><li>a<li>b</ol>",
                "1. a\n2. b",
            ),
        ] {
            assert_eq!(from_html(html).as_deref(), Some(md), "{html}");
        }
    }

    /// A page made to cost more than it is long: tags without an end, each looked for to the end
    /// of the page, columns without number, and a quote or list in each other, every line of the
    /// innermost one longer for each.
    #[test]
    fn a_page_costs_what_it_is_long() {
        let lines = "a<br>".repeat(20_000);
        for html in [
            format!("<b>b</b>{}", "<a ".repeat(100_000)),
            format!("<b>b</b>{}", "<a \"".repeat(100_001)),
            format!("<table>{}</table>", "<tr><td colspan=100>a".repeat(20_000)),
            format!(
                "<table><tr>{}</tr>{}</table>",
                "<td>a".repeat(5_000),
                "<tr><td>a".repeat(5_000)
            ),
            format!("{}{lines}", "<blockquote>".repeat(190)),
            format!("{}{lines}", "<ol start=99999999><li>".repeat(95)),
        ] {
            let md = from_html(&html).unwrap();
            assert!(md.len() < 10 << 20, "{} of {}", md.len(), &html[..40]);
        }
    }

    /// An ebook's drawing is one to its own end, whatever its prefix, and one without an end is
    /// no drawing; a paste has none.
    #[test]
    fn an_ebook_s_drawings_are_kept_as_written() {
        let html = "<p>a<svg:svg id='x'><svg:svg/><svg:svg></svg:svg></svg:svg>b<svg/>c<svg>d</p>";
        let book = Book {
            resolve: &|_| None,
            drawing: &|svg| Some((svg.len().to_string(), String::new())),
            usual: None,
        };
        assert_eq!(
            Page::read(html, &|_, _, _| String::new()).write(&book).0,
            "a![](55)b![](6)cd"
        );
        assert_eq!(
            from_html("<b>a</b><svg><text>t</text></svg>b").unwrap(),
            "**a**b"
        );
    }

    /// Lines set in by their own `<span>`s stay as far in as each starts, in a quote too, and an
    /// indent is held against the book's own. Lines that all start alike are a paragraph as any
    /// other, and one with room after a line starts a stanza.
    #[test]
    fn an_ebook_s_lines_are_set_in_from_the_text_around_them() {
        let html = "<p style='margin-left:20%'>Far</p><blockquote><p><span>One</span><br/>\
                    <span style='margin-left:2em'>two</span></p><p><i>Three</i><br/>four<br/><br/>\
                    five<br/></p></blockquote><p>Then</p><div>a line</div>\
                    <p style='margin:1em 0 0'>under</p><p style='margin:0.5em 0'>it</p>";
        let book = Book {
            resolve: &|_| None,
            drawing: &|_| None,
            usual: Some(Usual {
                size: 1.0,
                room: 1.0,
                least: 1.0,
                left: 3.0,
                first: 0.0,
            }),
        };
        let own = |_: &str, attrs: &[(String, String)], _: &[Element]| {
            attr(attrs, "style").unwrap_or_default().to_string()
        };
        let line = |inset: u8, md: &str| {
            format!(
                "<span style=\"display: block; margin-left: {inset}em; text-indent: 0\">{md}</span>"
            )
        };
        assert_eq!(
            Page::read(html, &own).write(&book).0,
            format!(
                "<br>\n\n<span style=\"display: block; margin-left: 3em\">Far</span>\n\n\
                 > {}\n> {}\n>\n> *Three*\\\n> four\n>\n> five\n\nThen\n\n\
                 a line\n\n<br>\n\nunder\n\nit",
                line(0, "One"),
                line(2, "two")
            )
        );
    }

    /// Captured from Firefox 153 under Xvfb (Playwright 1.62), all of a test page selected.
    const FIREFOX_PAGE: &str = r##"<meta http-equiv="content-type" content="text/html; charset=utf-8">
<h1>Release notes</h1>
<p>Plain, <b>bold</b>, <em>italic</em>, <strong><em>both</em></strong>, <s>struck</s>, <u>under</u>, H<sub>2</sub>O, x<sup>2</sup>, <code>a_b*c</code> and a <a href="https://example.org/a_(b)?q=1&amp;r=2">link [1]</a>.</p>
<p>Prices: $5 and $10, a #tag, 2 * 3 * 4, snake_case_name, &lt;script&gt; and [[not a wikilink]] [^1].<br>Second line after a break.</p>
<h2 id="lists">Lists</h2>
<ul><li>one</li><li>two<ul><li>nested <i>deep</i></li></ul></li><li><p>para item</p></li></ul>
<ol start="3"><li>three</li><li>four</li></ol>
<blockquote><p>Quoted <b>text</b>.</p><p>Second quoted paragraph.</p></blockquote>
<pre><code class="language-rust">fn main() {
    println!("```");
}
</code></pre>
<table><thead><tr><th>Name</th><th>Value | pipe</th></tr></thead>
<tbody><tr><td>alpha</td><td>1<br>2</td></tr><tr><td><b>beta</b></td><td><a href="https://example.org/b">b</a></td></tr></tbody></table>
<p><img src="https://example.org/cat.png" alt="A cat"> <img src="data:image/png;base64,iVBORw0KGgo=" alt="inline"></p>
<hr>
<p>1. Not a list</p>
<p>The end.</p>
"##;

    const PAGE_MD: &str = r##"# Release notes

Plain, **bold**, *italic*, ***both***, ~~struck~~, <u>under</u>, H<sub>2</sub>O, x<sup>2</sup>, `a_b*c` and a [link \[1\]](https://example.org/a_(b)?q=1&r=2).

Prices: $5 and $10, a #tag, 2 * 3 * 4, snake_case_name, \<script> and \[\[not a wikilink\]\] \[^1\].\
Second line after a break.

## Lists

- one
- two
  - nested *deep*
- para item

3. three
4. four

> Quoted **text**.
>
> Second quoted paragraph.

````rust
fn main() {
    println!("```");
}
````

| Name | Value \| pipe |
| --- | --- |
| alpha | 1<br>2 |
| **beta** | [b](https://example.org/b) |

![A cat](https://example.org/cat.png) inline

---

1\. Not a list

The end."##;

    #[test]
    fn a_page_converts_block_by_block() {
        assert_eq!(from_html(FIREFOX_PAGE).as_deref(), Some(PAGE_MD));
        // Read back, it shows the page's text, the `data:` picture's alt standing in for it.
        let md = to_html(PAGE_MD, &Macros::default());
        let data = r#"<img src="data:image/png;base64,iVBORw0KGgo=" alt="inline">"#;
        assert_eq!(shown(&md), shown(&FIREFOX_PAGE.replace(data, "inline")));
        assert!(md.contains("<hr"), "{md}");
    }

    /// Chrome for Testing 151 copies inline styles on every element, the computed
    /// `font-weight: 400` of the text around a `<b>` included.
    #[test]
    fn chromium_styles_mark_what_they_set() {
        let partial = r##"<span style="color: rgb(0, 0, 0); font-family: &quot;Times New Roman&quot;; font-size: medium; font-style: normal; font-variant-ligatures: normal; font-variant-caps: normal; font-weight: 400; letter-spacing: normal; orphans: 2; text-align: start; text-indent: 0px; text-transform: none; widows: 2; word-spacing: 0px; -webkit-text-stroke-width: 0px; white-space: normal; text-decoration-thickness: initial; text-decoration-style: initial; text-decoration-color: initial; display: inline !important; float: none;">me<span> </span></span><b id="b1" style="color: rgb(0, 0, 0); font-family: &quot;Times New Roman&quot;; font-size: medium; font-style: normal; font-variant-ligatures: normal; font-variant-caps: normal; letter-spacing: normal; orphans: 2; text-align: start; text-indent: 0px; text-transform: none; widows: 2; word-spacing: 0px; -webkit-text-stroke-width: 0px; white-space: normal; text-decoration-thickness: initial; text-decoration-style: initial; text-decoration-color: initial;">emphasised</b><span style="color: rgb(0, 0, 0); font-family: &quot;Times New Roman&quot;; font-size: medium; font-style: normal; font-variant-ligatures: normal; font-variant-caps: normal; font-weight: 400; letter-spacing: normal; orphans: 2; text-align: start; text-indent: 0px; text-transform: none; widows: 2; word-spacing: 0px; -webkit-text-stroke-width: 0px; white-space: normal; text-decoration-thickness: initial; text-decoration-style: initial; text-decoration-color: initial; display: inline !important; float: none;"><span> </span>wo</span>"##;
        converts(partial, "me **emphasised** wo");
        let link = r##"<span style="color: rgb(0, 0, 0); font-weight: 400; white-space: normal; display: inline !important; float: none;">Go to<span> </span></span><a id="a1" href="https://example.org/docs" style="font-family: &quot;Times New Roman&quot;; font-size: medium; font-style: normal; font-weight: 400; white-space: normal;">the docs</a><span style="color: rgb(0, 0, 0); font-weight: 400; white-space: normal; display: inline !important; float: none;"><span> </span>now.</span>"##;
        converts(link, "Go to [the docs](https://example.org/docs) now.");
        // Firefox's copy of the same.
        converts(
            r##"<meta http-equiv="content-type" content="text/html; charset=utf-8">me <b id="b1">emphasised</b> wo"##,
            "me **emphasised** wo",
        );
    }

    /// Wikipedia as Firefox copies it: links made absolute, a citation a superscript link.
    #[test]
    fn wikipedia_keeps_its_links_and_citations() {
        let para = r##"<meta http-equiv="content-type" content="text/html; charset=utf-8"><b id="mwMA">Markdown</b><sup about="#mwt53" class="mw-ref reference" id="cite_ref-philosophy_9-0" rel="dc:references" typeof="mw:Extension/ref" data-mw="{&quot;name&quot;:&quot;ref&quot;,&quot;attrs&quot;:{&quot;name&quot;:&quot;philosophy&quot;}}"><a href="https://en.wikipedia.org/wiki/Markdown#cite_note-philosophy-9" id="mwMQ"><span class="mw-reflink-text" id="mwMg"><span class="cite-bracket" id="mwMw">[</span>9<span class="cite-bracket" id="mwNA">]</span></span></a></sup> is a <a rel="mw:WikiLink" href="https://en.wikipedia.org/wiki/Lightweight_markup_language" title="Lightweight markup language" id="mwNQ">lightweight markup language</a> for creating <a rel="mw:WikiLink" href="https://en.wikipedia.org/wiki/Formatted_text" title="Formatted text" id="mwNg">formatted text</a>."##;
        converts(
            para,
            "**Markdown**<sup>[\\[9\\]](https://en.wikipedia.org/wiki/Markdown#cite_note-philosophy-9)</sup> is a [lightweight markup language](https://en.wikipedia.org/wiki/Lightweight_markup_language) for creating [formatted text](https://en.wikipedia.org/wiki/Formatted_text).",
        );
        let infobox = r##"<meta http-equiv="content-type" content="text/html; charset=utf-8"><table class="infobox" about="#mwt7" id="mwCg"><tbody><tr><th colspan="2" class="infobox-above" style="padding-bottom: 0.15em;background-color:#e0e0e0;color:inherit;">Markdown</th></tr><tr><td colspan="2" class="infobox-image"><span class="skin-invert" typeof="mw:File"><a href="https://en.wikipedia.org/wiki/File:Markdown-mark.svg" class="mw-file-description"><img resource="https://en.wikipedia.org/wiki/File:Markdown-mark.svg" src="https://thumb.wikimedia.org/wikipedia/commons/thumb/4/48/Markdown-mark.svg/120px-Markdown-mark.svg.png?utm_source=en.wikipedia.org&amp;utm_campaign=parser&amp;utm_content=thumbnail" decoding="async" loading="lazy" height="49" width="80" class="mw-file-element"></a></span></td></tr><tr><th scope="row" class="infobox-label" style="line-height: 1.2; padding-right: 0.65em;"><a rel="mw:WikiLink" href="https://en.wikipedia.org/wiki/Filename_extension" title="Filename extension">Filename extensions</a></th><td class="infobox-data" style="line-height: 1.35;"><code>.md</code>, <code>.markdown</code></td></tr><tr><th scope="row" class="infobox-label" style="line-height: 1.2; padding-right: 0.65em;">Developed<span typeof="mw:Entity"> </span>by</th><td class="infobox-data" style="line-height: 1.35;"><div class="plainlist ">
<ul><li><a rel="mw:WikiLink" href="https://en.wikipedia.org/wiki/John_Gruber" title="John Gruber">John Gruber</a></li></ul>

</div></td></tr><tr><th scope="row" class="infobox-label" style="line-height: 1.2; padding-right: 0.65em;">Website</th><td class="infobox-data" style="line-height: 1.35;"><span class="url"><a rel="mw:ExtLink nofollow" href="https://daringfireball.net/projects/markdown/" class="external text">daringfireball<wbr>.net<wbr>/projects<wbr>/markdown<wbr>/</a></span></td></tr></tbody></table>"##;
        converts(
            infobox,
            "| Markdown |  |
| --- | --- |
| [![](https://thumb.wikimedia.org/wikipedia/commons/thumb/4/48/Markdown-mark.svg/120px-Markdown-mark.svg.png?utm_source=en.wikipedia.org&utm_campaign=parser&utm_content=thumbnail)](https://en.wikipedia.org/wiki/File:Markdown-mark.svg) |  |
| [Filename extensions](https://en.wikipedia.org/wiki/Filename_extension) | `.md`, `.markdown` |
| Developed by | [John Gruber](https://en.wikipedia.org/wiki/John_Gruber) |
| Website | [daringfireball.net/projects/markdown/](https://daringfireball.net/projects/markdown/) |",
        );
    }

    /// A GitHub README as Firefox copies it: a heading's anchor (an empty link), badges, code
    /// blocks with their copy buttons, a table.
    #[test]
    fn a_github_readme_reads_as_its_markdown() {
        let readme = r##"<meta http-equiv="content-type" content="text/html; charset=utf-8"><div class="markdown-heading" dir="auto"><h2 tabindex="-1" class="heading-element" dir="auto">ripgrep (rg)</h2><a id="user-content-ripgrep-rg" class="anchor" aria-label="Permalink: ripgrep (rg)" href="https://github.com/BurntSushi/ripgrep#ripgrep-rg"></a></div>
<p dir="auto"><a href="https://github.com/BurntSushi/ripgrep/actions"><img src="https://github.com/BurntSushi/ripgrep/workflows/ci/badge.svg" alt="Build status" style="max-width: 100%;"></a>
<a href="https://crates.io/crates/ripgrep" rel="nofollow"><img src="https://camo.githubusercontent.com/2fd0b64d/68747470" alt="Crates.io" style="max-width: 100%;"></a></p>
<p dir="auto">If you're a <strong>macOS Homebrew</strong> or a <strong>Linuxbrew</strong> user, then you can install
ripgrep from homebrew-core:</p>
<div class="snippet-clipboard-content notranslate position-relative overflow-auto"><pre class="notranslate"><code>$ brew install ripgrep
</code></pre><div class="zeroclipboard-container">
    
      
    

      
    
  </div></div>
<table>
<thead>
<tr>
<th>Tool</th>
<th>Command</th>
<th>Time</th>
</tr>
</thead>
<tbody>
<tr>
<td>ripgrep (Unicode)</td>
<td><code>rg -n -w '[A-Z]+_SUSPEND'</code></td>
<td><strong>0.082s</strong> (1.00x)</td>
</tr>
<tr>
<td><a href="https://github.com/p-ranav/hypergrep">hypergrep</a></td>
<td><code>hgrep -n -w '[A-Z]+_SUSPEND'</code></td>
<td>0.167s (2.04x)</td>
</tr>
</tbody>
</table>
<ul dir="auto">
<li><a href="https://github.com/BurntSushi/ripgrep#installation">Installation</a></li>
<li><a href="https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md">User Guide</a></li>
</ul>"##;
        converts(
            readme,
            "## ripgrep (rg)

[![Build status](https://github.com/BurntSushi/ripgrep/workflows/ci/badge.svg)](https://github.com/BurntSushi/ripgrep/actions) [![Crates.io](https://camo.githubusercontent.com/2fd0b64d/68747470)](https://crates.io/crates/ripgrep)

If you're a **macOS Homebrew** or a **Linuxbrew** user, then you can install ripgrep from homebrew-core:

```
$ brew install ripgrep
```

| Tool | Command | Time |
| --- | --- | --- |
| ripgrep (Unicode) | `rg -n -w '[A-Z]+_SUSPEND'` | **0.082s** (1.00x) |
| [hypergrep](https://github.com/p-ranav/hypergrep) | `hgrep -n -w '[A-Z]+_SUSPEND'` | 0.167s (2.04x) |

- [Installation](https://github.com/BurntSushi/ripgrep#installation)
- [User Guide](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md)",
        );
    }

    /// Google Docs wraps its copy in `<b style="font-weight:normal">` and styles every run of text
    /// inline, `white-space:pre-wrap` included; it nests a list straight in its parent list.
    /// Written from its known format (no Google account here).
    #[test]
    fn google_docs_styles_are_read_not_its_wrapper() {
        let run = |style: &str, text: &str| {
            format!(
                r##"<span style="font-size:11pt;font-family:Arial,sans-serif;color:#000000;background-color:transparent;{style}font-variant:normal;vertical-align:baseline;white-space:pre;white-space:pre-wrap;">{text}</span>"##
            )
        };
        let plain = "font-weight:400;font-style:normal;text-decoration:none;";
        let p = |runs: String| {
            format!(
                r##"<p dir="ltr" style="line-height:1.38;margin-top:0pt;margin-bottom:0pt;">{runs}</p>"##
            )
        };
        let item = |level: u8, text: &str| {
            format!(
                r##"<li dir="ltr" style="list-style-type:disc;font-size:11pt;font-family:Arial,sans-serif;" aria-level="{level}"><p dir="ltr" style="line-height:1.38;margin-top:0pt;margin-bottom:0pt;" role="presentation">{}</p></li>"##,
                run(plain, text)
            )
        };
        let doc = format!(
            r##"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-6a4e1f3c-7fff-3b2a-9c1d-0e5f8a7b6c5d"><h1 dir="ltr" style="line-height:1.38;margin-top:20pt;margin-bottom:6pt;">{}</h1>{}<br><ul style="margin-top:0;margin-bottom:0;padding-inline-start:48px;">{}<ul style="margin-top:0;margin-bottom:0;padding-inline-start:48px;">{}</ul></ul><br>{}</b>"##,
            run(
                "font-size:20pt;font-weight:400;font-style:normal;text-decoration:none;",
                "Title"
            ),
            p(run(
                "font-weight:700;font-style:normal;text-decoration:none;",
                "Bold"
            ) + &run(plain, ", ")
                + &run(
                    "font-weight:400;font-style:italic;text-decoration:none;",
                    "italic"
                )
                + &run(plain, ", ")
                + &run(
                    "font-weight:400;font-style:normal;text-decoration:line-through;",
                    "struck"
                )
                + &run(plain, ", E=mc")
                + &run(
                    "font-size:0.6em;font-weight:400;font-style:normal;text-decoration:none;vertical-align:super;",
                    "2"
                )
                + &run(plain, " and ")
                + r##"<a href="https://example.org/" style="text-decoration:none;">"##
                + &run(
                    "color:#1155cc;font-weight:400;font-style:normal;text-decoration:underline;-webkit-text-decoration-skip:none;text-decoration-skip-ink:none;",
                    "a link"
                )
                + "</a>"),
            item(1, "First"),
            item(2, "Nested"),
            p(run(plain, "After")),
        );
        converts(
            &doc,
            "# Title

**Bold**, *italic*, ~~struck~~, E=mc<sup>2</sup> and [a link](https://example.org/)

- First
  - Nested

After",
        );
        // One word copied is one run in the wrapper: still bold.
        let word = format!(
            r##"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-6a4e1f3c-7fff-3b2a-9c1d-0e5f8a7b6c5d">{}</b>"##,
            run(
                "font-weight:700;font-style:normal;text-decoration:none;",
                "Bold"
            )
        );
        converts(&word, "**Bold**");
        // Plain text from it is plain.
        let none = format!(
            r##"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-6a4e1f3c-7fff-3b2a-9c1d-0e5f8a7b6c5d">{}</b>"##,
            run(plain, "Plain words")
        );
        assert_eq!(from_html(&none), None);
    }

    /// LibreOffice Writer and Calc copy a whole document, its doctype, head and title included.
    /// Written from their known format (no LibreOffice on the build host).
    #[test]
    fn libreoffice_documents_convert_without_their_head() {
        let writer = r##"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.0 Transitional//EN">
<html><head><meta http-equiv="content-type" content="text/html; charset=utf-8"/><title>Report</title><meta name="generator" content="LibreOffice 25.2.3.2 (Linux)"/><style type="text/css">@page { size: 21cm 29.7cm; margin: 2cm }
		p { line-height: 115%; margin-bottom: 0.25cm; background: transparent }
		h1.western { font-family: "Liberation Sans", sans-serif; font-size: 18pt }</style></head><body lang="en-US" link="#000080" vlink="#800000" dir="ltr"><h1 class="western">Heading</h1>
<p style="line-height: 100%; margin-bottom: 0cm">Text with <b>bold</b>, <i>italic</i> and <u>underlined</u> words.</p>
<ul>
	<li><p style="line-height: 100%; margin-bottom: 0cm">One</p>
	<ul>
		<li><p style="line-height: 100%; margin-bottom: 0cm">Two</p></li>
	</ul>
</ul>
<p style="line-height: 100%; margin-bottom: 0cm"><img src="file:///tmp/lu12345abc.tmp/lu12345abc_html_6f1e2d3c4b5a6978.png" name="Image1" align="bottom" width="96" height="64" border="0"/>
</p>
<p style="line-height: 100%; margin-bottom: 0cm"><br/>

</p>
</body></html>"##;
        assert_eq!(
            from_html(writer).as_deref(),
            Some(
                "# Heading\n\nText with **bold**, *italic* and <u>underlined</u> words.\n\n- One\n  - Two"
            )
        );
        let calc = r##"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.0 Transitional//EN">
<html><head><meta http-equiv="content-type" content="text/html; charset=utf-8"/><title></title><style type="text/css">body,div,table,thead,tbody,tfoot,tr,th,td,p { font-family:"Liberation Sans"; font-size:x-small }</style></head>
<body>
<table cellspacing="0" border="0">
	<colgroup width="85"></colgroup>
	<colgroup span="2" width="85"></colgroup>
	<tr>
		<td height="17" align="left">Name</td>
		<td align="left">Count</td>
		<td align="left">Note</td>
	</tr>
	<tr>
		<td height="17" align="left">apples</td>
		<td align="right" sdval="3" sdnum="1033;">3</td>
		<td align="left"><b>ripe</b></td>
	</tr>
</table>
</body>
</html>"##;
        converts(
            calc,
            "| Name | Count | Note |\n| --- | --- | --- |\n| apples | 3 | **ripe** |",
        );
        // One cell is its text.
        let cell = r##"<html><head><title></title></head><body><table cellspacing="0" border="0"><colgroup width="85"></colgroup><tr><td height="17" align="left"><b>alone</b></td></tr></table></body></html>"##;
        converts(cell, "**alone**");
    }

    /// Code copied from an editor or a code block keeps its whitespace in HTML: its plain text is
    /// the paste, however its keywords are styled.
    #[test]
    fn code_from_an_editor_is_no_formatting() {
        // VS Code (written from its known format).
        let vscode = r##"<meta charset='utf-8'><div style="color: #cccccc;background-color: #1f1f1f;font-family: 'Droid Sans Mono', 'monospace', monospace;font-weight: normal;font-size: 14px;line-height: 19px;white-space: pre;"><div><span style="color: #569cd6;font-weight: bold;">fn</span><span style="color: #cccccc;"> </span><span style="color: #dcdcaa;">main</span><span style="color: #cccccc;">() {}</span></div></div>"##;
        // JetBrains (written from its known format).
        let jetbrains = r##"<html><head><style type="text/css">.s0 { color: #cf8e6d; font-weight: bold;}</style></head><body><pre style="background-color:#1e1f22;color:#bcbec4;font-family:'JetBrains Mono',monospace;font-size:9.8pt;"><span class="s0">fn </span>main() {}</pre></body></html>"##;
        // Chromium and Firefox, a `<pre>` selected inside (captured).
        let chromium = r##"<pre id="codeonly" style="color: rgb(0, 0, 0); font-style: normal; font-variant-ligatures: normal; font-variant-caps: normal; font-weight: 400; letter-spacing: normal; orphans: 2; text-align: start; text-indent: 0px; text-transform: none; widows: 2; word-spacing: 0px; -webkit-text-stroke-width: 0px; text-decoration-thickness: initial; text-decoration-style: initial; text-decoration-color: initial;">let x = 1;
    indented();</pre>"##;
        let firefox = "<meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\"><pre id=\"codeonly\">let x = 1;\n    indented();</pre>";
        for html in [vscode, jetbrains, chromium, firefox] {
            assert_eq!(from_html(html), None, "{html}");
            assert_eq!(formatted(html), None, "{html}");
        }
        // Plain prose has nothing to convert either.
        assert_eq!(from_html("<p>One</p><p>Two <span>words</span></p>"), None);
    }

    /// Text is escaped where it would read as markup in a note, and only there.
    #[test]
    fn text_is_escaped_where_it_would_be_markup() {
        for (html, md) in [
            ("<b>b</b> $5 and $10", "**b** $5 and $10"),
            ("<b>b</b> $x$ and 10$", r"**b** $x\$ and 10\$"),
            ("<b>b</b> $5-$10, a$5 b$6", r"**b** $5-\$10, a\$5 b\$6"),
            (
                "<b>b</b> was $20, now <a href='https://a.org'>$15 today</a>",
                r"**b** was $20, now [\$15 today](https://a.org)",
            ),
            (
                "$5 <img src='https://a.org/x.png' alt='$4 off'>",
                r"$5 ![\$4 off](https://a.org/x.png)",
            ),
            (
                "<table><tr><th>a</th><th>b</th></tr><tr><td><div>$5</div><div>$6</div></td><td>x</td></tr></table>",
                "| a | b |\n| --- | --- |\n| $5<br>\\$6 | x |",
            ),
            (
                "<b>b</b> [[x]] #tag [^1] ![a]",
                r"**b** \[\[x\]\] #tag \[^1\] !\[a\]",
            ),
            (
                "<b>b</b> &lt;script&gt; &amp;copy; a &lt; b",
                r"**b** \<script> \&copy; a < b",
            ),
            (
                "<b>b</b> *x* _y_ ~z~ `c` a\\b \\*",
                r"**b** \*x\* \_y\_ \~z\~ \`c\` a\b \\\*",
            ),
            (
                "<p># a</p><p>&gt; b</p><p>- c</p><p>+ d</p><p>2) e</p><p>===</p><p>* f</p><hr>",
                "\\# a\n\n\\> b\n\n\\- c\n\n\\+ d\n\n2\\) e\n\n\\===\n\n\\* f\n\n---",
            ),
            ("<hr><p>after</p><hr>", "---\n\nafter\n\n---"),
        ] {
            converts(html, md);
        }
    }

    /// Emphasis keeps the spaces at its edges outside its markers, where they still close it.
    #[test]
    fn emphasis_hugs_its_text() {
        converts(
            "<p>a<b> bold </b>b <i>it</i>, <b>x<i>y</i></b></p>",
            "a **bold** b *it*, **x*y***",
        );
        converts("<p><b>a<br>b</b></p>", "**a**\\\n**b**");
        converts("<p><i>a</i><br><br>b<br></p>", "*a*\n\nb");
        converts("<h2><b>Bold</b> <i>title</i></h2>", "## Bold *title*");
    }

    #[test]
    fn links_and_pictures() {
        for (html, md) in [
            (
                "see <a href='https://a.org/x'>https://a.org/x</a>",
                "see <https://a.org/x>",
            ),
            (
                "<a href='https://a.org/a b'>sp</a>",
                "[sp](<https://a.org/a b>)",
            ),
            ("<a href='javascript:alert(1)'>js</a> <b>b</b>", "js **b**"),
            ("<a href='/relative'>rel</a> <b>b</b>", "rel **b**"),
            (
                "<a href='https://a.org'><b>bold</b> <code>c</code></a>",
                "[**bold** `c`](https://a.org)",
            ),
            (
                "<b><a href='https://a.org'>all</a></b>",
                "**[all](https://a.org)**",
            ),
            (
                "<img src='file:///tmp/x.png' alt='kept'> <b>b</b>",
                "kept **b**",
            ),
            ("<code>a`b</code>", "``a`b``"),
            ("<code>`a</code>", "`` `a ``"),
            (
                "<ul><li><input type=checkbox checked disabled> done</li><li><input type=checkbox> open</li></ul>",
                "- [x] done\n- [ ] open",
            ),
        ] {
            assert_eq!(from_html(html).as_deref(), Some(md), "{html}");
        }
    }

    /// What a browser's Copy Link puts beside the address: the address is the paste.
    #[test]
    fn a_link_alone_showing_its_address_is_that_address() {
        let link = r#"<meta charset="utf-8"><a href="https://a.org/x">https://a.org/x</a>"#;
        assert_eq!(from_html(link), None);
        assert_eq!(
            from_html(r#"<a href="https://a.org/x">the page</a>"#).as_deref(),
            Some("[the page](https://a.org/x)")
        );
    }

    #[test]
    fn the_copied_part_leaves_the_document_out() {
        let marked = "<html><head><title>T</title></head><body>x<!--StartFragment--><b>in</b><!--EndFragment-->y</body></html>";
        assert_eq!(formatted(marked), Some("<b>in</b>"));
        assert_eq!(from_html(marked).as_deref(), Some("**in**"));
        let body = "<!DOCTYPE html><html><head><title>T</title></head><BODY class=x><i>it</i></BODY></html>";
        assert_eq!(formatted(body), Some("<i>it</i>"));
    }
}
