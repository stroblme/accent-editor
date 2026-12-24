use std::marker::PhantomData;

use super::{
    Anchors, Book, Element, Look, MAX_CELLS, MAX_NESTED, Node, Usual, address, attr, collapse,
    is_block, linkable, raw_text, web_src,
};
use crate::markdown::from_mathml::{dollars, without_bars};

/// A Markdown heading of `level` over `text`, escaped where it would read as markup.
pub(crate) fn heading(level: usize, text: &str) -> String {
    let mut escaped = String::new();
    escape(&mut escaped, text);
    Markdown::heading(level, &escaped)
}

/// What a note's syntax writes for each thing [`convert`] reads off the HTML: Markdown's here,
/// org's in `crate::org::from_html`.
pub(crate) trait Syntax: Default {
    /// Each mark's opening and closing, in the order they nest, the outermost first: an ebook's
    /// small capitals and smaller text, underline, superscript, subscript, strikethrough, bold,
    /// italic.
    const MARKS: [(&'static str, &'static str); 8];
    /// A hard line break in a paragraph.
    const BREAK: &'static str;
    /// A line break in a table's cell, which is one line.
    const CELL_BREAK: &'static str;
    /// A rule between blocks.
    const RULE: &'static str;
    /// Whether a heading may stand in a list item or a quote; where it may not, its text is bold.
    const NESTED_HEADINGS: bool;

    /// A heading of `level`, 1 to 6.
    fn heading(level: usize, text: &str) -> String;
    /// A quote around `blocks`.
    fn quote(blocks: &str) -> String;
    /// A block of `code`, in the language `lang` where it is not empty.
    fn code_block(lang: &str, code: &str) -> String;
    /// `code` inline.
    fn code(code: &str) -> String;
    /// A link to `href` over `text`, which `shows_address` says is the address itself.
    fn link(href: &str, text: &str, shows_address: bool) -> String;
    /// A picture on the web at `src`, described by `alt`, `in_link` where it is a link's text.
    fn image(src: &str, alt: &str, in_link: bool) -> String;
    /// A task's checkbox, ticked or not, with the space after it.
    fn tick(ticked: bool) -> &'static str;
    /// The line under a table's header row, `width` columns wide.
    fn table_rule(width: usize) -> String;
    /// A table cell holding `blocks`, on its one line.
    fn cell(blocks: &[String]) -> String;
    /// Add `text` to `out`, escaped where it would read as markup.
    fn escape(out: &mut String, text: &str);
}

/// CommonMark with GFM's tables, task lists and strikethrough, and the raw HTML a note keeps for
/// underline, sub- and superscript.
#[derive(Default)]
pub(super) struct Markdown;

impl Syntax for Markdown {
    const MARKS: [(&'static str, &'static str); 8] = [
        ("<span style=\"font-variant: small-caps\">", "</span>"),
        ("<small>", "</small>"),
        ("<u>", "</u>"),
        ("<sup>", "</sup>"),
        ("<sub>", "</sub>"),
        ("~~", "~~"),
        ("**", "**"),
        ("*", "*"),
    ];
    const BREAK: &'static str = "\\\n";
    const CELL_BREAK: &'static str = "<br>";
    const RULE: &'static str = "---";
    const NESTED_HEADINGS: bool = true;

    fn heading(level: usize, text: &str) -> String {
        format!("{} {text}", "#".repeat(level))
    }

    fn quote(blocks: &str) -> String {
        let quoted: Vec<String> = (blocks.lines())
            .map(|line| match line.is_empty() {
                true => ">".to_string(),
                false => format!("> {line}"),
            })
            .collect();
        quoted.join("\n")
    }

    /// Fenced, the fence longer than any run of backticks inside.
    fn code_block(lang: &str, code: &str) -> String {
        let fence = "`".repeat(longest_run(code, '`').max(2) + 1);
        format!("{fence}{lang}\n{code}\n{fence}")
    }

    fn code(code: &str) -> String {
        code_span(code)
    }

    /// An address showing itself is an autolink, `<href>`, where it reads back as one.
    fn link(href: &str, text: &str, shows_address: bool) -> String {
        match shows_address && !href.contains([' ', '<', '>']) {
            true => format!("<{href}>"),
            false => format!("[{}]({})", after_markup(text), link_destination(href)),
        }
    }

    fn image(src: &str, alt: &str, _: bool) -> String {
        let mut escaped = String::new();
        escape(&mut escaped, alt);
        format!("![{}]({})", after_markup(&escaped), link_destination(src))
    }

    fn tick(ticked: bool) -> &'static str {
        match ticked {
            true => "[x] ",
            false => "[ ] ",
        }
    }

    fn table_rule(width: usize) -> String {
        format!("| {} |", vec!["---"; width].join(" | "))
    }

    /// The blocks joined by `<br>`, their pipes escaped.
    fn cell(blocks: &[String]) -> String {
        let md: Vec<String> = (blocks.iter().enumerate())
            .map(|(i, b)| match i {
                0 => b.replace('\n', "<br>"),
                _ => after_markup(&b.replace('\n', "<br>")),
            })
            .collect();
        escape_pipes(&md.join("<br>"))
    }

    fn escape(out: &mut String, text: &str) {
        escape(out, text);
    }
}

