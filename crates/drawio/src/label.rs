//! Convert plain and HTML labels into drawing [`Run`]s and editable Markdown.
//!
//! HTML parsing tolerates malformed markup as text. The editor supports bold, italic,
//! underline, bullets and formulas; [`markdown_to_html`] emits only tags that
//! [`html_to_runs`] can read back.

use crate::html::{Tag, attributes, html_char};
use crate::model::attr;
use crate::scene::{Align, DEFAULT_FONTSIZE, VAlign};
use crate::style::Color;
use crate::table::{SLOTS, Table};

/// How a run of text looks where it differs from the label's font. `None` keeps the font's.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// In the monospace face, as `code` is.
    pub mono: bool,
    pub color: Option<Color>,
    /// In page units (CSS pixels).
    pub size: Option<f64>,
}

/// One piece of a label, in reading order.
#[derive(Debug, Clone, PartialEq)]
pub enum Run {
    Text {
        text: String,
        marks: Marks,
    },
    /// TeX between `\(`…`\)` (inline) or `$$`…`$$` (display), delimiters stripped. Only produced
    /// when the page has math switched on.
    Math {
        tex: String,
        display: bool,
    },
    /// A line break: `<br>`, the edge of a block, or `\n` in a plain label.
    Break,
    /// The runs from here on are a block set another way than those before; one with nothing
    /// after it is the margin the label ends with.
    Block(Block),
}

/// How a block of an HTML label is set, as a browser's own style sheet and its inline style
/// have it, in page units.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Block {
    /// The room above it: the largest of the margins that meet there, as they collapse in CSS.
    pub above: f64,
    /// How far in its lines start, by the lists and the left margins it stands in.
    pub indent: f64,
    /// How far before the label's right edge they end, by the right margins.
    pub right: f64,
    /// Its own `text-align`; `None` for the label's.
    pub align: Option<Align>,
    /// A list item's marker, which stands left of its first line, and its look; an empty one
    /// under `list-style-type: none`.
    pub marker: Option<(String, Marks)>,
    /// A `<pre>`: only its own newlines break its lines.
    pub pre: bool,
    /// An `<hr>`, which has no text.
    pub rule: Option<Rule>,
    /// A `<table>`, whose text is its cells'.
    pub table: Option<Box<Table>>,
}

/// An `<hr>`'s upper and lower line, each so high in its colour.
pub type Rule = [(f64, Color); 2];

/// A block set as the label is.
pub static PLAIN: Block = Block {
    above: 0.0,
    indent: 0.0,
    right: 0.0,
    align: None,
    marker: None,
    pre: false,
    rule: None,
    table: None,
};

/// A label's or a cell's blocks, each with the runs of its lines.
pub fn blocks(runs: &[Run]) -> Vec<(&Block, &[Run])> {
    let mut blocks = Vec::new();
    let mut rest = runs;
    while let Some(first) = rest.first() {
        let block = match first {
            Run::Block(block) => {
                rest = &rest[1..];
                block
            }
            _ => &PLAIN,
        };
        let next = rest.iter().position(|run| matches!(run, Run::Block(_)));
        let (lines, after) = rest.split_at(next.unwrap_or(rest.len()));
        // The break that ends its last line ends the block.
        let lines = match (lines, after) {
            ([lines @ .., Run::Break], [_, ..]) => lines,
            _ => lines,
        };
        blocks.push((block, lines));
        rest = after;
    }
    blocks
}

/// The formulas of `runs`, those in a table's cells among them.
pub fn formulas(runs: &[Run]) -> Vec<&str> {
    let mut found = Vec::new();
    for run in runs {
        match run {
            Run::Math { tex, .. } => found.push(tex.as_str()),
            Run::Block(Block {
                table: Some(table), ..
            }) => found.extend(table.cells.iter().flat_map(|cell| formulas(&cell.runs))),
            _ => {}
        }
    }
    found
}

/// [`html_runs`] at draw.io's own font size, for what a label says alone: a table is lines of
/// text, a row a line and its cells a space apart.
pub fn html_to_runs(html: &str, math: bool) -> Vec<Run> {
    read(html, DEFAULT_FONTSIZE, math, false, false).unwrap_or_default()
}

/// An HTML label (`html=1`) in a font of `size` as runs. `math` is the page's `math` switch.
///
/// Bold, italic, underline, the monospace face, colour and size come from the tags and inline
/// styles that set them; `<br>` and the edges of blocks break lines, and a list, a paragraph, a
/// heading and a block with a margin or an alignment of its own start a [`Block`]. Everything else
/// (font family, links, sub- and superscript) is ignored and its text kept. Whitespace collapses as
/// CSS `white-space: normal` has it, and there is no break at either end. A table is a [`Block`],
/// but one in another's cell and any in a label whose tables are too large to lay out ([`SLOTS`])
/// is lines of text. Beside a table, a paragraph or a `<div>` with a background, a border or a
/// padding is a table of that one cell, where none has a table in it.
pub fn html_runs(html: &str, size: f64, math: bool) -> Vec<Run> {
    read(html, size, math, true, html.contains("<table"))
        .or_else(|| read(html, size, math, true, false))
        .or_else(|| read(html, size, math, false, false))
        .unwrap_or_default()
}

/// [`html_runs`], its tables and its `boxes`, the blocks set as one, laid out where that is said,
/// and `None` where one is too large or a table stands in a box.
fn read(html: &str, size: f64, math: bool, tables: bool, boxes: bool) -> Option<Vec<Run>> {
    let plain = Marks::default();
    let mut page = Flow {
        size,
        math,
        tables,
        boxes,
        ..Flow::default()
    };
    let mut rest = html;
    while let Some((c, len)) = html_char(rest) {
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
        } else if let Some((tag, after)) = Tag::read(rest) {
            rest = after;
            let name = tag.name.as_str();
            if tag.close {
                // The nearest open element of that name ends, and whatever was opened inside
                // it; a close tag that matches none is ignored.
                if let Some(i) = page.ended(name) {
                    page.close(i);
                }
            } else if name == "br" {
                page.begin();
                line_break(&mut page.lines.runs);
            } else if name == "hr" {
                page.open(&tag);
                page.begin();
                page.close(page.open.len() - 1);
            } else if name == "script" || name == "style" {
                // Code, not text: skip to the close tag, which is then ignored as unmatched.
                let end = rest.to_ascii_lowercase().find(&format!("</{name}"));
                rest = &rest[end.unwrap_or(rest.len())..];
            } else {
                page.open(&tag);
                // The newline a `<pre>` starts with is none of its text.
                if name == "pre" {
                    rest = rest.strip_prefix('\n').unwrap_or(rest);
                }
            }
        } else {
            let pre = page.open.last().is_some_and(|e| e.block.pre);
            if pre || !c.is_ascii_whitespace() {
                page.begin();
            }
            let marks = page.open.last().map_or(&plain, |e| &e.marks);
            match pre {
                true if c == '\n' => line_break(&mut page.lines.runs),
                true => append(&mut page.lines.runs, c.encode_utf8(&mut [0; 4]), marks),
                false => collapse(&mut page.lines.runs, c, marks),
            }
            rest = &rest[len..];
        }
        if page.past {
            return None;
        }
    }
    page.close(0);
    (!page.past).then(|| page.lines.finish(math))
}

/// What an element is of the table being laid out, those it can hold after it.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Part {
    Table,
    Group,
    Row,
    Cell,
}

