//! A table in an HTML label (`crate::label`): what its markup says, its cells in their grid, and
//! the sizes its columns and rows take, as CSS 2.1's automatic table layout has them and, where
//! that leaves it open, as Chromium does, which draws a label in draw.io. The toolkit measures
//! the cells' text ([`Table::columns`], [`Table::place`]); all of this is in page units.

use std::ops::Range;

use crate::geom::{Point, Rect};
use crate::label::{Run, declarations, length};
use crate::model::attr;
use crate::scene::{Align, VAlign};
use crate::style::Color;

/// The most rows times columns a label's tables are laid out with, which a zoom sets again each
/// step. Larger ones are read as lines of text, as is one whose markup takes it past [`REACH`].
pub const SLOTS: usize = 1000;

/// The farthest a table's widths, heights, borders and room between cells take it across or down.
pub const REACH: f64 = 10_000.0;

/// What a side of a box has, from the top clockwise.
type Sides<T> = [T; 4];
const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Length {
    Px(f64),
    Percent(f64),
}

impl Length {
    /// An attribute's or a declaration's length at font size `em`, a bare number in pixels as an
    /// attribute has it.
    fn read(value: &str, em: f64) -> Option<Length> {
        let number = |s: &str| s.trim().parse().ok().filter(|n: &f64| *n > 0.0);
        match value.trim().strip_suffix('%') {
            Some(percent) => number(percent).map(|n| Length::Percent(n.min(REACH))),
            None => number(value).or_else(|| length(value, em)).map(Length::Px),
        }
    }

    fn px(length: Option<Length>) -> Option<f64> {
        match length {
            Some(Length::Px(v)) => Some(v),
            _ => None,
        }
    }
}

/// How a border's line is drawn, the stronger of two that meet last. A dashed, dotted or double
/// one is drawn solid.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
enum Style {
    #[default]
    None,
    Inset,
    Outset,
    Solid,
}

/// A border's line, in the text's colour where it has none.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    wide: f64,
    style: Style,
    color: Option<Color>,
}

impl Default for Line {
    /// CSS's `medium none currentcolor`.
    fn default() -> Line {
        Line {
            wide: 3.0,
            style: Style::None,
            color: None,
        }
    }
}

impl Line {
    fn width(&self) -> f64 {
        match self.style {
            Style::None => 0.0,
            // Whole pixels, one at the least, as Chromium has a border.
            _ if self.wide > 0.0 => self.wide.floor().max(1.0),
            _ => 0.0,
        }
    }

    /// Take the word `value` of a `border` declaration for what it is.
    fn take(&mut self, value: &str, em: f64) {
        match value {
            "none" | "hidden" => self.style = Style::None,
            "solid" | "dashed" | "dotted" | "double" => self.style = Style::Solid,
            "inset" | "groove" => self.style = Style::Inset,
            "outset" | "ridge" => self.style = Style::Outset,
            "thin" => self.wide = 1.0,
            "medium" => self.wide = 3.0,
            "thick" => self.wide = 5.0,
            _ => match length(value, em) {
                Some(wide) => self.wide = wide,
                None => self.color = Color::parse(value).or(self.color),
            },
        }
    }

    /// Whether it shows where it meets `other` in collapsed borders: the wider, then the stronger
    /// style.
    fn beats(&self, other: &Line) -> bool {
        (self.width(), self.style) > (other.width(), other.style)
    }

    /// Its colour on `side` over text in `ink`: Chromium shades the sides an inset or outset box
    /// has in the shadow, and lights the others (`Color::Dark`, `Color::Light`).
    fn color(&self, side: usize, ink: Color) -> Color {
        let color = self.color.unwrap_or(ink);
        if self.style == Style::Solid {
            return color;
        }
        let times = |color: Color, by: &dyn Fn(f64) -> f64| {
            let most = f64::from(color.r.max(color.g).max(color.b)) / 255.0;
            // Black has nothing to scale.
            let (r, g, b, by) = match most > 0.0 {
                true => (color.r, color.g, color.b, by(most) / most),
                false => (84, 84, 84, 1.0),
            };
            let [r, g, b] = [r, g, b].map(|v| (f64::from(v) * by).round() as u8);
            Color { r, g, b, ..color }
        };
        let light = |color| times(color, &|v| (v + 0.33).min(1.0));
        let black = (color.r, color.g, color.b) == (0, 0, 0);
        match (
            (side == TOP || side == LEFT) == (self.style == Style::Inset),
            black,
        ) {
            (true, false) => times(color, &|v| (v - 0.33).max(0.0)),
            (true, true) => light(color),
            (false, false) => light(color),
            (false, true) => light(light(color)),
        }
    }
}

/// What a table's, a row's or a cell's box looks like and asks for.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Look {
    width: Option<Length>,
    height: Option<Length>,
    padding: Sides<f64>,
    border: Sides<Line>,
    background: Option<Color>,
    /// Its text's, which a border with no colour of its own takes.
    ink: Option<Color>,
}

impl Look {
    /// Padded by `padding`, in a border `wide` of `color` drawn as `style`.
    fn framed(padding: f64, wide: f64, style: Style, color: Option<Color>) -> Look {
        let line = Line { wide, style, color };
        Look {
            padding: [padding; 4],
            border: [line; 4],
            ..Look::default()
        }
    }