/// A link's destination as written: literally where it reads back whole, otherwise between `<`
/// and `>` with those escaped, for an address with a space, a backslash or a parenthesis left
/// open or shut once too often.
pub fn link_destination(url: &str) -> String {
    let mut depth = 0i32;
    let balanced = url.chars().all(|c| {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        depth >= 0
    }) && depth == 0;
    match balanced && !url.contains([' ', '<', '>', '\\']) {
        true => url.to_string(),
        false => {
            let escaped = url.replace('\\', "\\\\");
            format!("<{}>", escaped.replace('<', "\\<").replace('>', "\\>"))
        }
    }
}

/// A piece of a paragraph, in reading order.
enum Piece {
    /// Text, its whitespace collapsed, to be escaped.
    Text(String, Look),
    /// Finished Markdown: a link, a picture, inline code, a footnote's mark.
    Markdown(String, Look),
    Break,
    /// Where a `<span>` an ebook sets in begins a line, in ems from the paragraph's left.
    Start(f32),
}

/// A finished block, and whether it is a list, which follows a list item's own text without the
/// blank line other blocks keep, or one of an ebook's lines.
#[derive(Default)]
pub(super) struct Block {
    md: String,
    list: bool,
    line: Option<Line>,
}

/// A line of a poem or an address, which starts `inset` ems in from the text around it, and
/// whether it goes on under the line before it.
struct Line {
    inset: u8,
    under: bool,
}

/// How far in a book's paragraph or line is set at most, in ems, as a phone's page has room for.
const MAX_INSET: f32 = 8.0;

/// Blocks as a note holds them, a blank line between two; `tight` writes a list straight under
/// the text before it, as a list item's nested list. Lines under one another are one paragraph,
/// each in a `<span>` of its own, which one alone needs only to be set in.
pub(super) fn join(blocks: &[Block], tight: bool) -> String {
    let under = |i: usize| match blocks.get(i.saturating_sub(1)..=i) {
        Some([Block { line: Some(_), .. }, Block { line: Some(l), .. }]) => l.under,
        _ => false,
    };
    let mut out = String::new();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            let close = under(i) || tight && block.list;
            out.push_str(if close { "\n" } else { "\n\n" });
        }
        match block.line {
            Some(Line { inset, .. }) if inset > 0 || under(i) || under(i + 1) => {
                out.push_str(&format!(
                    "<span style=\"display: block; margin-left: {inset}em; text-indent: 0\">{}</span>",
                    block.md
                ));
            }
            _ => out.push_str(&block.md),
        }
    }
    out
}

/// Writes the tree in the syntax `S`.
#[derive(Default)]
pub(super) struct Writer<'a, S> {
    /// In a table's cell, where a line break is [`Syntax::CELL_BREAK`] and every block shares the
    /// cell's line.
    pub(super) cell: bool,
    /// In a link's text, where another link can only be text.
    pub(super) link: bool,
    /// How many list items and quotes this is in, where a syntax may hold no heading
    /// ([`Syntax::NESTED_HEADINGS`]).
    pub(super) nested: usize,
    /// The last link written that shows its own address, as it is written.
    pub(super) address: Option<String>,
    /// The book this is a page of ([`Page::write`]).
    pub(super) book: Option<&'a Book<'a>>,
    /// The headings written so far, and where the ids before them lead ([`Writer::anchor`]).
    pub(super) anchors: Anchors,
    /// The ids met since the last block was written.
    pub(super) pending: Vec<String>,
    /// The footnotes met since the outermost block began, which are written after it.
    pub(super) notes: Vec<Block>,
    /// The room since the last paragraph, or `None` where something else came last.
    pub(super) room: Option<f32>,
    /// How far in the block being written stands, and whether the last paragraph was lines
    /// ([`Writer::set`]).
    pub(super) left: f32,
    pub(super) lines: bool,
    /// The page holds a formula, so every dollar of its text is escaped.
    pub(super) math: bool,
    pub(super) syntax: PhantomData<S>,
}