impl Part {
    fn of(name: &str) -> Option<Part> {
        Some(match name {
            "table" | "-box" => Part::Table,
            "thead" | "tbody" | "tfoot" => Part::Group,
            "tr" => Part::Row,
            "td" | "th" | "-in" => Part::Cell,
            _ => return None,
        })
    }
}

/// An open element: how the text in it is set, the margin below it, and for a list its
/// `list-style-type` and the number of its last item.
struct Element {
    name: String,
    marks: Marks,
    block: Block,
    below: f64,
    list: Option<(String, i64)>,
    part: Option<Part>,
    /// Where a cell in it has its text.
    valign: VAlign,
}

/// The runs of a label or of a cell so far, and at the edge of a block what the text to come
/// starts with.
#[derive(Default)]
struct Lines {
    runs: Vec<Run>,
    edge: bool,
    above: f64,
    marker: Option<(String, Marks)>,
    /// How the last run is set, but for what is above and before it.
    set: Block,
    /// Whether that is a table, which no text goes on from.
    apart: bool,
}

/// An HTML label as it is read: the elements open, innermost last, and the lines the text goes
/// in, a cell's while one is open.
#[derive(Default)]
struct Flow {
    /// The label's font size.
    size: f64,
    math: bool,
    /// Whether tables are laid out.
    tables: bool,
    boxes: bool,
    /// The rows times columns of those so far, and whether they cannot all be.
    slots: usize,
    past: bool,
    open: Vec<Element>,
    lines: Lines,
    table: Option<Reading>,
}

/// A table being laid out: its place among the elements open, and while a cell is open the
/// cell's, with the lines the table stands in.
struct Reading {
    table: Table,
    at: usize,
    cell: Option<(usize, Lines)>,
}

impl Lines {
    /// The edge of a block with `margin` there: what comes starts on a line of its own.
    fn edge(&mut self, margin: f64) {
        if matches!(self.runs.last(), Some(Run::Text { .. } | Run::Block(_))) {
            line_break(&mut self.runs);
        }
        self.edge = true;
        self.above = self.above.max(margin);
    }

    /// Its runs, with no break at either end, and the margin they end with.
    fn finish(self, math: bool) -> Vec<Run> {
        let (mut runs, above) = (self.runs, self.above);
        trim_line_end(&mut runs);
        while runs.last() == Some(&Run::Break) {
            runs.pop();
        }
        if above > 0.0 && !runs.is_empty() {
            runs.push(Run::Block(Block {
                above,
                ..Block::default()
            }));
        }
        let leading = runs.iter().take_while(|run| **run == Run::Break).count();
        runs.drain(..leading);
        if math { find_math(runs) } else { runs }
    }
}

impl Flow {
    /// The block the text to come stands in, where that is set another way than what is before.
    fn begin(&mut self) {
        let lines = &mut self.lines;
        if !std::mem::take(&mut lines.edge) {
            return;
        }
        let set = self.open.last().map(|e| e.block.clone());
        let set = set.unwrap_or_default();
        let block = Block {
            above: std::mem::take(&mut lines.above),
            marker: lines.marker.take(),
            ..set.clone()
        };
        if block != lines.set || block.rule.is_some() || std::mem::take(&mut lines.apart) {
            lines.set = set;
            lines.runs.push(Run::Block(block));
        }
    }

    /// The open element the end tag `name` ends. In a table it ends none the table stands in, and
    /// in a cell none but the cell's own and the table's parts.
    fn ended(&self, name: &str) -> Option<usize> {
        let within = match &self.table {
            // A box ends with the block it is in.
            Some(Reading { at, cell, .. })
                if Part::of(name).is_none() && self.open[*at].name == "table" =>
            {
                cell.as_ref().map_or(*at, |(at, _)| *at) + 1
            }
            _ => 0,
        };
        let i = self.open[within..].iter().rposition(|e| e.name == name)?;
        Some(within + i)
    }

    /// What `name` is of the table being laid out, once what it ends there is closed: a cell ends
    /// the cell before it and a row that row. `None` for another element, and for those of a table
    /// in one of its cells.
    fn part(&mut self, name: &str) -> Option<Part> {
        let part = Part::of(name)?;
        let Some(at) = self.table.as_ref().map(|reading| reading.at + 1) else {
            return (self.tables && part == Part::Table).then_some(part);
        };
        if self.open[at - 1].name == "-box" && name != "-in" {
            self.past |= part == Part::Table;
            return None;
        }
        if part == Part::Table || self.open[at..].iter().any(|e| e.name == "table") {
            return None;
        }
        let ends = |e: &Element| e.part.is_some_and(|open| open >= part);
        if let Some(i) = self.open[at..].iter().position(ends) {
            self.close(at + i);
        }
        Some(part)
    }