    /// With its borders' colours those of `outer`, the box it is in (CSS `inherit`).
    fn bordered_as(mut self, outer: &Look) -> Look {
        for (line, outer) in self.border.iter_mut().zip(&outer.border) {
            line.color = outer.color;
        }
        self
    }

    /// With what the element's attributes and inline style say at font size `em`, its text of
    /// `color`.
    fn with(mut self, attrs: &[(String, String)], em: f64, color: Option<Color>) -> Look {
        self.ink = color;
        self.width = attr(attrs, "width").and_then(|v| Length::read(v, em));
        self.height = attr(attrs, "height").and_then(|v| Length::read(v, em));
        self.background = attr(attrs, "bgcolor").and_then(Color::parse);
        for (property, value) in declarations(attr(attrs, "style").unwrap_or_default()) {
            let words = words(&value);
            let mut parts = property.split('-');
            match parts.next().unwrap_or_default() {
                "width" => self.width = Length::read(&value, em).or(self.width),
                "height" => self.height = Length::read(&value, em).or(self.height),
                "background" if property == "background" || property == "background-color" => {
                    self.background = words.iter().find_map(|w| Color::parse(w));
                }
                "padding" => {
                    let side = parts.next().and_then(side);
                    for (i, padding) in self.padding.iter_mut().enumerate() {
                        if side.is_none_or(|side| side == i)
                            && let Some(v) = around(&words, i).and_then(|v| length(v, em))
                        {
                            *padding = v;
                        }
                    }
                }
                "border" => {
                    let next = parts.next();
                    let side = next.and_then(side);
                    // `border-top-color` and `border-color`, where `border` and `border-top` say
                    // all of a line.
                    let one = if side.is_some() { parts.next() } else { next };
                    if !matches!(one, None | Some("width" | "style" | "color")) {
                        continue;
                    }
                    for (i, line) in self.border.iter_mut().enumerate() {
                        match one {
                            _ if side.is_some_and(|side| side != i) => {}
                            Some(_) => around(&words, i).into_iter().for_each(|w| line.take(w, em)),
                            None => {
                                *line = Line::default();
                                words.iter().for_each(|w| line.take(w, em));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        self
    }
}

fn side(name: &str) -> Option<usize> {
    ["top", "right", "bottom", "left"]
        .iter()
        .position(|s| *s == name)
}

/// The words of a declaration's value, a function's arguments one with it.
fn words(value: &str) -> Vec<&str> {
    let mut depth = 0;
    let words = value.split(|c: char| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c.is_ascii_whitespace() && depth <= 0
    });
    words.filter(|word| !word.is_empty()).collect()
}

/// The word of `words` for a side, one left out as the one across from it, and that as the first.
fn around<'a>(words: &[&'a str], side: usize) -> Option<&'a str> {
    let across = [TOP, TOP, TOP, RIGHT];
    words
        .get(side)
        .or_else(|| words.get(across[side]))
        .or_else(|| words.first())
        .copied()
}

/// A cell: its text, how that is set in its box, and the rows and columns the box takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub runs: Vec<Run>,
    /// `None` for the label's.
    pub align: Option<Align>,
    pub(crate) valign: VAlign,
    look: Look,
    row: usize,
    rows: usize,
    column: usize,
    columns: usize,
    /// What is between its box and its text: its share of the borders, and its padding.
    inset: Sides<f64>,
}

/// A table, its cells row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub cells: Vec<Cell>,
    /// Where it stands in its room.
    pub align: Align,
    rows: Vec<Look>,
    columns: usize,
    look: Look,
    /// What its attributes give each cell.
    cell: Look,
    /// Between its cells, across and down.
    spacing: (f64, f64),
    collapse: bool,
    /// What is between its box and its cells.
    inset: Sides<f64>,
    /// Its collapsed borders.
    shared: Vec<Shared>,
}

/// A stretch of one of a grid's lines, down it or across.
#[derive(Debug, Clone, PartialEq)]
struct Shared {
    down: bool,
    at: usize,
    along: Range<usize>,
    line: Line,
}

/// What a column's cells ask of it: its narrowest, their text wrapped at every word, and its
/// widest, none of it wrapped, or the width or share of the table's one of them is given.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Column {
    narrow: f64,
    wide: f64,
    fixed: Option<f64>,
    percent: Option<f64>,
}

impl Column {
    fn wide(&self) -> f64 {
        self.fixed.unwrap_or(self.wide).max(self.narrow)
    }
}

/// A table laid out: how large it is, where each cell's text starts, and its backgrounds and
/// borders in the order they are painted.
pub struct Placed {
    pub size: (f64, f64),
    pub text: Vec<Point>,
    pub fills: Vec<(Rect, Color)>,
}