impl<S: Syntax> Writer<'_, S> {
    /// Note `e`'s id, and an old `<a name>`'s, as landing on the next heading written, unless a
    /// block of another kind is written first ([`Writer::place`]): its own, one inside it
    /// (`<h2><a id/>…</h2>`), one just before it (`<a id/><h2>`), and that of an element it is the
    /// first block of (`<div id><h2>`).
    fn anchor(&mut self, e: &Element) {
        let name = (e.name == "a").then(|| attr(&e.attrs, "name")).flatten();
        for id in [attr(&e.attrs, "id"), name].into_iter().flatten() {
            self.pending.push(id.to_string());
        }
    }

    /// The ids met since the last block lead to the heading written last, or to the first.
    pub(super) fn place(&mut self) {
        let heading = self.anchors.headings.saturating_sub(1);
        for id in self.pending.drain(..) {
            self.anchors.at.entry(id).or_insert(heading);
        }
    }

    /// The destination of a link or a picture at `address`, which is not on the web: `None`
    /// outside an ebook's page.
    fn resolved(&self, address: &str) -> Option<String> {
        self.book.and_then(|book| (book.resolve)(address.trim()))
    }

    /// A formula of an ebook's page, in a table's cell on its line.
    fn formula(&self, tex: &str, display: bool, look: Look) -> Piece {
        let md = match self.cell {
            true => dollars(&without_bars(tex), false),
            false => dollars(tex, display),
        };
        Piece::Markdown(md, look)
    }

    /// A footnote's mark, whose place Markdown gives it.
    fn mark(n: usize, look: Look) -> Piece {
        let look = Look {
            sub: false,
            sup: false,
            ..look
        };
        Piece::Markdown(format!("[^{n}]"), look)
    }

    /// The footnote `n`, what `e` holds: a list, a quote or a cell cannot hold one, so it waits
    /// for the end of the outermost block.
    fn note(&mut self, n: usize, e: &Element) {
        let cell = std::mem::take(&mut self.cell);
        let before = std::mem::take(&mut self.notes);
        let blocks = self.nested_blocks(&e.children, e);
        (self.cell, self.notes) = (cell, before);
        let mut md = format!("[^{n}]: ");
        for (i, line) in join(&blocks, false).lines().enumerate() {
            if i > 0 {
                md.push_str(if line.is_empty() { "\n" } else { "\n    " });
            }
            md.push_str(line);
        }
        self.notes.push(Block {
            md,
            ..Block::default()
        });
    }

    /// The picture a drawing of an ebook's page is kept as, or nothing.
    fn drawing(&self, svg: &str, look: Look) -> Option<Piece> {
        let (src, alt) = self.book.and_then(|book| (book.drawing)(svg))?;
        Some(Piece::Markdown(S::image(&src, &alt, self.link), look))
    }

    /// `nodes`, children of `parent`, as blocks: runs of inline content as paragraphs, each block
    /// element as what it is.
    pub(super) fn blocks(&mut self, nodes: &[Node], parent: &Element) -> Vec<Block> {
        let mut out = Vec::new();
        let mut line = Vec::new();
        for node in nodes {
            match node {
                Node::Text(text) => push_text(&mut line, text, parent.look),
                Node::Element(e) if is_block(&e.name) || e.holds_block => {
                    self.paragraphs(&mut line, parent.look, &mut out);
                    self.anchor(e);
                    let (above, below) = e.look.room;
                    self.room = self.room.map(|room| room.max(above));
                    let left = self.left;
                    self.left += e.look.left;
                    self.block(e, parent, &mut out);
                    self.left = left;
                    self.room = self.room.map(|room| room.max(below));
                }
                Node::Element(e) => self.inline(e, &mut line),
                Node::Formula(tex, display) => {
                    line.push(self.formula(tex, *display, parent.look));
                }
                Node::Drawing(svg) => line.extend(self.drawing(svg, parent.look)),
                Node::Mark(n) => line.push(Self::mark(*n, parent.look)),
                Node::Note(n, e) => {
                    if is_block(&e.name) {
                        self.paragraphs(&mut line, parent.look, &mut out);
                    }
                    self.note(*n, e);
                }
            }
            if line.is_empty() && self.nested == 0 && !self.cell {
                out.append(&mut self.notes);
            }
        }
        self.paragraphs(&mut line, parent.look, &mut out);
        if self.nested == 0 && !self.cell {
            out.append(&mut self.notes);
        }
        out
    }

    /// [`Writer::blocks`] in a list item or a quote, which is set in by itself.
    fn nested_blocks(&mut self, nodes: &[Node], parent: &Element) -> Vec<Block> {
        let (room, left) = (self.room, self.left);
        self.left = self.usual().map_or(0.0, |usual| usual.left);
        self.lines = false;
        self.nested += 1;
        let blocks = self.blocks(nodes, parent);
        self.nested -= 1;
        (self.room, self.left, self.lines) = (room, left, false);
        blocks
    }

    /// A block element, a child of `parent`. A heading where the syntax can hold none is its
    /// text, bold as a heading's look is.
    fn block(&mut self, e: &Element, parent: &Element, out: &mut Vec<Block>) {
        let paragraph = |md: String| Block {
            md,
            ..Block::default()
        };
        match e.name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                if !self.cell && (S::NESTED_HEADINGS || self.nested == 0) =>
            {
                let mut line = Vec::new();
                self.contents(e, &mut line);
                // A title says of a chapter what its size and its capitals would.
                let base = Look {
                    caps: true,
                    small_caps: true,
                    size: 0.0,
                    ..e.look
                };
                let text = self.render(&line, base, " ");
                if !text.is_empty() {
                    let level = usize::from(e.name.as_bytes()[1] - b'0');
                    out.push(paragraph(S::heading(level, &text)));
                    self.anchors.headings += 1;
                    self.place();
                }
            }
            "ul" | "ol" | "li" if !self.cell && self.nested < MAX_NESTED => {
                let list = match e.name.as_str() {
                    // An item outside any list.
                    "li" => items(vec![self.nested_blocks(&e.children, e)], None),
                    _ => self.list(e),
                };
                if !list.is_empty() {
                    out.push(Block {
                        md: list,
                        list: true,
                        ..Block::default()
                    });
                }
            }
            "blockquote" if !self.cell && self.nested < MAX_NESTED => {
                let inner = join(&self.nested_blocks(&e.children, e), false);
                if !inner.is_empty() {
                    out.push(paragraph(S::quote(&inner)));
                }
            }
            "pre" => {
                self.place();
                out.push(paragraph(self.code_block(e, parent)))
            }
            "table" if !self.cell => out.extend(self.table(e)),
            "hr" if !self.cell => {
                self.place();
                out.push(paragraph(S::RULE.into()))
            }
            _ => {
                let inner = self.blocks(&e.children, e);
                // An empty paragraph is an empty line.
                if inner.is_empty() && !e.holds_block {
                    self.room = self.room.map(|room| room + e.look.size);
                }
                return out.extend(inner);
            }
        }
        self.room = None;
    }

    /// The items of `list`, each item's lines after its first under its text, as deep as its
    /// marker is wide. A list placed straight in another, as Google Docs and LibreOffice nest
    /// one, goes under the item before it.
    fn list(&mut self, list: &Element) -> String {
        let mut found = Vec::new();
        for node in &list.children {
            match node {
                Node::Element(li) if li.name == "li" => {
                    let notes = self.notes.len();
                    self.anchor(li);
                    let item = self.nested_blocks(&li.children, li);
                    // An item that was a footnote leaves none.
                    if !item.is_empty() || self.notes.len() == notes {
                        found.push(item);
                    }
                }
                Node::Note(n, e) => self.note(*n, e),
                Node::Element(nested)
                    if matches!(nested.name.as_str(), "ul" | "ol") && self.nested < MAX_NESTED =>
                {
                    self.nested += 1;
                    let md = self.list(nested);
                    self.nested -= 1;
                    let block = Block {
                        md,
                        list: true,
                        ..Block::default()
                    };
                    match found.last_mut() {
                        Some(item) => item.push(block),
                        None => found.push(vec![block]),
                    }
                }
                Node::Text(text) if text.trim().is_empty() => {}
                other => found.push(self.nested_blocks(std::slice::from_ref(other), list)),
            }
        }
        // A number longer than nine digits starts no list.
        let start = attr(&list.attrs, "start").and_then(|s| s.trim().parse().ok());
        let start = start.filter(|&n| n < 100_000_000).unwrap_or(1);
        items(found, (list.name == "ol").then_some(start))
    }

    /// `<pre>` as a block of code, named for its language where a class says it (`language-rust`,
    /// GitHub's `highlight-source-rust` on the block around it). In a table's cell, each of its
    /// lines as inline code.
    fn code_block(&mut self, pre: &Element, parent: &Element) -> String {
        let mut code = String::new();
        raw_text(pre, &mut code);
        let code = code.replace('\r', "");
        // HTML drops a newline straight after `<pre>`; the last line's ends nothing.
        let code = code.strip_prefix('\n').unwrap_or(&code).trim_end();
        if self.cell {
            let lines: Vec<String> = (code.lines())
                .map(|line| match line.trim().is_empty() {
                    true => String::new(),
                    false => S::code(line),
                })
                .collect();
            return lines.join(S::CELL_BREAK);
        }
        let code_child = pre.children.iter().find_map(|node| match node {
            Node::Element(code) if code.name == "code" => Some(code),
            _ => None,
        });
        let classes = [Some(pre), code_child, Some(parent)]
            .into_iter()
            .flatten()
            .filter_map(|e| attr(&e.attrs, "class"));
        let lang = attr(&pre.attrs, "lang").or_else(|| {
            classes.flat_map(str::split_whitespace).find_map(|class| {
                ["language-", "lang-", "highlight-source-"]
                    .iter()
                    .find_map(|prefix| class.strip_prefix(prefix))
            })
        });
        // One word, which ends no fence, and no saved search, whose block runs its text.
        let lang = lang.filter(|lang| {
            let word = |c: char| c.is_ascii_alphanumeric() || "_+#.-".contains(c);
            lang.chars().all(word) && !lang.eq_ignore_ascii_case("search")
        });
        S::code_block(lang.unwrap_or_default(), code)
    }

    /// A table as rows of cells between pipes, its first row the header, each cell on one line
    /// ([`Syntax::cell`]); a cell spanning columns is followed by empty ones, so the columns stay
    /// in line. A table of one cell is that cell's content.
    fn table(&mut self, table: &Element) -> Vec<Block> {
        let mut rows: Vec<Vec<&Element>> = Vec::new();
        let mut caption = Vec::new();
        collect_rows(table, &mut rows, &mut caption);
        if let [row] = rows.as_slice()
            && let [cell] = row.as_slice()
        {
            return self.blocks(&cell.children, cell);
        }
        let mut out = Vec::new();
        for caption in caption {
            out.extend(self.blocks(&caption.children, caption));
        }
        let mut written: Vec<Vec<String>> = Vec::new();
        let mut room = MAX_CELLS;
        for row in rows {
            let mut cells = Vec::new();
            for cell in row {
                self.anchor(cell);
                self.cell = true;
                let blocks = self.blocks(&cell.children, cell);
                self.cell = false;
                let md: Vec<String> = blocks.into_iter().map(|b| b.md).collect();
                cells.push(S::cell(&md));
                let span: usize = attr(&cell.attrs, "colspan")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(1);
                let empty = (span.clamp(1, 100) - 1).min(room);
                room -= empty;
                cells.extend(std::iter::repeat_n(String::new(), empty));
            }
            written.push(cells);
        }
        let width = written.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return out;
        }
        // The header as wide as the rule under it, which makes them a table.
        let whole = width * written.len() <= MAX_CELLS;
        for (i, cells) in written.iter_mut().enumerate() {
            if i == 0 || whole {
                cells.resize(width, String::new());
            }
        }
        let line = |cells: &Vec<String>| format!("| {} |", cells.join(" | "));
        let mut md = vec![line(&written[0]), S::table_rule(width)];
        md.extend(written[1..].iter().map(line));
        out.push(Block {
            md: md.join("\n"),
            ..Block::default()
        });
        out
    }

    /// The inline content of `e` added to `line`.
    fn inline(&mut self, e: &Element, line: &mut Vec<Piece>) {
        self.anchor(e);
        if e.look.left != 0.0 && matches!(line.last(), None | Some(Piece::Break)) {
            line.push(Piece::Start(e.look.left + e.look.first.min(0.0)));
        }
        match e.name.as_str() {
            "br" => line.push(Piece::Break),
            // Beside a formula no TeX says, whose text is kept.
            "annotation" => {}
            "img" => {
                let alt = attr(&e.attrs, "alt").unwrap_or_default();
                let src = web_src(e).or_else(|| self.resolved(&address(e, "src")?));
                match src {
                    Some(src) => {
                        let mut md = S::image(&src, &collapse(alt), self.link);
                        if self.math {
                            md = escape_dollars(&md);
                        }
                        line.push(Piece::Markdown(md, e.look));
                    }
                    None => push_text(line, alt, e.look),
                }
            }
            "code" | "kbd" | "samp" | "tt" => {
                let mut text = String::new();
                raw_text(e, &mut text);
                let text = collapse(&text);
                if !text.is_empty() {
                    line.push(Piece::Markdown(S::code(&text), e.look));
                }
            }
            "input"
                if attr(&e.attrs, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) =>
            {
                let tick = S::tick(attr(&e.attrs, "checked").is_some());
                line.push(Piece::Markdown(tick.into(), Look::default()));
            }
            "a" => {
                let href = match address(e, "href") {
                    Some(h) if linkable(&h) => Some(h),
                    Some(h) => self.resolved(&h),
                    None => None,
                };
                let Some(href) = href.filter(|_| !self.link) else {
                    return self.contents(e, line);
                };
                let href = href.as_str();
                let mut inner = Vec::new();
                self.link = true;
                self.contents(e, &mut inner);
                self.link = false;
                // Underlined is how a link looks, not a mark of its text.
                let base = Look {
                    underline: true,
                    caps: false,
                    ..e.look
                };
                let text = self.render(&inner, base, " ");
                if text.is_empty() {
                    return;
                }
                let shows_address =
                    matches!(inner.as_slice(), [Piece::Text(plain, _)] if plain.trim() == href);
                let md = S::link(href, &text, shows_address);
                if shows_address {
                    self.address = Some(md.clone());
                }
                line.push(Piece::Markdown(md, e.look));
            }
            _ => self.contents(e, line),
        }
    }

    /// Everything inside `e` as inline content, a block in it included.
    fn contents(&mut self, e: &Element, line: &mut Vec<Piece>) {
        for node in &e.children {
            match node {
                Node::Text(text) => push_text(line, text, e.look),
                Node::Element(child) => self.inline(child, line),
                Node::Formula(tex, display) => line.push(self.formula(tex, *display, e.look)),
                Node::Drawing(svg) => line.extend(self.drawing(svg, e.look)),
                Node::Mark(n) => line.push(Self::mark(*n, e.look)),
                Node::Note(n, e) => self.note(*n, e),
            }
        }
    }

    /// The pieces of a paragraph, or of a line of one, as Markdown, of any size but a small one.
    fn paragraph(&self, pieces: &[Piece]) -> String {
        let base = Look {
            size: f32::INFINITY,
            ..Look::default()
        };
        let breaks = if self.cell { S::CELL_BREAK } else { S::BREAK };
        self.render(pieces, base, breaks)
    }

    /// `line`, of a block with this `look`, as paragraphs: each run between two line breaks or
    /// more is one, a single break in it a hard line break, a cell's in a cell.
    fn paragraphs(&mut self, line: &mut Vec<Piece>, look: Look, out: &mut Vec<Block>) {
        let pieces = std::mem::take(line);
        let mut rest = pieces.as_slice();
        while !rest.is_empty() {
            let end = (0..rest.len())
                .find(|&i| matches!(rest[i..], [Piece::Break, Piece::Break, ..]))
                .unwrap_or(rest.len());
            let md = self.paragraph(&rest[..end]);
            if !md.is_empty() {
                match self.usual().filter(|_| !self.cell) {
                    Some(usual) => self.set(&rest[..end], md, look, usual, out),
                    None => out.push(Block {
                        md,
                        ..Block::default()
                    }),
                }
                self.place();
            }
            let skip = rest[end..]
                .iter()
                .take_while(|p| matches!(p, Piece::Break))
                .count();
            if skip > 1 && self.lines {
                self.room = Some(1.0);
            }
            rest = &rest[end + skip..];
        }
    }

    /// The paragraph `md`, which `run` reads as, the way the book sets it.
    ///
    /// One of the page's own keeps the side it is aligned to, and an empty line above it where it
    /// is an em or more further from the last than `usual`. One further in than usual stays so, in
    /// whole ems. One the book gives neither the indent of a first line nor the room its paragraphs
    /// are told apart by is a line, as a poem's and an address's are, and goes on under a line
    /// right above it. One broken into lines that start at different places is as many of them.
    fn set(
        &mut self,
        run: &[Piece],
        mut md: String,
        look: Look,
        usual: Usual,
        out: &mut Vec<Block>,
    ) {
        let page = self.nested == 0;
        let picture = md.trim_start_matches('[').starts_with("![") && md.ends_with(')');
        let align = look.align.filter(|_| page);
        let left = self.left - usual.left;
        let inset = |start: f32| (left + start).round().clamp(0.0, MAX_INSET) as u8;
        let own = inset(look.first.min(0.0));
        let broken = md.contains(S::BREAK);
        let staggered = broken
            && (run.iter()).any(|p| matches!(p, Piece::Start(start) if inset(*start) != own));
        let (above, below) = look.room;
        let bare = usual.first > 0.0
            || usual.room > 0.45 && above.max(below) < 0.2
            || usual.least > 0.45 && above.min(below) < 0.2;
        let flush = look.first <= 0.0 && (broken || bare);
        let line = !picture && align.is_none() && (staggered || flush);
        let after = line && self.lines;
        // Between two lines any room is a stanza's end, and so is the end of a stanza's paragraph.
        let apart = self.room.is_some_and(|room| match after {
            true => broken || room > 0.45,
            false => !picture && room > usual.room + 0.95,
        });
        if page && apart {
            out.push(Block {
                md: "<br>".into(),
                ..Block::default()
            });
        }
        let mut under = after && !apart && self.room.is_some();
        self.room = (!picture).then_some(0.0);
        self.lines = line;
        if let Some(side) = align {
            md = format!("<span style=\"display: block; text-align: {side}\">{md}</span>");
        } else if line {
            let lines: Vec<&[Piece]> = match staggered {
                true => run.split(|p| matches!(p, Piece::Break)).collect(),
                false => vec![run],
            };
            for line in lines {
                let inset = match line.first() {
                    Some(Piece::Start(start)) => inset(*start),
                    _ => own,
                };
                let md = self.paragraph(line);
                if !md.is_empty() {
                    out.push(Block {
                        md,
                        line: Some(Line { inset, under }),
                        ..Block::default()
                    });
                    under = true;
                }
            }
            return;
        } else if own > 0 && !picture {
            md = format!("<span style=\"display: block; margin-left: {own}em\">{md}</span>");
        }
        out.push(Block {
            md,
            ..Block::default()
        });
    }

    fn usual(&self) -> Option<Usual> {
        self.book.and_then(|book| book.usual)
    }

    /// Pieces as Markdown, their marks where they differ from `base`'s, a break written as
    /// `breaks`; trimmed, with no break at either end.
    fn render(&self, pieces: &[Piece], base: Look, breaks: &str) -> String {
        let mut out = String::new();
        let mut open = [false; 8];
        for piece in pieces {
            match piece {
                Piece::Start(_) => {}
                Piece::Break => {
                    mark::<S>(&mut out, &mut open, [false; 8]);
                    let kept = out.trim_end_matches(' ').len();
                    out.truncate(kept);
                    if !out.is_empty() && !out.ends_with(breaks) {
                        out.push_str(breaks);
                    }
                }
                Piece::Text(text, _) if text.trim().is_empty() => {
                    if !out.is_empty() && !out.ends_with([' ', '\n']) {
                        out.push(' ');
                    }
                }
                Piece::Text(text, look) | Piece::Markdown(text, look) => {
                    // A space before the text goes before the marks that open on it.
                    let text = match text.strip_prefix(' ') {
                        Some(rest) => {
                            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                                out.push(' ');
                            }
                            rest
                        }
                        None => text,
                    };
                    let mut want = look.marks(base, self.usual());
                    // Around punctuation alone against a letter no star would open or close, so
                    // a book's goes along with the text before it.
                    if self.book.is_some() && !text.contains(char::is_alphanumeric) {
                        want[6..].copy_from_slice(&open[6..]);
                    }
                    mark::<S>(&mut out, &mut open, want);
                    let written = out.len();
                    match piece {
                        Piece::Text(..) if look.caps && !base.caps => {
                            S::escape(&mut out, &text.to_uppercase());
                        }
                        Piece::Text(..) => S::escape(&mut out, text),
                        // Two formulas side by side are two.
                        _ if text.starts_with('$') && out.ends_with('$') => {
                            out.push_str(&format!(" {text}"));
                        }
                        _ => out.push_str(text),
                    }
                    if self.math && matches!(piece, Piece::Text(..)) {
                        let text = out.split_off(written);
                        out.push_str(&escape_dollars(&text));
                    }
                    // A mark is no link's text and no footnote's start.
                    let marked = self.book.is_some()
                        && out[written..].starts_with(['(', ':'])
                        && (out[..written].strip_suffix(']')).is_some_and(|out| {
                            (out.trim_end_matches(|c: char| c.is_ascii_digit())).ends_with("[^")
                        });
                    if marked {
                        out.insert(written, '\\');
                    }
                }
            }
        }
        mark::<S>(&mut out, &mut open, [false; 8]);
        out.trim_end_matches(breaks).trim().to_string()
    }
}