    fn open(&mut self, tag: &Tag<'_>) {
        let (name, size) = (tag.name.as_str(), self.size);
        let part = self.part(name);
        let boxed = self.boxes
            && self.table.is_none()
            && matches!(name, "div" | "p")
            && ["background", "border", "padding"]
                .iter()
                .any(|look| tag.attrs.contains(look));
        let (mut marks, mut block) = (self.open.last())
            .map(|e| (e.marks.clone(), e.block.clone()))
            .unwrap_or_default();
        // Chromium's own style sheet (`html.css`): a heading's size in the one around it, and in
        // its own the margin above and below a block, none for a list in a list.
        let depth = self.open.iter().filter(|e| e.list.is_some()).count();
        let (times, margin) = match name {
            "p" | "blockquote" | "pre" => (1.0, 1.0),
            "hr" => (1.0, 0.5),
            "ul" | "ol" if depth == 0 => (1.0, 1.0),
            "h1" => (2.0, 0.67),
            "h2" => (1.5, 0.83),
            "h3" => (1.17, 1.0),
            "h4" => (1.0, 1.33),
            "h5" => (0.83, 1.67),
            "h6" => (0.67, 2.33),
            _ => (1.0, 0.0),
        };
        if times != 1.0 {
            marks.size = Some(marks.size.unwrap_or(size) * times);
        }
        marks.bold |= part.is_some() && name == "th";
        tag.apply(&mut marks);
        let em = marks.size.unwrap_or(size);
        let (mut below, mut list) = (margin * em, None);
        let mut valign = self.open.last().map(|e| e.valign).unwrap_or_default();
        if part.is_none() && Part::of(name) == Some(Part::Cell) {
            collapse(&mut self.lines.runs, ' ', &marks);
        }
        if is_block(name) || part.is_some() {
            let attrs = attributes(tag.attrs);
            let is_list = matches!(name, "ul" | "ol");
            let side = if name == "blockquote" { 40.0 } else { 0.0 };
            let (mut above, mut left, mut right) = (below, side, side);
            let mut padding = if is_list { 40.0 } else { 0.0 };
            // A table's own says where it stands.
            let mut align = (attr(&attrs, "align").filter(|_| part != Some(Part::Table)))
                .map(str::to_ascii_lowercase);
            let mut upright = attr(&attrs, "valign").map(str::to_ascii_lowercase);
            let mut kind = attr(&attrs, "type").map(str::to_string);
            for (property, value) in declarations(attr(&attrs, "style").unwrap_or_default()) {
                // Top, right, bottom and left, one left out as the one across from it.
                let sides: Vec<f64> = value.split(' ').filter_map(|v| length(v, em)).collect();
                match (property.as_str(), sides.first()) {
                    ("margin", Some(&top)) => {
                        above = top;
                        right = *sides.get(1).unwrap_or(&top);
                        below = *sides.get(2).unwrap_or(&top);
                        left = *sides.get(3).or(sides.get(1)).unwrap_or(&top);
                    }
                    ("margin-top", Some(&v)) => above = v,
                    ("margin-bottom", Some(&v)) => below = v,
                    ("margin-left", Some(&v)) => left = v,
                    ("padding-left", Some(&v)) => padding = v,
                    ("text-align", _) => align = Some(value),
                    ("vertical-align", _) => upright = Some(value),
                    ("list-style-type" | "list-style", _) => {
                        kind = value.split(' ').next().map(str::to_string);
                    }
                    _ => {}
                }
            }
            block.align = match align.as_deref() {
                Some("left" | "start" | "justify") => Some(Align::Left),
                Some("center") => Some(Align::Center),
                Some("right" | "end") => Some(Align::Right),
                _ => block.align,
            };
            valign = match upright.as_deref() {
                Some("top" | "baseline") => VAlign::Top,
                Some("middle") => VAlign::Middle,
                Some("bottom") => VAlign::Bottom,
                _ => valign,
            };
            if part.is_none_or(|part| part == Part::Table) {
                block.indent += left + if boxed { 0.0 } else { padding };
                block.right += right;
                self.lines.edge(above);
            }
            block.pre |= name == "pre";
            block.rule = (name == "hr").then(|| rule(&attrs));
            let number = |name| Some(i64::from(attr(&attrs, name)?.parse::<i32>().ok()?));
            if let Some(part) = part {
                self.lay(part, &attrs, em, marks.color, block.align, valign);
                if part == Part::Cell {
                    block = Block::default();
                }
            } else if is_list {
                let own = match name {
                    "ol" => "decimal",
                    _ => ["disc", "circle", "square"][depth.min(2)],
                };
                let start = number("start").unwrap_or(1);
                list = Some((kind.unwrap_or_else(|| own.to_string()), start - 1));
            } else if name == "li" {
                let list = self.open.iter_mut().rev().find_map(|e| e.list.as_mut());
                let (of, n) = list.map_or(("disc", 0), |(kind, n)| {
                    *n = number("value").unwrap_or(*n + 1);
                    (kind, *n)
                });
                let marker = marker(kind.as_deref().unwrap_or(of), n);
                self.lines.marker = Some((marker, marks.clone()));
            }
        }
        self.open.push(Element {
            name: tag.name.clone(),
            marks,
            block,
            below,
            list,
            part,
            valign,
        });
        if boxed {
            // Named as no tag is.
            let attrs = "width=100% cellpadding=0 cellspacing=0";
            for (name, attrs) in [("-box", attrs), ("-in", tag.attrs)] {
                self.open(&Tag {
                    name: name.to_string(),
                    close: false,
                    attrs,
                });
            }
        }
    }

    /// Open `part` of the table being laid out, or that table, its text of `color` at font size
    /// `em` and set as `align` and `valign` say.
    fn lay(
        &mut self,
        part: Part,
        attrs: &[(String, String)],
        em: f64,
        color: Option<Color>,
        align: Option<Align>,
        valign: VAlign,
    ) {
        if part == Part::Table {
            self.table = Some(Reading {
                table: Table::open(attrs, em, color),
                at: self.open.len(),
                cell: None,
            });
        }
        let Some(Reading { table, cell, .. }) = &mut self.table else {
            return;
        };
        match part {
            Part::Table | Part::Group => {}
            Part::Row => table.open_row(attrs, em, color),
            Part::Cell => {
                table.open_cell(attrs, em, color, align, valign);
                self.past |= table.cells.len() > SLOTS;
                *cell = Some((self.open.len(), std::mem::take(&mut self.lines)));
            }
        }
    }

    /// The elements from the `i`th in end, the innermost first.
    fn close(&mut self, i: usize) {
        while self.open.len() > i {
            // An empty list item is a line with its marker, and one with a table has it there.
            let part = self.open.last().and_then(|e| e.part);
            if part.is_none() && self.lines.marker.is_some() {
                self.begin();
            }
            let Some(element) = self.open.pop() else {
                return;
            };
            match element.part {
                Some(Part::Table) => self.close_table(element),
                Some(Part::Cell) => self.close_cell(),
                Some(_) => {}
                None if is_block(&element.name) => self.lines.edge(element.below),
                None => {}
            }
        }
    }

    /// The lines read since the cell opened are its text, and those the table stands in go on.
    fn close_cell(&mut self) {
        let Some(Reading { table, cell, .. }) = &mut self.table else {
            return;
        };
        let (Some((_, outer)), Some(cell)) = (cell.take(), table.cells.last_mut()) else {
            return;
        };
        let lines = std::mem::replace(&mut self.lines, outer);
        let breaks = lines.runs.iter().filter(|run| **run == Run::Break).count();
        cell.runs = lines.finish(self.math);
        // Breaks alone are each a line, as in a row left empty to be filled in.
        if cell.runs.is_empty() && breaks > 0 {
            let empty = Run::Text {
                text: String::new(),
                marks: Marks::default(),
            };
            cell.runs = vec![Run::Break; breaks];
            cell.runs[0] = empty;
        }
    }

    /// The table is a block below the text in it that is in no cell, which a browser puts there.
    fn close_table(&mut self, element: Element) {
        let table = self.table.take().map(|reading| reading.table);
        self.lines.edge(0.0);
        if let Some(table) = table.filter(|table| !table.cells.is_empty()) {
            let Some(table) = table.settled() else {
                self.past = true;
                return;
            };
            self.slots += table.slots();
            self.past |= self.slots > SLOTS;
            let lines = &mut self.lines;
            lines.runs.push(Run::Block(Block {
                above: std::mem::take(&mut lines.above),
                marker: lines.marker.take(),
                table: Some(Box::new(table)),
                ..element.block
            }));
            lines.apart = true;
        }
        self.lines.edge(element.below);
    }
}

/// The marker of the item `n` of a list of `kind`, a `list-style-type` or an `<ol type>`.
fn marker(kind: &str, n: i64) -> String {
    let number = match kind {
        "none" => return String::new(),
        "disc" => return DISC.to_string(),
        "circle" => return CIRCLE.to_string(),
        "square" => return SQUARE.to_string(),
        "a" | "lower-alpha" | "lower-latin" if n > 0 => letters(n),
        "A" | "upper-alpha" | "upper-latin" if n > 0 => letters(n).to_ascii_uppercase(),
        "i" | "lower-roman" if (1..4000).contains(&n) => roman(n),
        "I" | "upper-roman" if (1..4000).contains(&n) => roman(n).to_ascii_uppercase(),
        _ => n.to_string(),
    };
    format!("{number}. ")
}

/// `n` counted in letters: `z` is 26 and `aa` 27.
fn letters(mut n: i64) -> String {
    let mut out = String::new();
    while n > 0 {
        n -= 1;
        out.insert(0, char::from(b'a' + (n % 26) as u8));
        n /= 26;
    }
    out
}

fn roman(mut n: i64) -> String {
    let signs = [
        "m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i",
    ];
    let worth = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
    let mut out = String::new();
    for (sign, worth) in signs.iter().zip(worth) {
        while n >= worth {
            out.push_str(sign);
            n -= worth;
        }
    }
    out
}