impl Table {
    /// The table a `<table>` with `attrs` starts, at font size `em` in text of `color`.
    pub(crate) fn open(attrs: &[(String, String)], em: f64, color: Option<Color>) -> Table {
        let number = |name| Some(attr(attrs, name)?.trim().parse::<u32>().map(f64::from));
        // `border` alone is a border of 1.
        let border = number("border").map_or(0.0, |n| n.unwrap_or(1.0));
        let padding = number("cellpadding").and_then(Result::ok).unwrap_or(1.0);
        let spacing = number("cellspacing").and_then(Result::ok).unwrap_or(2.0);
        let (mut spacing, mut collapse) = ((spacing, spacing), false);
        for (property, value) in declarations(attr(attrs, "style").unwrap_or_default()) {
            match property.as_str() {
                "border-collapse" => collapse = value == "collapse",
                "border-spacing" => {
                    let mut sizes = value.split_whitespace().filter_map(|v| length(v, em));
                    if let Some(across) = sizes.next() {
                        spacing = (across, sizes.next().unwrap_or(across));
                    }
                }
                _ => {}
            }
        }
        if collapse {
            spacing = (0.0, 0.0);
        }
        let color_of = attr(attrs, "bordercolor").and_then(Color::parse);
        let framed = |padding, wide, style| match border > 0.0 {
            true if color_of.is_some() => Look::framed(padding, wide, Style::Solid, color_of),
            true => Look::framed(padding, wide, style, None),
            false => Look::framed(padding, 0.0, Style::None, color_of),
        };
        Table {
            cells: Vec::new(),
            align: match attr(attrs, "align") {
                Some("center") => Align::Center,
                Some("right") => Align::Right,
                _ => Align::Left,
            },
            rows: Vec::new(),
            columns: 0,
            look: framed(0.0, border, Style::Outset).with(attrs, em, color),
            cell: framed(padding, 1.0, Style::Inset),
            spacing,
            collapse,
            inset: [0.0; 4],
            shared: Vec::new(),
        }
    }

    pub(crate) fn open_row(&mut self, attrs: &[(String, String)], em: f64, color: Option<Color>) {
        let look = Look::default().bordered_as(&self.look);
        self.rows.push(look.with(attrs, em, color));
    }

    /// Open a cell in the last row, its text to come.
    pub(crate) fn open_cell(
        &mut self,
        attrs: &[(String, String)],
        em: f64,
        color: Option<Color>,
        align: Option<Align>,
        valign: VAlign,
    ) {
        if self.rows.is_empty() {
            self.open_row(&[], em, color);
        }
        // Under a `border` attribute a cell's have the row's colour, where one of its own style
        // starts in its text's.
        let look = match (self.cell.border[TOP].style, self.rows.last()) {
            (Style::None, _) | (_, None) => self.cell.clone(),
            (_, Some(row)) => self.cell.clone().bordered_as(row),
        };
        // As HTML bounds them; a `rowspan` of 0 takes the rows left.
        let span = |name| attr(attrs, name).and_then(|v| v.trim().parse::<usize>().ok());
        let rows = span("rowspan").map_or(1, |n| if n == 0 { SLOTS } else { n });
        self.cells.push(Cell {
            runs: Vec::new(),
            align,
            valign,
            look: look.with(attrs, em, color),
            row: self.rows.len() - 1,
            rows,
            column: 0,
            columns: span("colspan").unwrap_or(1).clamp(1, SLOTS),
            inset: [0.0; 4],
        });
    }

    /// Put its cells in their grid and settle their borders; `None` where it is past [`SLOTS`]
    /// or [`REACH`].
    pub(crate) fn settled(mut self) -> Option<Table> {
        let rows = self.rows.len();
        if rows.max(self.cells.len()) > SLOTS {
            return None;
        }
        // A cell goes right of those before it in its row, past those a row above reaches down.
        let mut taken: Vec<(usize, Range<usize>)> = Vec::new();
        let (mut row, mut at) = (0, 0);
        for cell in &mut self.cells {
            if cell.row != row {
                (row, at) = (cell.row, 0);
                taken.retain(|(end, _)| *end > row);
            }
            while let Some((_, over)) = taken.iter().find(|(_, over)| over.contains(&at)) {
                at = over.end;
            }
            cell.rows = cell.rows.min(rows - row);
            cell.column = at;
            at += cell.columns;
            if cell.rows > 1 {
                taken.push((row + cell.rows, cell.column..at));
                // Each of those is in a column of its own.
                if rows * taken.len() > SLOTS {
                    return None;
                }
            }
        }
        // A column no cell starts in, which only a `colspan` reaches, takes no room.
        let mut starts: Vec<usize> = self.cells.iter().map(|cell| cell.column).collect();
        starts.sort_unstable();
        starts.dedup();
        for cell in &mut self.cells {
            let column = |at| starts.partition_point(|start| *start < at);
            let end = column(cell.column + cell.columns);
            cell.column = column(cell.column);
            cell.columns = end - cell.column;
        }
        self.columns = starts.len();
        if self.slots() > SLOTS {
            return None;
        }
        let cells = self.cells.iter_mut().map(|cell| &mut cell.look);
        for look in cells.chain(&mut self.rows).chain([&mut self.look]) {
            for line in &mut look.border {
                line.color = line.color.or(look.ink);
            }
        }
        self.border();
        (self.reach() <= REACH).then_some(self)
    }

    pub(crate) fn slots(&self) -> usize {
        self.rows.len() * self.columns
    }