/// List items, `- ` or numbered from `start` as Markdown and org write them, each item's blocks
/// joined tight.
fn items(items: Vec<Vec<Block>>, start: Option<u64>) -> String {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let marker = match start {
            Some(start) => format!("{}. ", start + i as u64),
            None => "- ".to_string(),
        };
        let pad = " ".repeat(marker.len());
        let body = join(item, true);
        let mut lines = body.lines();
        let mut md = format!("{marker}{}", lines.next().unwrap_or_default());
        for line in lines {
            md.push('\n');
            if !line.is_empty() {
                md.push_str(&pad);
                md.push_str(line);
            }
        }
        out.push(md.trim_end().to_string());
    }
    out.join("\n")
}

/// Close the marks `open` has that `want` has not, from the innermost, and open the ones it
/// lacks. A closing mark goes before the spaces it follows, so that it still closes.
// ponytail: a mark between punctuation and a letter (`**Note:**text`) neither opens nor closes
// in CommonMark and shows its stars, nor one against a letter in org (`*a*s`); CommonMark's
// flanking rules decide where `<b>` would do.
fn mark<S: Syntax>(out: &mut String, open: &mut [bool; 8], want: [bool; 8]) {
    // Everything inside a mark that closes closes with it, and opens again after it.
    if let Some(first) = (0..8).find(|&i| open[i] && !want[i]) {
        let kept = out.trim_end_matches(' ').len();
        let spaces = out.split_off(kept);
        for i in (first..8).rev() {
            if open[i] {
                out.push_str(S::MARKS[i].1);
                open[i] = false;
            }
        }
        out.push_str(&spaces);
    }
    for i in 0..8 {
        if want[i] && !open[i] {
            out.push_str(S::MARKS[i].0);
            open[i] = true;
        }
    }
}