/// The lines of an `<hr>`: in Chromium a gray border a pixel wide, inset, of which `size="1"`
/// leaves the upper line (`HTMLHRElement`), or the solid one its style gives it.
fn rule(attrs: &[(String, String)]) -> Rule {
    let gray = |v| Color::rgb(v, v, v);
    let lower = if attr(attrs, "size") == Some("1") {
        0.0
    } else {
        1.0
    };
    let mut rule = [(1.0, gray(154)), (lower, gray(238))];
    for (property, value) in declarations(attr(attrs, "style").unwrap_or_default()) {
        let Some((width, color)) = value.split_once("solid") else {
            continue;
        };
        let color = Color::parse(color.trim()).unwrap_or(gray(128));
        match property.as_str() {
            "border" => rule = [(length(width.trim(), 0.0).unwrap_or(3.0), color); 2],
            "border-style" => rule = rule.map(|(high, _)| (high, color)),
            _ => {}
        }
    }
    rule
}

/// The markers a browser draws as shapes, each a character here.
pub const DISC: char = '•';
pub const CIRCLE: char = '◦';
pub const SQUARE: char = '▪';

/// The declarations of an inline `style`, names and values lowercased.
pub(crate) fn declarations(style: &str) -> impl Iterator<Item = (String, String)> {
    style.split(';').filter_map(|declaration| {
        let (property, value) = declaration.split_once(':')?;
        let tidy = |s: &str| s.trim().to_ascii_lowercase();
        Some((tidy(property), tidy(value)))
    })
}

/// A CSS length in pixels at font size `em`; a negative one is none, and one without a unit, which
/// only a zero may be.
pub(crate) fn length(value: &str, em: f64) -> Option<f64> {
    let units = [("em", em), ("px", 1.0), ("pt", 4.0 / 3.0), ("", 0.0)];
    let (number, scale) =
        (units.iter()).find_map(|(unit, scale)| Some((value.strip_suffix(unit)?, scale)))?;
    let n: f64 = number.trim().parse().ok()?;
    n.is_finite().then(|| n.max(0.0) * scale)
}

/// Split HTML into original markup and text chunks (`true` marks text) so label
/// rewrites preserve tags (`crate::text::edit_labels`). Scripts and styles, including
/// their contents, count as markup.
pub(crate) fn html_pieces(html: &str) -> Vec<(bool, &str)> {
    let mut pieces: Vec<(bool, &str)> = Vec::new();
    let (mut rest, mut text_from) = (html, 0);
    let at = |rest: &str| html.len() - rest.len();
    while let Some((_, len)) = html_char(rest) {
        let markup_end = if let Some(comment) = rest.strip_prefix("<!--") {
            Some(
                comment
                    .find("-->")
                    .map_or(html.len(), |end| at(comment) + end + 3),
            )
        } else if let Some((tag, after)) = Tag::read(rest) {
            let name = tag.name.as_str();
            let end = match (tag.close, name == "script" || name == "style") {
                (false, true) => after
                    .to_ascii_lowercase()
                    .find(&format!("</{name}"))
                    .map_or(html.len(), |end| at(after) + end),
                _ => at(after),
            };
            Some(end)
        } else {
            None
        };
        match markup_end {
            Some(end) => {
                let start = at(rest);
                if start > text_from {
                    pieces.push((true, &html[text_from..start]));
                }
                pieces.push((false, &html[start..end]));
                text_from = end;
                rest = &html[end..];
            }
            None => rest = &rest[len..],
        }
    }
    if text_from < html.len() {
        pieces.push((true, &html[text_from..]));
    }
    pieces
}

/// A plain label as runs: one text run per line.
pub fn plain_to_runs(text: &str, math: bool) -> Vec<Run> {
    let mut runs = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            runs.push(Run::Break);
        }
        if !line.is_empty() {
            runs.push(Run::Text {
                text: line.to_string(),
                marks: Marks::default(),
            });
        }
    }
    if math { find_math(runs) } else { runs }
}

/// Runs as the Markdown the label editor shows: `**bold**`, `*italic*`, `<u>underline</u>`,
/// `- ` bullets and formulas as written. Colour, size and the monospace face are left out, so a
/// label edited as Markdown loses them.
pub fn runs_to_markdown(runs: &[Run]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(run) = runs.get(i) {
        i += 1;
        match run {
            Run::Text { text, marks } => {
                // Text that differs only in what is left out is one span here.
                let look = |m: &Marks| (m.bold, m.italic, m.underline);
                let mut text = text.clone();
                while let Some(Run::Text {
                    text: more,
                    marks: m,
                }) = runs.get(i)
                    && look(m) == look(marks)
                {
                    text.push_str(more);
                    i += 1;
                }
                emphasize(&mut out, &text, marks);
            }
            Run::Math {
                tex,
                display: false,
            } => out.push_str(&format!("\\({tex}\\)")),
            Run::Math { tex, display: true } => out.push_str(&format!("$${tex}$$")),
            Run::Break => out.push('\n'),
            Run::Block(block) if block.marker.is_some() => out.push_str("- "),
            Run::Block(_) => {}
        }
    }
    out
}

/// A cell's label as Markdown for editing, whichever form it is stored in.
pub fn to_markdown(label: &str, html: bool) -> String {
    if html {
        runs_to_markdown(&html_to_runs(label, true))
    } else {
        runs_to_markdown(&plain_to_runs(label, true))
    }
}

/// Convert editor Markdown to HTML (`html=1`): lines become `<br>`, `- ` and `* `
/// items become lists, emphasis becomes `<b>`/`<i>`, and `<u>` and formulas pass
/// through. Everything else is text. Emit only `<b>`, `<i>`, `<u>`, `<br>`, `<ul>` and
/// `<li>` so [`html_to_runs`] can reproduce the edited label.
pub fn markdown_to_html(md: &str) -> String {
    let lines = md_lines(md);
    let mut html = String::new();
    for (i, (bullet, line)) in lines.iter().enumerate() {
        let before = i.checked_sub(1).map(|j| &lines[j]);
        match (before.is_some_and(|(b, _)| *b), *bullet) {
            (true, true) => {}
            (true, false) => html.push_str("</ul>"),
            (false, true) => {
                // A list starts on its own line, but an empty line before it needs its break.
                if before.is_some_and(|(_, text)| text.is_empty()) {
                    html.push_str("<br>");
                }
                html.push_str("<ul>");
            }
            (false, false) if i > 0 => html.push_str("<br>"),
            (false, false) => {}
        }
        if *bullet {
            html.push_str(&format!("<li>{line}</li>"));
        } else {
            html.push_str(line);
        }
    }
    if lines.last().is_some_and(|(bullet, _)| *bullet) {
        html.push_str("</ul>");
    }
    html
}

impl Tag<'_> {
    /// Change `marks` as the element changes the look of its text.
    pub fn apply(&self, marks: &mut Marks) {
        let attrs = attributes(self.attrs);
        match self.name.as_str() {
            "b" | "strong" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => marks.bold = true,
            "i" | "em" => marks.italic = true,
            "u" => marks.underline = true,
            "code" | "kbd" | "pre" | "samp" | "tt" => marks.mono = true,
            "font" => {
                if let Some(color) = attr(&attrs, "color").and_then(Color::parse) {
                    marks.color = Some(color);
                }
                if let Some(size) = attr(&attrs, "size").and_then(font_size) {
                    marks.size = Some(size);
                }
            }
            _ => {}
        }
        // An inline style wins over the tag, as in a browser.
        if let Some(style) = attr(&attrs, "style") {
            marks.style(style);
        }
    }
}