    /// Settle what is between each box and what is in it, collapsed borders shared by the boxes
    /// they part.
    fn border(&mut self) {
        let sides = |border: &Sides<Line>, padding: &Sides<f64>| {
            std::array::from_fn(|side| border[side].width() + padding[side])
        };
        if !self.collapse {
            self.inset = sides(&self.look.border, &self.look.padding);
            for cell in &mut self.cells {
                cell.inset = sides(&cell.look.border, &cell.look.padding);
            }
            return;
        }
        let (rows, columns) = (self.rows.len(), self.columns);
        // The grid's lines, across it one above each row and one below, and down it one left of
        // each column and one right.
        let mut across = vec![Line::default(); (rows + 1) * columns];
        let mut down = vec![Line::default(); rows * (columns + 1)];
        // Of two alike the one put first shows: a cell's before a row's, and a row's before the
        // table's.
        let mut put = |of: Range<usize>, over: Range<usize>, border: &Sides<Line>| {
            let meet = |held: &mut Line, line: Line| {
                if line.beats(held) {
                    *held = line;
                }
            };
            for column in over.clone() {
                meet(&mut across[of.start * columns + column], border[TOP]);
                meet(&mut across[of.end * columns + column], border[BOTTOM]);
            }
            for row in of {
                meet(&mut down[row * (columns + 1) + over.start], border[LEFT]);
                meet(&mut down[row * (columns + 1) + over.end], border[RIGHT]);
            }
        };
        for cell in &self.cells {
            put(cell.rows(), cell.columns(), &cell.look.border);
        }
        for (i, row) in self.rows.iter().enumerate() {
            put(i..i + 1, 0..columns, &row.border);
        }
        put(0..rows, 0..columns, &self.look.border);
        // A row's lines stop at a cell that reaches over them.
        for cell in &self.cells {
            for row in cell.rows() {
                for column in cell.columns() {
                    if row > cell.row {
                        across[row * columns + column] = Line::default();
                    }
                    if column > cell.column {
                        down[row * (columns + 1) + column] = Line::default();
                    }
                }
            }
        }
        // Half of each line is in the box on either side of it, of the widest along that side.
        let half = |lines: &mut dyn Iterator<Item = &Line>| {
            lines.map(Line::width).fold(0.0, f64::max) / 2.0
        };
        let halves = |of: Range<usize>, over: Range<usize>| {
            let above = |row: usize| half(&mut across[row * columns..][over.clone()].iter());
            let beside = |column: usize| {
                half(&mut of.clone().map(|row| &down[row * (columns + 1) + column]))
            };
            let (above, below) = (above(of.start), above(of.end));
            [above, beside(over.end), below, beside(over.start)]
        };
        self.inset = halves(0..rows, 0..columns);
        for cell in &mut self.cells {
            let halves = halves(cell.rows(), cell.columns());
            cell.inset = std::array::from_fn(|side| halves[side] + cell.look.padding[side]);
        }
        let mut share =
            |down: bool, at: usize, step: usize, line: Line| match self.shared.last_mut() {
                Some(last)
                    if (last.down, last.at, last.along.end, last.line)
                        == (down, at, step, line) =>
                {
                    last.along.end += 1;
                }
                _ if line.width() > 0.0 => self.shared.push(Shared {
                    down,
                    at,
                    along: step..step + 1,
                    line,
                }),
                _ => {}
            };
        for (i, line) in across.into_iter().enumerate() {
            share(false, i / columns, i % columns, line);
        }
        for column in 0..=columns {
            for row in 0..rows {
                share(true, column, row, down[row * (columns + 1) + column]);
            }
        }
        // The wider over the thinner where they cross.
        self.shared
            .sort_by(|a, b| a.line.width().total_cmp(&b.line.width()));
    }

    /// How far its markup alone takes it, across or down.
    fn reach(&self) -> f64 {
        let most = |count: usize, takes: &dyn Fn(&Cell) -> (usize, f64)| {
            let mut most = vec![0.0_f64; count];
            for (at, takes) in self.cells.iter().map(takes) {
                most[at] = most[at].max(takes);
            }
            most.iter().sum::<f64>()
        };
        let px = |length| Length::px(length).unwrap_or_default();
        let wide = |c: &Cell| (c.column, c.inset[LEFT] + c.inset[RIGHT] + px(c.look.width));
        let high = |c: &Cell| (c.row, c.inset[TOP] + c.inset[BOTTOM] + px(c.look.height));
        let rows: f64 = self.rows.iter().map(|row| px(row.height)).sum();
        let (across, down) = self.around();
        let across = across + px(self.look.width) + most(self.columns, &wide);
        let down = down + px(self.look.height) + rows + most(self.rows.len(), &high);
        across.max(down)
    }

    /// What its borders and the room between its cells take across and down.
    fn around(&self) -> (f64, f64) {
        let [top, right, bottom, left] = self.inset;
        let (x, y) = self.spacing;
        (
            left + right + x * (self.columns + 1) as f64,
            top + bottom + y * (self.rows.len() + 1) as f64,
        )
    }