/// Add HTML text to `line`, its whitespace collapsed as a browser shows it: no space at the start
/// of a line, nor two in a row.
fn push_text(line: &mut Vec<Piece>, text: &str, look: Look) {
    let at_start = match line.last() {
        None | Some(Piece::Break | Piece::Start(_)) => true,
        Some(Piece::Text(last, _)) => last.ends_with(' '),
        Some(Piece::Markdown(..)) => false,
    };
    let mut collapsed = String::with_capacity(text.len());
    let mut space = at_start;
    for c in text.chars() {
        // A non-breaking space reads as one, as the text a browser copies has it.
        if c.is_ascii_whitespace() || c == '\u{a0}' {
            if !space {
                collapsed.push(' ');
            }
            space = true;
        } else {
            collapsed.push(c);
            space = false;
        }
    }
    if collapsed.is_empty() {
        return;
    }
    match line.last_mut() {
        Some(Piece::Text(last, last_look)) if *last_look == look => last.push_str(&collapsed),
        _ => line.push(Piece::Text(collapsed, look)),
    }
}

/// Whether a formula is in `e`.
pub(crate) fn holds_math(e: &Element) -> bool {
    e.children.iter().any(|node| match node {
        Node::Element(e) => holds_math(e),
        Node::Formula(..) => true,
        _ => false,
    })
}