/// The elements that sit on lines of their own.
fn is_block(name: &str) -> bool {
    matches!(name.as_bytes(), [b'h', b'1'..=b'6'])
        || [
            "div",
            "p",
            "ul",
            "ol",
            "li",
            "tr",
            "blockquote",
            "pre",
            "hr",
        ]
        .contains(&name)
}

impl Marks {
    /// The declarations of an inline `style` that change how text looks; the rest (background,
    /// font family, alignment) are ignored.
    pub fn style(&mut self, style: &str) {
        for (property, value) in declarations(style) {
            match property.as_str() {
                "font-size" => self.size = css_px(&value).or(self.size),
                "color" => self.color = Color::parse(&value).or(self.color),
                "font-weight" => {
                    self.bold = match value.as_str() {
                        "bold" | "bolder" => true,
                        "normal" | "lighter" => false,
                        n => n.parse::<f64>().map_or(self.bold, |weight| weight >= 600.0),
                    }
                }
                "font-style" => {
                    self.italic = match value.as_str() {
                        "italic" | "oblique" => true,
                        "normal" => false,
                        _ => self.italic,
                    }
                }
                // An underline is drawn across the children; they cannot take it back.
                "text-decoration" | "text-decoration-line" => {
                    self.underline |= value.contains("underline");
                }
                _ => {}
            }
        }
    }
}

/// A CSS font size in pixels, points converted at 96 dpi.
// ponytail: relative sizes (`em`, `%`, `larger`) and keywords are ignored and keep the size
// around them; resolve them against that size if labels turn up that use them.
fn css_px(value: &str) -> Option<f64> {
    let (number, scale) = match value.strip_suffix("px") {
        Some(number) => (number, 1.0),
        None => (value.strip_suffix("pt")?, 4.0 / 3.0),
    };
    let n: f64 = number.trim().parse().ok()?;
    (n.is_finite() && n > 0.0).then_some(n * scale)
}

/// `<font size>`: 1 to 7, or with a sign a step from the default 3, as the pixel size browsers
/// give each step.
fn font_size(value: &str) -> Option<f64> {
    const PX: [f64; 7] = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
    let value = value.trim();
    let n: i32 = value.parse().ok()?;
    let step = if value.starts_with(['+', '-']) {
        n.saturating_add(3)
    } else {
        n
    };
    Some(PX[step.clamp(1, 7) as usize - 1])
}

/// Add text to the runs, into the last one when its marks are the same.
fn append(runs: &mut Vec<Run>, s: &str, marks: &Marks) {
    match runs.last_mut() {
        Some(Run::Text { text, marks: last }) if last == marks => text.push_str(s),
        _ => runs.push(Run::Text {
            text: s.to_string(),
            marks: marks.clone(),
        }),
    }
}

/// Add one character of HTML text. Whitespace collapses: a stretch of it is one space, and
/// there is none at the start of a line.
fn collapse(runs: &mut Vec<Run>, c: char, marks: &Marks) {
    if !c.is_ascii_whitespace() {
        append(runs, c.encode_utf8(&mut [0; 4]), marks);
        return;
    }
    match runs.last() {
        None | Some(Run::Break | Run::Block(_)) => {}
        Some(Run::Text { text, .. }) if text.ends_with(' ') => {}
        _ => append(runs, " ", marks),
    }
}

/// End the line.
fn line_break(runs: &mut Vec<Run>) {
    trim_line_end(runs);
    runs.push(Run::Break);
}

/// Drop the space a line ends with, which a browser does not draw.
fn trim_line_end(runs: &mut Vec<Run>) {
    if let Some(Run::Text { text, .. }) = runs.last_mut()
        && text.ends_with(' ')
    {
        text.pop();
        if text.is_empty() {
            runs.pop();
        }
    }
}