    /// What its columns ask for, each cell's text at least and at most so wide.
    pub fn columns(&self, text: &[(f64, f64)]) -> Vec<Column> {
        let mut columns = vec![Column::default(); self.columns];
        let asks = self.cells.iter().zip(text).map(|(cell, &(narrow, wide))| {
            let around = cell.inset[LEFT] + cell.inset[RIGHT];
            let narrow = narrow + around;
            let fixed = Length::px(cell.look.width).map(|w| (w + around).max(narrow));
            (cell, narrow, wide + around, fixed)
        });
        let (mut single, mut spans) = (Vec::new(), Vec::new());
        for ask in asks {
            if ask.0.columns == 1 {
                &mut single
            } else {
                &mut spans
            }
            .push(ask);
        }
        for (cell, narrow, wide, fixed) in single {
            let column = &mut columns[cell.column];
            column.narrow = column.narrow.max(narrow);
            column.wide = column.wide.max(wide);
            column.fixed = column.fixed.into_iter().chain(fixed).reduce(f64::max);
            if let Some(Length::Percent(share)) = cell.look.width {
                column.percent = Some(column.percent.unwrap_or_default().max(share));
            }
        }
        // What a cell over several lacks is shared among them as a wider table's room is.
        spans.sort_by_key(|(cell, ..)| cell.columns);
        for (cell, narrow, wide, fixed) in spans {
            let gaps = self.spacing.0 * (cell.columns - 1) as f64;
            let over = &mut columns[cell.columns()];
            let wide = fixed.unwrap_or(wide) - gaps;
            if wide > over.iter().map(Column::wide).sum() {
                let widths = shared(over, wide);
                for (column, wide) in over.iter_mut().zip(widths) {
                    match &mut column.fixed {
                        Some(fixed) => *fixed = wide,
                        None => column.wide = wide,
                    }
                }
            }
            let widths = shared(over, narrow - gaps);
            for (column, width) in over.iter_mut().zip(widths) {
                column.narrow = column.narrow.max(width);
            }
        }
        columns
    }

    /// How wide it is over `columns` with `room` across, a percentage being of `whole`, or as
    /// what it has a box around it shrink to where that is not known yet.
    pub fn width(&self, columns: &[Column], room: f64, whole: Option<f64>) -> f64 {
        let (around, _) = self.around();
        let least = around + columns.iter().map(|column| column.narrow).sum::<f64>();
        let width = match (self.look.width, whole) {
            (Some(Length::Px(width)), _) => width,
            (Some(Length::Percent(share)), Some(whole)) => (whole * share / 100.0).min(REACH),
            _ => (around + widest(columns)).min(room),
        };
        width.max(least)
    }

    /// The widths of `columns` in a table `width` wide.
    pub fn widths(&self, columns: &[Column], width: f64) -> Vec<f64> {
        shared(columns, width - self.around().0)
    }

    /// The room cell `i`'s text has across in columns of `widths`.
    pub fn room(&self, i: usize, widths: &[f64]) -> f64 {
        let cell = &self.cells[i];
        let gaps = self.spacing.0 * (cell.columns - 1) as f64;
        let across = widths[cell.columns()].iter().sum::<f64>() + gaps;
        across - cell.inset[LEFT] - cell.inset[RIGHT]
    }

    /// Set out in columns of `widths`, each cell's text so high, a height in percent being of
    /// `whole`, over text in `ink`.
    pub fn place(&self, widths: &[f64], text: &[f64], whole: Option<f64>, ink: Color) -> Placed {
        let px = |length| Length::px(length).unwrap_or_default();
        let mut heights: Vec<f64> = self.rows.iter().map(|row| px(row.height)).collect();
        let mut fixed: Vec<bool> = heights.iter().map(|height| *height > 0.0).collect();
        let needs = |cell: &Cell, text: f64| {
            text.max(px(cell.look.height)) + cell.inset[TOP] + cell.inset[BOTTOM]
        };
        let mut spans = Vec::new();
        for (cell, &text) in self.cells.iter().zip(text) {
            if cell.rows > 1 {
                spans.push((cell, needs(cell, text)));
                continue;
            }
            heights[cell.row] = heights[cell.row].max(needs(cell, text));
            fixed[cell.row] |= px(cell.look.height) > 0.0;
        }
        spans.sort_by_key(|(cell, _)| cell.rows);
        for (cell, needs) in spans {
            let gaps = self.spacing.1 * (cell.rows - 1) as f64;
            stretch(&mut heights[cell.rows()], &fixed[cell.rows()], needs - gaps);
        }
        let (_, around) = self.around();
        let height = match (self.look.height, whole) {
            (Some(Length::Px(height)), _) => height,
            (Some(Length::Percent(share)), Some(whole)) => (whole * share / 100.0).min(REACH),
            _ => 0.0,
        };
        stretch(&mut heights, &fixed, height - around);

        let lines = |from: f64, sizes: &[f64], gap: f64| {
            let mut at = from + gap;
            let mut lines = Vec::with_capacity(sizes.len());
            for size in sizes {
                lines.push((at, at + size));
                at += size + gap;
            }
            lines
        };
        let across = lines(self.inset[LEFT], widths, self.spacing.0);
        let down = lines(self.inset[TOP], &heights, self.spacing.1);
        let total = |sizes: &[f64], around: f64| sizes.iter().sum::<f64>() + around;
        let size = (total(widths, self.around().0), total(&heights, around));
        let boxed = |cell: &Cell| {
            let (x, y) = (across[cell.column].0, down[cell.row].0);
            let right = across[cell.columns().end - 1].1;
            let bottom = down[cell.rows().end - 1].1;
            Rect::new(x, y, right - x, bottom - y)
        };

        let mut fills = Vec::new();
        let table = Rect::new(0.0, 0.0, size.0, size.1);
        fills.extend(self.look.background.map(|color| (table, color)));
        for cell in &self.cells {
            let backgrounds = [self.rows[cell.row].background, cell.look.background];
            fills.extend(backgrounds.into_iter().flatten().map(|c| (boxed(cell), c)));
        }
        if !self.collapse {
            let boxes = self
                .cells
                .iter()
                .map(|cell| (boxed(cell), &cell.look.border));
            for (r, border) in std::iter::once((table, &self.look.border)).chain(boxes) {
                let [top, right, bottom, left] = border.map(|line| line.width());
                let sides = [
                    Rect::new(r.x, r.y, r.w, top),
                    Rect::new(r.right() - right, r.y, right, r.h),
                    Rect::new(r.x, r.bottom() - bottom, r.w, bottom),
                    Rect::new(r.x, r.y, left, r.h),
                ];
                let lines = sides.into_iter().zip(border).enumerate();
                let lines = lines.filter(|(_, (_, line))| line.width() > 0.0);
                fills.extend(lines.map(|(side, (r, line))| (r, line.color(side, ink))));
            }
        }
        for Shared {
            down: upright,
            at,
            along,
            line,
        } in &self.shared
        {
            let (over, under) = if *upright {
                (&across, &down)
            } else {
                (&down, &across)
            };
            let middle = over
                .get(*at)
                .map_or_else(|| over[at - 1].1, |(start, _)| *start);
            let wide = line.width();
            let from = under[along.start].0 - wide / 2.0;
            let long = under[along.end - 1].1 + wide / 2.0 - from;
            let mut fill = |off: f64, wide: f64, color: Color| {
                let across = middle - line.width() / 2.0 + off;
                fills.push(match upright {
                    true => (Rect::new(across, from, wide, long), color),
                    false => (Rect::new(from, across, long, wide), color),
                });
            };
            // An inset or outset line two wide has a dark half and a light one.
            if line.style == Style::Solid || wide < 2.0 {
                fill(0.0, wide, line.color.unwrap_or(ink));
            } else {
                let dark = (wide / 2.0).ceil();
                let shades = if line.style == Style::Inset {
                    [TOP, BOTTOM]
                } else {
                    [BOTTOM, TOP]
                };
                fill(0.0, dark, line.color(shades[0], ink));
                fill(dark, wide - dark, line.color(shades[1], ink));
            }
        }

        let text = self.cells.iter().zip(text).map(|(cell, text)| {
            let r = boxed(cell);
            let [top, _, bottom, left] = cell.inset;
            let spare = (r.h - top - bottom - text).max(0.0);
            let above = match cell.valign {
                VAlign::Top => 0.0,
                VAlign::Middle => spare / 2.0,
                VAlign::Bottom => spare,
            };
            Point::new(r.x + left, r.y + top + above)
        });
        Placed {
            size,
            text: text.collect(),
            fills,
        }
    }
}