/// `md` with a slash before each dollar that has none, so none starts a formula where another
/// ends one.
fn escape_dollars(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut slashed = false;
    for c in md.chars() {
        if c == '$' && !slashed {
            out.push('\\');
        }
        slashed = c == '\\' && !slashed;
        out.push(c);
    }
    out
}

/// The rows of `table`, in its head, bodies and foot or straight in it, and its caption.
fn collect_rows<'a>(
    table: &'a Element,
    rows: &mut Vec<Vec<&'a Element>>,
    caption: &mut Vec<&'a Element>,
) {
    for node in &table.children {
        let Node::Element(e) = node else { continue };
        match e.name.as_str() {
            "tr" => rows.push(
                (e.children.iter())
                    .filter_map(|n| match n {
                        Node::Element(cell) if matches!(cell.name.as_str(), "td" | "th") => {
                            Some(cell)
                        }
                        _ => None,
                    })
                    .collect(),
            ),
            "thead" | "tbody" | "tfoot" => collect_rows(e, rows, caption),
            "caption" => caption.push(e),
            _ => {}
        }
    }
}

/// `code` as inline code, between backticks one more than its longest run, with a space inside
/// each where it starts or ends with one, or with a space at both ends, which would be taken off.
fn code_span(code: &str) -> String {
    let ticks = "`".repeat(longest_run(code, '`') + 1);
    let spaced = code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty();
    let pad = match code.starts_with('`') || code.ends_with('`') || spaced {
        true => " ",
        false => "",
    };
    format!("{ticks}{pad}{code}{pad}{ticks}")
}