/// One character of a label with its marks, or a run that is not text.
enum Item<'a> {
    Char(char, &'a Marks),
    Other(&'a Run),
}

/// Extract formulas into [`Run::Math`] even when delimiters span runs. Drop formula
/// formatting and replace internal breaks with spaces, as MathJax handles `<br>`.
/// Unclosed delimiters remain text.
fn find_math(runs: Vec<Run>) -> Vec<Run> {
    let mut items = Vec::new();
    for run in &runs {
        match run {
            Run::Text { text, marks } => items.extend(text.chars().map(|c| Item::Char(c, marks))),
            other => items.push(Item::Other(other)),
        }
    }
    let pair_at = |i: usize, a: char, b: char| match items.get(i..i + 2) {
        Some([Item::Char(x, _), Item::Char(y, _)]) => (*x, *y) == (a, b),
        _ => false,
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let closer = if pair_at(i, '\\', '(') {
            Some(('\\', ')'))
        } else if pair_at(i, '$', '$') {
            Some(('$', '$'))
        } else {
            None
        };
        if let Some((a, b)) = closer
            && let Some(end) = (i + 2..items.len()).find(|&j| pair_at(j, a, b))
        {
            let tex = items[i + 2..end]
                .iter()
                .map(|item| match item {
                    Item::Char(c, _) => *c,
                    Item::Other(_) => ' ',
                })
                .collect();
            out.push(Run::Math {
                tex,
                display: a == '$',
            });
            i = end + 2;
            continue;
        }
        match items[i] {
            Item::Char(c, marks) => append(&mut out, c.encode_utf8(&mut [0; 4]), marks),
            Item::Other(run) => out.push(run.clone()),
        }
        i += 1;
    }
    out
}

/// Wrap text in emphasis markers, keeping edge whitespace outside them as
/// CommonMark requires.
fn emphasize(out: &mut String, text: &str, marks: &Marks) {
    let stars = match (marks.bold, marks.italic) {
        (true, true) => "***",
        (true, false) => "**",
        (false, true) => "*",
        (false, false) => "",
    };
    let core = text.trim();
    if core.is_empty() || (stars.is_empty() && !marks.underline) {
        escape_markdown(out, text);
        return;
    }
    out.push_str(&text[..text.len() - text.trim_start().len()]);
    if marks.underline {
        out.push_str("<u>");
    }
    out.push_str(stars);
    escape_markdown(out, core);
    out.push_str(stars);
    if marks.underline {
        out.push_str("</u>");
    }
    out.push_str(&text[text.trim_end().len()..]);
}

/// Escape Markdown syntax so [`markdown_to_html`] preserves the literal text.
fn escape_markdown(out: &mut String, text: &str) {
    for (i, c) in text.char_indices() {
        let line_start = out.is_empty() || out.ends_with('\n');
        let bullet = c == '-' && line_start && text[i + 1..].starts_with(' ');
        if matches!(c, '\\' | '*' | '_' | '<') || bullet {
            out.push('\\');
        }
        out.push(c);
    }
}

/// A run of `*` or `_` in a line of Markdown, which may pair up into emphasis.
struct Delim {
    ch: char,
    /// How many of its characters are still unpaired.
    len: usize,
    open: bool,
    close: bool,
    /// The tags that end before what is left of the run, and those that start after it.
    closing: String,
    opening: String,
}

impl Delim {
    /// `len` × `ch` between the characters `before` and `after` (`None` at the ends of the
    /// text). It can open when a non-space follows and close when one precedes; `_` does
    /// neither inside a word, as in CommonMark.
    fn new(ch: char, len: usize, before: Option<char>, after: Option<char>) -> Delim {
        let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let word = |c: Option<char>| ch == '_' && c.is_some_and(char::is_alphanumeric);
        Delim {
            ch,
            len,
            open: !space(after) && !word(before),
            close: !space(before) && !word(after),
            closing: String::new(),
            opening: String::new(),
        }
    }
}

/// A piece of a Markdown line: finished HTML, or a run that may become emphasis.
enum Piece {
    Html(String),
    Delim(Delim),
}

/// The editor's Markdown as lines of HTML, each with whether it is a list item. A formula is
/// kept whole, even across lines.
fn md_lines(md: &str) -> Vec<(bool, String)> {
    let mut lines = Vec::new();
    let (mut bullet, mut pieces) = (false, Vec::new());
    let mut i = 0;
    while let Some(c) = md[i..].chars().next() {
        let rest = &md[i..];
        let line_start = i == 0 || md[..i].ends_with('\n');
        let len = if line_start && (rest.starts_with("- ") || rest.starts_with("* ")) {
            bullet = true;
            2
        } else if c == '\n' {
            lines.push((bullet, emphasis(std::mem::take(&mut pieces))));
            bullet = false;
            1
        } else if let Some(len) = formula_len(rest) {
            pieces.push(Piece::Html(escape_html(&rest[..len])));
            len
        } else if c == '\\' && rest[1..].starts_with(|p: char| p.is_ascii_punctuation()) {
            pieces.push(Piece::Html(escape_html(&rest[1..2])));
            2
        } else if let Some(tag) = ["<u>", "</u>"].into_iter().find(|t| rest.starts_with(t)) {
            pieces.push(Piece::Html(tag.to_string()));
            tag.len()
        } else if c == '*' || c == '_' {
            let len = rest.len() - rest.trim_start_matches(c).len();
            let (before, after) = (md[..i].chars().next_back(), rest[len..].chars().next());
            pieces.push(Piece::Delim(Delim::new(c, len, before, after)));
            len
        } else {
            pieces.push(Piece::Html(escape_html(&rest[..c.len_utf8()])));
            c.len_utf8()
        };
        i += len;
    }
    lines.push((bullet, emphasis(pieces)));
    lines
}

/// The length of the formula `s` starts with, `\(…\)` or `$$…$$`, delimiters included.
fn formula_len(s: &str) -> Option<usize> {
    let close = if s.starts_with("\\(") {
        "\\)"
    } else if s.starts_with("$$") {
        "$$"
    } else {
        return None;
    };
    Some(s[2..].find(close)? + 4)
}

/// A line's pieces as HTML, its `*` and `_` runs paired into `<b>` and `<i>` as CommonMark
/// pairs them: each closer, left to right, takes the nearest opener of its kind, and the runs
/// left unpaired stay text.
// ponytail: opening and closing are judged by whitespace (and words, for `_`) alone; CommonMark's
// punctuation rules and its rule of three are left out, which only shows with oddly packed
// markers. Port them from the spec's "process emphasis" if that ever matters.
fn emphasis(mut pieces: Vec<Piece>) -> String {
    let mut delims: Vec<&mut Delim> = pieces
        .iter_mut()
        .filter_map(|piece| match piece {
            Piece::Delim(d) => Some(d),
            Piece::Html(_) => None,
        })
        .collect();
    for c in 0..delims.len() {
        while delims[c].close && delims[c].len > 0 {
            let ch = delims[c].ch;
            let Some(o) = (0..c)
                .rev()
                .find(|&o| delims[o].ch == ch && delims[o].open && delims[o].len > 0)
            else {
                break;
            };
            // Bold takes two characters from each side, italic one.
            let (n, tag) = if delims[o].len >= 2 && delims[c].len >= 2 {
                (2, "b")
            } else {
                (1, "i")
            };
            delims[o].len -= n;
            delims[o].opening.insert_str(0, &format!("<{tag}>"));
            delims[c].len -= n;
            delims[c].closing.push_str(&format!("</{tag}>"));
            // The runs in between can no longer open, so that the tags nest.
            for d in &mut delims[o + 1..c] {
                d.open = false;
            }
        }
    }
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Html(html) => html,
            Piece::Delim(d) => {
                let left = d.ch.to_string().repeat(d.len);
                format!("{}{left}{}", d.closing, d.opening)
            }
        })
        .collect()
}