impl Cell {
    fn rows(&self) -> Range<usize> {
        self.row..self.row + self.rows
    }

    fn columns(&self) -> Range<usize> {
        self.column..self.column + self.columns
    }
}

/// What `columns` take with none of their text wrapped, and wide enough for the share of the
/// table each percentage is.
fn widest(columns: &[Column]) -> f64 {
    let all: f64 = columns.iter().map(Column::wide).sum();
    let (mut widest, mut rest, mut left) = (all, all, 100.0_f64);
    for column in columns {
        if let Some(percent) = column.percent.map(|p| p.min(left)) {
            widest = widest.max(column.wide() * 100.0 / percent.max(f64::EPSILON));
            (rest, left) = (rest - column.wide(), left - percent);
        }
    }
    if left < 100.0 {
        widest = widest.max(rest * 100.0 / left.max(f64::EPSILON));
    }
    // A sliver of a percentage asks for no end of room.
    widest.min(all.max(REACH))
}

/// `width` shared among `columns`, at least their narrowest: first the percentages have their
/// share, then the fixed ones their width, then the others their text's, what lies between two of
/// these steps in proportion to what each still lacks; and past all of it the others grow in
/// proportion to their text, else the fixed ones to their width, else the percentages.
fn shared(columns: &[Column], width: f64) -> Vec<f64> {
    let mut left = 100.0_f64;
    let shares: Vec<Option<f64>> = (columns.iter())
        .map(|column| {
            let percent = column.percent?.min(left);
            left -= percent;
            Some((width * percent / 100.0).max(column.narrow))
        })
        .collect();
    let step = |step: usize| -> Vec<f64> {
        let widths = columns.iter().zip(&shares);
        let widths = widths.map(|(column, share)| match (share, column.fixed) {
            (Some(share), _) if step >= 1 => *share,
            (None, Some(_)) if step >= 2 => column.wide(),
            (None, None) if step >= 3 => column.wide(),
            _ => column.narrow,
        });
        widths.collect()
    };
    let mut from = step(0);
    for to in (1..=3).map(step) {
        let (least, most) = (from.iter().sum::<f64>(), to.iter().sum::<f64>());
        if width <= most {
            let share = match most > least {
                true => ((width - least) / (most - least)).max(0.0),
                false => 0.0,
            };
            return from
                .iter()
                .zip(to)
                .map(|(a, b)| a + (b - a) * share)
                .collect();
        }
        from = to;
    }
    let grows: [&dyn Fn(usize) -> f64; 4] = [
        &|i| match (columns[i].percent, columns[i].fixed) {
            (None, None) => columns[i].wide(),
            _ => 0.0,
        },
        &|i| columns[i].percent.map_or(columns[i].wide(), |_| 0.0),
        &|i| columns[i].percent.unwrap_or_default(),
        &|_| 1.0,
    ];
    grow(&mut from, width, &grows);
    from
}