/// Markdown rendered on its own and put straight after markup that is no space (a link's `[`, a
/// picture's `![`, a cell's `<br>`), where a `$` it starts with could close a formula. One that
/// starts a formula itself, which text's own dollars never do ([`escape`]), stays.
pub(crate) fn after_markup(md: &str) -> String {
    let closes = |(i, _): &(usize, &str)| *i > 0 && !md[..*i].ends_with([' ', '\\', '\n']);
    match md.starts_with('$') && !md.match_indices('$').any(|m| closes(&m)) {
        true => format!("\\{md}"),
        false => md.to_string(),
    }
}

/// The most `c` in a row in `s`.
fn longest_run(s: &str, c: char) -> usize {
    let (mut longest, mut run) = (0, 0);
    for x in s.chars() {
        run = if x == c { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// A cell's Markdown with its pipes escaped, a table splitting its row at every one that is not,
/// inside code too.
pub(crate) fn escape_pipes(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut slashes = 0;
    for c in md.chars() {
        if c == '|' && slashes % 2 == 0 {
            out.push('\\');
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out
}

/// Add `text` to `out` escaped where it would read as markup: by itself (`` ` ``, `[`, `]`), by
/// its neighbours (`*`, `_` and `~` that could open or close emphasis or a strikethrough, a `$`
/// that could close a formula, `<` before a tag, `&` before a reference, `\` before punctuation),
/// or at the start of a line (a heading's `#`, a quote's `>`, a list's marker, a rule).
pub(crate) fn escape(out: &mut String, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let mut line_start = out.is_empty() || out.ends_with('\n');
    // `1.` or `1)` and a space start a numbered list.
    let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
    let number = line_start
        && (1..=9).contains(&digits)
        && matches!(chars.get(digits), Some('.' | ')'))
        && chars.get(digits + 1).is_none_or(|c| c.is_whitespace());
    for (i, &c) in chars.iter().enumerate() {
        if number && i == digits {
            out.push('\\');
        }
        let prev = match i {
            0 => out.chars().next_back(),
            _ => Some(chars[i - 1]),
        };
        let next = chars.get(i + 1).copied();
        // At the start of the text there is nothing before, and past its end there may be
        // anything: what follows is judged as the worst it could be.
        let space_before = prev.is_none_or(char::is_whitespace);
        let space_after = next.is_some_and(char::is_whitespace);
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let escaped = match c {
            '`' | '[' | ']' => true,
            '\\' => next.is_none_or(|n| n.is_ascii_punctuation()),
            '*' | '~' => line_start || !(space_before && space_after),
            '_' => !(space_before && space_after) && !(word(prev) && word(next)),
            // pulldown-cmark closes a formula at a `$` after anything but a space, so with every
            // such `$` escaped none opens either, and a price (`$5 and $10`) keeps its own.
            '$' => !space_before,
            '<' => next.is_none_or(|n| n.is_ascii_alphabetic() || "/!?".contains(n)),
            '&' => next.is_some_and(|n| n.is_ascii_alphanumeric() || n == '#'),
            '#' if line_start => next.is_none_or(|n| n == ' ' || n == '#'),
            '>' if line_start => true,
            '-' | '+' | '=' if line_start => next.is_none_or(|n| n.is_whitespace() || n == c),
            _ => false,
        };
        if escaped {
            out.push('\\');
        }
        out.push(c);
        line_start = false;
    }
}