/// Text as HTML: `&`, `<` and `>` escaped.
fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use Run::Break;

    fn t(s: &str) -> Run {
        m(s, "")
    }

    /// A text run whose marks are named by letter: `b`old, `i`talic, `u`nderline, `m`onospace.
    fn m(s: &str, look: &str) -> Run {
        let marks = Marks {
            bold: look.contains('b'),
            italic: look.contains('i'),
            underline: look.contains('u'),
            mono: look.contains('m'),
            ..Marks::default()
        };
        Run::Text {
            text: s.into(),
            marks,
        }
    }

    fn sized(s: &str, look: &str, size: f64, color: Option<Color>) -> Run {
        let mut run = m(s, look);
        if let Run::Text { marks, .. } = &mut run {
            (marks.size, marks.color) = (Some(size), color);
        }
        run
    }

    /// A block `above` below the last, `indent` in, its marker `marker`.
    fn block(above: f64, indent: f64, marker: Option<&str>) -> Run {
        Run::Block(Block {
            above,
            indent,
            marker: marker.map(|m| (m.into(), Marks::default())),
            ..Block::default()
        })
    }

    fn math(tex: &str, display: bool) -> Run {
        Run::Math {
            tex: tex.into(),
            display,
        }
    }

    #[test]
    fn html_to_runs_table() {
        let teal = Some(Color::rgb(0, 150, 130));
        let cases = [
            ("a <b>b</b><strong>c</strong>", vec![t("a "), m("bc", "b")]),
            (
                "<i>a</i><em>b</em> <u>c</u>",
                vec![m("ab", "i"), t(" "), m("c", "u")],
            ),
            ("<b>a<i>b</i></b>c", vec![m("a", "b"), m("b", "bi"), t("c")]),
            (
                "a <code>b<b>c</b></code> <kbd>d</kbd>",
                vec![t("a "), m("b", "m"), m("c", "bm"), t(" "), m("d", "m")],
            ),
            (
                "<font color='#009682' size=5>a</font>",
                vec![sized("a", "", 24.0, teal)],
            ),
            (
                "<font size='+2147483647'>a</font>",
                vec![sized("a", "", 48.0, None)],
            ),
            (
                "<span style='font-size: 28px; color: #009682'>a</span>",
                vec![sized("a", "", 28.0, teal)],
            ),
            (
                "<p style='margin:0;font-size:12pt;font-weight:700'>a</p>",
                vec![sized("a", "b", 16.0, None)],
            ),
            ("<b style='font-weight: normal'>a</b>", vec![t("a")]),
            (
                "a<br>b<br/><br>c",
                vec![t("a"), Break, t("b"), Break, Break, t("c")],
            ),
            ("<div>a</div><div>b</div>", vec![t("a"), Break, t("b")]),
            (
                "<div>a</div><div><br></div><div>b</div>",
                vec![t("a"), Break, Break, t("b")],
            ),
            (
                "&lt;&amp;&gt;&quot;&#39;&#x41;&nbsp;&middot;&mdash;&foo; & x",
                vec![t("<&>\"'A\u{a0}·—&foo; & x")],
            ),
            ("  a \n\t b  <br>  c  ", vec![t("a b"), Break, t("c")]),
            (
                "<mark>a</mark><!-- note -->b<script>c</script>",
                vec![t("ab")],
            ),
            ("<b>a</i>b</b>c</b>", vec![m("ab", "b"), t("c")]),
            ("1 < 2 <b", vec![t("1 < 2 <b")]),
        ];
        for (html, runs) in cases {
            assert_eq!(html_to_runs(html, false), runs, "{html}");
        }
    }

    /// The table of a label's runs, which it is alone.
    fn table(runs: &[Run]) -> &Table {
        match runs {
            [
                Run::Block(Block {
                    table: Some(table), ..
                }),
            ] => table,
            _ => panic!("no table alone: {runs:?}"),
        }
    }

    /// What a cell is said to be by the tags around it, those a browser adds or closes included.
    #[test]
    fn a_table_is_its_cells() {
        let html = "<table align=right style='text-align:right'><tr valign=top><th>a<td>b<br>c\
                    <tr><td align=center><b>d</td></b></td><td valign=bottom><br><br></table>";
        let runs = html_runs(html, 12.0, false);
        let cells = &table(&runs).cells;
        let texts: Vec<_> = cells.iter().map(|cell| cell.runs.clone()).collect();
        let lines = vec![t("b"), Break, t("c")];
        assert_eq!(
            texts,
            [
                vec![m("a", "b")],
                lines,
                vec![m("d", "b")],
                vec![t(""), Break]
            ]
        );
        let set: Vec<_> = cells.iter().map(|cell| (cell.align, cell.valign)).collect();
        let right = Some(Align::Right);
        assert_eq!(
            set,
            [
                (right, VAlign::Top),
                (right, VAlign::Top),
                (Some(Align::Center), VAlign::Middle),
                (right, VAlign::Bottom),
            ]
        );
    }

    /// A list item that starts with a table has its marker beside it.
    #[test]
    fn a_table_starts_a_list_item() {
        let runs = html_runs("<ul><li><table><tr><td>a</table><li>b</ul>", 12.0, false);
        let blocks = blocks(&runs);
        let set = blocks
            .iter()
            .map(|(b, _)| (b.table.is_some(), b.marker.is_some()));
        assert_eq!(
            set.collect::<Vec<_>>(),
            [(true, true), (false, true), (false, false)]
        );
    }

    /// Text in a table and in no cell stands above it, and a table in a cell is lines of text.
    #[test]
    fn what_a_table_cannot_hold_is_lines() {
        let runs = html_runs("<table>a<tr>b<td>c</table>d", 12.0, false);
        let [above, Break, Run::Block(block), Break, Run::Block(_), below] = &runs[..] else {
            panic!("{runs:?}");
        };
        assert_eq!((above, below), (&t("ab"), &t("d")));
        assert_eq!(block.table.as_ref().unwrap().cells[0].runs, [t("c")]);

        let inner = "<table><tr><td>b<td>c<tr><td>d</table>";
        let html = format!("<table><tr><td>a{inner}e<td>f</table>");
        let runs = html_runs(&html, 12.0, false);
        let [first, second] = &table(&runs).cells[..] else {
            panic!("{runs:?}");
        };
        let lines = [t("a"), Break, t("b c"), Break, t("d"), Break, t("e")];
        assert_eq!(
            (&first.runs[..], &second.runs[..]),
            (&lines[..], &[t("f")][..])
        );
    }

    /// Beside a table a block's background, border and padding are a cell's around its text, and a
    /// table in it is laid out in their place.
    #[test]
    fn a_padded_block_is_a_cell() {
        let html = "<div style='margin:5px;padding:2px;text-align:center'>a<p>b</p></div>c";
        let alone = html_runs(html, 12.0, false);
        assert!(
            !alone
                .iter()
                .any(|run| matches!(run, Run::Block(b) if b.table.is_some()))
        );
        let runs = html_runs(&format!("{html}<table><tr><td>d</table>"), 12.0, false);
        let [
            Run::Block(set),
            Break,
            Run::Block(after),
            below,
            Break,
            Run::Block(_),
        ] = &runs[..]
        else {
            panic!("{runs:?}");
        };
        assert_eq!((set.above, set.indent, set.right), (5.0, 5.0, 5.0));
        assert_eq!((after.above, below), (5.0, &t("c")));
        let [cell] = &set.table.as_ref().unwrap().cells[..] else {
            panic!("{set:?}");
        };
        let margin = |above| block(above, 0.0, None);
        assert_eq!(cell.align, Some(Align::Center));
        assert_eq!(
            cell.runs,
            [t("a"), Break, margin(12.0), t("b"), margin(12.0)]
        );
        let html = "<div style='padding:9px'>a<table><tr><td>b</table></div>";
        let runs = html_runs(html, 12.0, false);
        let tables = runs
            .iter()
            .filter(|run| matches!(run, Run::Block(b) if b.table.is_some()));
        assert_eq!((runs.first(), tables.count()), (Some(&t("a")), 1));
    }

    /// What is found, indexed and edited of a table is a line a row, its cells a space apart.
    #[test]
    fn a_table_s_text_is_a_line_a_row() {
        let html =
            "<table><tr><th>a</th><td> b </td></tr><tr><td></td><td>\\(c\\)</td></tr></table>";
        let lines = [t("a b"), Break, math("c", false)];
        assert_eq!(html_to_runs(html, true), lines);
        assert_eq!(formulas(&html_runs(html, 12.0, true)), ["c"]);
    }

    /// Lists, paragraphs, headings and a block's own alignment, their margins collapsed as in CSS
    /// (draw.io 31.4.5's export of the same labels).
    #[test]
    fn blocks_of_a_label_table() {
        let aligned = |align| {
            Run::Block(Block {
                align,
                ..Block::default()
            })
        };
        let (left, right) = (Some(Align::Left), Some(Align::Right));
        let cases = [
            // The list's margin above and below it, and none between its items.
            (
                "a<ul><li>b</li><li></li></ul>c",
                vec![
                    t("a"),
                    Break,
                    block(10.0, 40.0, Some("•")),
                    t("b"),
                    Break,
                    block(0.0, 40.0, Some("•")),
                    Break,
                    block(10.0, 0.0, None),
                    t("c"),
                ],
            ),
            // A list in a list has no margins and its own marker; a number goes on past it.
            (
                "<ol><li>a<ul><li>b</li></ul></li><li>c</li></ol>",
                vec![
                    block(10.0, 40.0, Some("1. ")),
                    t("a"),
                    Break,
                    block(0.0, 80.0, Some("◦")),
                    t("b"),
                    Break,
                    block(0.0, 40.0, Some("2. ")),
                    t("c"),
                    block(10.0, 0.0, None),
                ],
            ),
            // Two paragraphs share the larger margin between them, and the last keeps its own.
            (
                "<p>a</p><p style='margin: 20px 0 0 4px'>b</p>",
                vec![
                    block(10.0, 0.0, None),
                    t("a"),
                    Break,
                    block(20.0, 4.0, None),
                    t("b"),
                ],
            ),
            (
                "<h1>T</h1>a",
                vec![
                    block(20.0 * 0.67, 0.0, None),
                    sized("T", "b", 20.0, None),
                    Break,
                    block(20.0 * 0.67, 0.0, None),
                    t("a"),
                ],
            ),
            (
                "<div style='text-align:left'>a<div>b</div></div><div align=right>c</div>d",
                vec![
                    aligned(left),
                    t("a"),
                    Break,
                    t("b"),
                    Break,
                    aligned(right),
                    t("c"),
                    Break,
                    aligned(None),
                    t("d"),
                ],
            ),
        ];
        for (html, runs) in cases {
            assert_eq!(html_runs(html, 10.0, false), runs, "{html}");
        }
        // A quote is set in on both sides, and `<pre>` keeps its spaces and lines, but for the
        // newline it starts with.
        let quote = Block {
            above: 10.0,
            indent: 40.0,
            right: 40.0,
            ..Block::default()
        };
        let code = Block {
            above: 10.0,
            pre: true,
            ..Block::default()
        };
        assert_eq!(
            html_runs(
                "<blockquote>a</blockquote><pre>\n b\n  c\n</pre>",
                10.0,
                false
            ),
            [
                Run::Block(quote),
                t("a"),
                Break,
                Run::Block(code),
                m(" b", "m"),
                Break,
                m("  c", "m"),
                block(10.0, 0.0, None),
            ]
        );
        let runs = html_runs("a<ul><li>b<br>c</li></ul>", 10.0, false);
        let lines: Vec<_> = blocks(&runs).iter().map(|(_, lines)| lines.len()).collect();
        assert_eq!(lines, [1, 3, 0]);
    }

    /// The rules draw.io's own templates and sidebar write, in the colours Chromium draws them in.
    #[test]
    fn a_rule_is_a_block_of_two_lines() {
        let gray = |v| Color::rgb(v, v, v);
        let green = Color::rgb(89, 185, 88);
        let cases = [
            ("<hr>", 5.0, [(1.0, gray(154)), (1.0, gray(238))]),
            (
                "<hr size=\"1\"/>",
                5.0,
                [(1.0, gray(154)), (0.0, gray(238))],
            ),
            (
                "<hr size=\"1\" style=\"border-style:solid;\"/>",
                5.0,
                [(1.0, gray(128)), (0.0, gray(128))],
            ),
            (
                "<hr style=\"border: 1px solid rgb(89 , 185 , 88); font-size: 14px\">",
                7.0,
                [(1.0, green); 2],
            ),
        ];
        for (hr, margin, rule) in cases {
            let rule = Block {
                above: margin,
                rule: Some(rule),
                ..Block::default()
            };
            assert_eq!(
                html_runs(&format!("a{hr}b"), 10.0, false),
                [
                    t("a"),
                    Break,
                    Run::Block(rule),
                    Break,
                    block(margin, 0.0, None),
                    t("b"),
                ],
                "{hr}"
            );
        }
    }

    #[test]
    fn a_list_counts_in_its_type_from_its_start() {
        let markers = |html: &str| {
            let runs = html_runs(html, 10.0, false);
            let blocks = runs.into_iter().filter_map(|run| match run {
                Run::Block(block) => Some(block.marker?.0),
                _ => None,
            });
            blocks.collect::<String>()
        };
        for (list, marked) in [
            ("<ol type='A' start='26'><li>a<li>b</ol>", "Z. AA. "),
            (
                "<ol type='i' start='4'><li>a</li><li>b</li></ol>",
                "iv. v. ",
            ),
            (
                "<ol style='list-style-type: lower-alpha'><li>a</li><li value='9'>b</li></ol>",
                "a. i. ",
            ),
            ("<ol type='a' start='0'><li>a</li></ol>", "0. "),
        ] {
            assert_eq!(markers(list), marked, "{list}");
        }
    }

    #[test]
    fn math_spans_runs_and_ignores_inner_breaks() {
        assert_eq!(
            html_to_runs("a \\(f(<b>x</b>,<br>y)\\) b", true),
            vec![t("a "), math("f(x, y)", false), t(" b")]
        );
        assert_eq!(
            html_to_runs("<i>$$E = mc^2$$</i><br>\\(open", true),
            vec![math("E = mc^2", true), Break, t("\\(open")]
        );
    }

    #[test]
    fn math_is_text_when_the_page_has_it_off() {
        assert_eq!(
            html_to_runs("\\(x\\) $$y$$", false),
            vec![t("\\(x\\) $$y$$")]
        );
        assert_eq!(plain_to_runs("\\(x\\)", false), vec![t("\\(x\\)")]);
    }

    #[test]
    fn runs_to_markdown_table() {
        let red = Some(Color::rgb(255, 0, 0));
        let cases = [
            (vec![m("a ", "b"), t("b")], "**a** b"),
            (vec![m(" a b ", "i"), m("c", "u")], " *a b* <u>c</u>"),
            (vec![m("x", "biu")], "<u>***x***</u>"),
            (
                vec![sized("a", "b", 20.0, red), sized("b", "b", 9.0, None)],
                "**ab**",
            ),
            (vec![m(" ", "b")], " "),
            (
                vec![t("1*2 <u> a_b \\"), Break, t("- x")],
                "1\\*2 \\<u> a\\_b \\\\\n\\- x",
            ),
            (
                vec![
                    block(1.0, 40.0, Some("•")),
                    t("a"),
                    Break,
                    block(0.0, 40.0, Some("1. ")),
                    m("b", "b"),
                    block(1.0, 0.0, None),
                ],
                "- a\n- **b**",
            ),
            (
                vec![t("see "), math("a*b_<c", false), Break, math("x", true)],
                "see \\(a*b_<c\\)\n$$x$$",
            ),
        ];
        for (runs, md) in cases {
            assert_eq!(runs_to_markdown(&runs), md);
        }
    }

    #[test]
    fn markdown_round_trip_is_stable() {
        for md in [
            "plain text",
            "**bold**, *italic* and ***both***",
            "<u>under</u> and <u>**bold under**</u>",
            "**a***b* and *c***d**",
            "- one\n- **two**\nafter",
            "before\n\n- item\n\nafter",
            "inline \\(a * b < c_1\\) and $$\\sum_i x_i$$",
            "\\*not bold\\* a\\_b 1 \\< 2 back\\\\slash \\\\(x",
            "\\- not a list",
            "first\n\n\nsecond",
            "a & b > c",
        ] {
            let html = markdown_to_html(md);
            assert_eq!(runs_to_markdown(&html_to_runs(&html, true)), md, "{html}");
        }
    }

    #[test]
    fn markdown_writes_the_tags_labels_are_read_with() {
        for (md, html) in [
            (
                "***x*** __b__ _i_ a_b **c",
                "<i><b>x</b></i> <b>b</b> <i>i</i> a_b **c",
            ),
            ("a <b> & \\<u>", "a &lt;b&gt; &amp; &lt;u&gt;"),
            ("a\n- b\n* c\n\nd", "a<ul><li>b</li><li>c</li></ul><br>d"),
            ("\\(x<1\\)", "\\(x&lt;1\\)"),
        ] {
            assert_eq!(markdown_to_html(md), html);
        }
    }

    #[test]
    fn plain_labels_break_on_newlines() {
        assert_eq!(
            plain_to_runs("a  <b>\n\nc", false),
            vec![t("a  <b>"), Break, Break, t("c")]
        );
        assert_eq!(
            plain_to_runs("x\n\\(y\\)", true),
            vec![t("x"), Break, math("y", false)]
        );
    }
}