/// `heights` stretched to `height` where they fall short of it: the rows no height is given for in
/// proportion to their own, else the empty ones of those, else all of them.
fn stretch(heights: &mut [f64], fixed: &[bool], height: f64) {
    let own = heights.to_vec();
    let free = |i: usize, takes: f64| if fixed[i] { 0.0 } else { takes };
    let grows: [&dyn Fn(usize) -> f64; 4] = [
        &|i| free(i, own[i]),
        &|i| free(i, 1.0),
        &|i| own[i],
        &|_| 1.0,
    ];
    grow(heights, height, &grows);
}

/// What `sizes` fall short of `size` by, shared as the first of `grows` that gives any a part.
fn grow(sizes: &mut [f64], size: f64, grows: &[&dyn Fn(usize) -> f64]) {
    let extra = size - sizes.iter().sum::<f64>();
    if extra <= 0.0 {
        return;
    }
    for part in grows {
        let all: f64 = (0..sizes.len()).map(part).sum();
        if all > 0.0 {
            for (i, size) in sizes.iter_mut().enumerate() {
                *size += extra * part(i) / all;
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label::{html_runs, html_to_runs};

    /// The table `html` is, read at 12 pixels.
    fn table(html: &str) -> Table {
        let runs = html_runs(html, 12.0, false);
        let table = runs.into_iter().find_map(|run| match run {
            Run::Block(block) => block.table,
            _ => None,
        });
        *table.expect("a table")
    }

    fn near(got: &[f64], want: &[f64]) {
        let near = |(a, b): (&f64, &f64)| (a - b).abs() < 0.02;
        assert!(
            got.len() == want.len() && got.iter().zip(want).all(near),
            "{got:?} is not {want:?}"
        );
    }

    /// The widths Chromium 1260 lays the same tables' columns out in, given its cells' own
    /// narrowest and widest text.
    #[test]
    fn columns_are_as_wide_as_chromium_has_them() {
        let widths = |html: &str, text: &[(f64, f64)], room: f64, whole: Option<f64>| {
            let table = table(html);
            let columns = table.columns(text);
            table.widths(&columns, table.width(&columns, room, whole))
        };
        let same = |w: f64| (w, w);
        // Stretched in proportion to their text, a title over both taking its part of it.
        near(
            &widths(
                "<table width='100%' cellpadding=2 cellspacing=0><tr><td>FK1<td>foreignKey</table>",
                &[same(21.34), same(54.66)],
                180.0,
                Some(180.0),
            ),
            &[54.3, 125.7],
        );
        let title =
            "<table border=1 cellspacing=0><tr><td colspan=100000>t<tr><td>a<td>bbbb</table>";
        near(
            &widths(
                title,
                &[same(201.47), same(6.6875), same(26.703)],
                300.0,
                None,
            ),
            &[53.05, 152.42],
        );
        // Wrapped, what is past the narrowest is shared in proportion to what the text lacks.
        let two = "<table cellspacing=0 cellpadding=0><tr><td>a<td>b</table>";
        near(
            &widths(two, &[(20.0, 100.0), (30.0, 230.0)], 120.0, None),
            &[40.0, 80.0],
        );
        near(
            &widths(two, &[(20.0, 100.0), (30.0, 230.0)], 0.0, None),
            &[20.0, 30.0],
        );
        // A percentage and a width hold, and the rest is the others'.
        near(
            &widths(
                "<table width='100%' cellspacing=0><tr><td width='10%'>a<td width=50>b<td>c<td>d</table>",
                &[same(6.6875), same(26.703), same(6.0), same(26.703)],
                400.0,
                Some(400.0),
            ),
            &[40.0, 52.0, 67.13, 240.87],
        );
        let shares = "<table cellspacing=0><tr><td width='20%'>aaaa<td>bbbb</table>";
        near(
            &widths(shares, &[same(26.703); 2], 400.0, None),
            &[28.7, 114.8],
        );
        let both =
            "<table width='100%' cellspacing=0><tr><td width='10%'>a<td width='20%'>b</table>";
        near(
            &widths(both, &[same(6.0); 2], 400.0, Some(400.0)),
            &[133.33, 266.67],
        );
        let fixed = "<table width='100%' cellspacing=0><tr><td width=50>a<td width=100>b</table>";
        near(
            &widths(fixed, &[same(6.0); 2], 400.0, Some(400.0)),
            &[135.06, 264.94],
        );
    }

    #[test]
    fn rows_are_stretched_to_the_height_as_chromium_has_them() {
        let html = "<table width='100%' style='height:100%' border=1 cellspacing=0>\
            <tr height=30><td>a</tr><tr><td valign=bottom>b</tr><tr><td></tr><tr><td>c<br>d</table>";
        let table = table(html);
        let place = |whole| table.place(&[198.0], &[14.39, 14.39, 0.0, 28.78], whole, Color::BLACK);
        let placed = place(Some(200.0));
        near(&[placed.size.0, placed.size.1], &[200.0, 200.0]);
        // Each cell's text 2 below its row's top but for what its row has to spare.
        let at: Vec<f64> = placed.text.iter().map(|at| at.y).collect();
        near(&at, &[8.8, 70.6, 93.1, 134.7]);
        // With no height to take a share of, its rows are as high as their text.
        near(&[place(None).size.1], &[2.0 + 30.0 + 18.39 + 4.0 + 32.78]);
    }

    /// Collapsed borders are shared by the boxes they part, the widest showing, and a row's stop
    /// at a cell that spans it.
    #[test]
    fn borders_collapse_onto_the_grid() {
        let html = "<table border=1 style='border-collapse:collapse;width:40px;height:40px'>\
            <tr><td rowspan=2><td></tr><tr style='border:1px solid #98bf21'>\
            <td style='border-bottom:3px solid red;background:rgb(0, 255, 0)'></table>";
        let table = table(html);
        let widths = table.widths(&table.columns(&[(0.0, 0.0); 3]), 40.0);
        near(&widths, &[19.5, 19.5]);
        let placed = table.place(&widths, &[0.0; 3], None, Color::BLACK);
        let (red, green) = (Color::rgb(255, 0, 0), Color::rgb(0x98, 0xbf, 0x21));
        let row = placed.fills.iter().find(|(_, color)| *color == green);
        let (at, _) = row.expect("the row's border");
        assert_eq!((at.x, at.w, at.h), (19.5, 20.5, 1.0));
        let (last, color) = placed.fills.last().copied().expect("the widest line");
        assert_eq!((last.x, last.y, last.h, color), (18.5, 37.0, 3.0, red));
        assert_eq!(placed.fills[0].1, Color::rgb(0, 255, 0));
        near(&[placed.size.0, placed.size.1], &[40.0, 40.0]);
    }

    /// `border=1` alone shades a table's and its cells' sides as Chromium does over black text.
    #[test]
    fn separate_borders_are_shaded() {
        let table = table("<table border=1 bgcolor='#ffff00'><tr><td></table>");
        let placed = table.place(&[4.0], &[0.0], None, Color::BLACK);
        let (dark, light) = (Color::rgb(84, 84, 84), Color::rgb(168, 168, 168));
        let colors: Vec<Color> = placed.fills.iter().map(|(_, color)| *color).collect();
        let yellow = Color::rgb(255, 255, 0);
        assert_eq!(
            colors,
            [yellow, light, dark, dark, light, dark, light, light, dark]
        );
        assert_eq!(placed.fills[5].0, Rect::new(3.0, 3.0, 4.0, 1.0));
        assert_eq!(placed.size, (10.0, 10.0));
    }

    /// A cell under `border=1` has its borders in the row's colour, and a row in the table's, where
    /// one with a border of its own has it in its text's (Chromium's computed styles).
    #[test]
    fn a_border_takes_the_colour_of_the_box_around_it() {
        let [red, blue, teal] = ["#ff0000", "#0000ff", "#008080"].map(Color::parse);
        for (html, colors) in [
            (
                "<table border=1 style='border:2px solid blue'><tr><td><td style='border-style:solid'>",
                [blue; 2],
            ),
            (
                "<table border=1 bordercolor=red><tr><td><td style='border:1px solid'>",
                [red, None],
            ),
            (
                "<table border=1><tr style='border:1px solid blue'><td><td>",
                [blue; 2],
            ),
            (
                "<table border=1 bordercolor=red><tr style='border:1px solid;color:teal'><td><td>",
                [teal; 2],
            ),
            (
                "<table style='border:2px solid blue'><tr><td style='border:1px solid'><td>",
                [None; 2],
            ),
        ] {
            let table = table(html);
            let have = table.cells.iter().map(|cell| cell.look.border[LEFT].color);
            assert_eq!(have.collect::<Vec<_>>(), colors, "{html}");
        }
    }

    /// A stranger's table costs no more than its text: past the bounds it is lines, and what is
    /// within them asks for no more room than they allow.
    #[test]
    fn a_table_past_its_bounds_is_lines_of_text() {
        let cells = |n: usize| "<tr><td>a</td><td>b</td></tr>".repeat(n / 2);
        for wild in [
            cells(SLOTS + 2),
            "<tr></tr>".repeat(SLOTS + 1) + &cells(2),
            // A grid of few cells and many slots.
            "<tr><td>a</td></tr>".repeat(40) + "<tr>" + &"<td>a</td>".repeat(40),
            "<tr><td rowspan=0>a</td></tr>".repeat(40),
            // Tables that are only together too many.
            cells(SLOTS / 2) + "</table><table>" + &cells(SLOTS / 2 + 2),
            "<tr><td width='1e9'>a</td></tr>".to_string(),
            "<tr><td style='padding:1e9px'>a</td></tr>".to_string(),
            "<tr><td style='border:99999px solid'>a</td></tr>".to_string(),
        ] {
            let html = format!("x<table border=1>{wild}</table>");
            assert_eq!(html_runs(&html, 12.0, false), html_to_runs(&html, false));
        }
        for wild in [
            "width=1e9",
            "cellpadding=99999",
            "cellspacing=99999",
            "border=99999",
        ] {
            let html = format!("<table {wild}><tr><td>a</td></tr></table>");
            assert_eq!(html_runs(&html, 12.0, false), html_to_runs(&html, false));
        }
        let most = table(&format!("<table>{}</table>", cells(SLOTS)));
        assert_eq!((most.cells.len(), most.columns), (SLOTS, 2));

        let spans = table("<table><tr><td colspan=100000 rowspan=100000>a<td>b<tr><td>c</table>");
        assert_eq!((spans.columns, spans.rows.len()), (2, 2));
        let sliver = table("<table width='1e9%'><tr><td width='1e-9%'>a</table>");
        let columns = sliver.columns(&[(6.0, 6.0)]);
        for whole in [None, Some(1e6)] {
            assert!(sliver.width(&columns, f64::INFINITY, whole) <= REACH + 6.0);
        }
    }
}
