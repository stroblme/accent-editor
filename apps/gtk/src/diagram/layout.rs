//! A label's text laid out for [`super::paint`]: its blocks as Pango layouts, and its formulas
//! where those set them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use accent_core::markdown::Macros;
use accent_drawio::label::{self, Block, PLAIN};
use accent_drawio::scene::{Font, line_height, wrap_width};
use accent_drawio::table::{Column, Table};
use accent_drawio::{Align, Color, Marks, Prim, Rect, Run};
use gtk::pango;
use gtk::prelude::*;

use super::paint::Tint;
use crate::math;

/// A label laid out at a scale: its parts, its rules' lines and its tables' backgrounds and
/// borders in their colours, the box they take and their first baseline in the layout's pixels, and
/// in page units each line's top and its font's ascent and descent.
#[derive(Clone)]
pub(super) struct Laid {
    pub scale: f64,
    pub parts: Rc<[Part]>,
    pub fills: Rc<[(Rect, Color)]>,
    pub block: Rect,
    pub baseline: f64,
    pub tops: Rc<[f64]>,
    pub metrics: (f64, f64),
}

/// A block of a laid-out label or a list item's marker, where it is in the label's pixels, the
/// number of its first line among the label's, and its formulas where Pango set their
/// placeholders.
pub(super) struct Part {
    pub layout: pango::Layout,
    pub at: (f64, f64),
    pub first: usize,
    pub formulas: Rc<[Set]>,
}

/// A formula in a laid-out label, and the left end of its baseline in the layout's pixels.
pub(super) struct Set {
    pub formula: Rc<accent_math::Layout>,
    pub at: (f32, f32),
}

/// What a byte range of a label's text is.
#[derive(Debug, PartialEq)]
enum Span {
    Text(Marks),
    /// A formula's TeX, shown dimmed: it does not lay out.
    Source,
    /// A formula's placeholder, which Pango gives the room the formula takes.
    Formula {
        formula: Rc<accent_math::Layout>,
        display: bool,
    },
}

/// The character a formula's room is kept by.
const PLACEHOLDER: char = '\u{FFFC}';

/// A label's text as one string, with what each byte range is. A formula `laid` lays out is a
/// [`PLACEHOLDER`], a display formula on a line of its own; one it does not is its source.
fn text_of(
    runs: &[Run],
    laid: impl Fn(&str, bool) -> Option<Rc<accent_math::Layout>>,
) -> (String, Vec<(Range<usize>, Span)>) {
    let (mut text, mut spans) = (String::new(), Vec::new());
    for (i, run) in runs.iter().enumerate() {
        let start = text.len();
        match run {
            Run::Text { text: t, marks } => {
                text.push_str(t);
                spans.push((start..text.len(), Span::Text(marks.clone())));
            }
            Run::Math { tex, display } => match laid(tex, *display) {
                Some(formula) => {
                    if *display && !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    let start = text.len();
                    text.push(PLACEHOLDER);
                    let span = Span::Formula {
                        formula,
                        display: *display,
                    };
                    spans.push((start..text.len(), span));
                    if *display && !matches!(runs.get(i + 1), None | Some(Run::Break)) {
                        text.push('\n');
                    }
                }
                None => {
                    match display {
                        true => text.push_str(&format!("$${tex}$$")),
                        false => text.push_str(&format!("\\({tex}\\)")),
                    }
                    spans.push((start..text.len(), Span::Source));
                }
            },
            Run::Break => text.push('\n'),
            // A block is a layout of its own ([`lay_out`]).
            Run::Block(_) => {}
        }
    }
    (text, spans)
}

/// The Pango layouts of label `prim` at `scale`, one for each of its blocks and list markers and
/// of those of its tables' cells, wrapped where it wraps and its lines as far apart as draw.io
/// sets them, its runs' own colours through `tint`, and where its formulas are set; `None` for
/// anything but a label. A formula is laid out at the label's font size, in page units, so a zoom
/// lays out only the Pango layouts again, and read after `declared`.
pub(super) fn lay_out(
    widget: &gtk::Widget,
    prim: &Prim,
    scale: f64,
    tint: Tint,
    declared: &Macros,
) -> Option<Laid> {
    let Prim::Text {
        rect,
        align,
        wrap,
        full,
        tall,
        html,
        font,
        runs,
        ..
    } = prim
    else {
        return None;
    };
    let mut desc = pango::FontDescription::new();
    desc.set_family(&face(widget, &font.family));
    desc.set_absolute_size(f64::from(units(font.size * scale)));
    if font.bold {
        desc.set_weight(pango::Weight::Bold);
    }
    if font.italic {
        desc.set_style(pango::Style::Italic);
    }
    let metrics = (widget.pango_context().load_font(&desc)).map(|f| f.metrics(None));
    let metrics = metrics.map_or((0.0, 0.0), |m| {
        (pixels(m.ascent()) / scale, pixels(m.descent()) / scale)
    });
    let setting = Setting {
        widget,
        scale,
        tint,
        declared,
        font,
        desc,
        html: *html,
        wrap: *wrap,
        metrics,
    };
    let mut pieces = setting.pieces(runs);
    let alone = !full
        && matches!(&pieces[..], [Piece { block, kind: Kind::Text(..), .. }] if **block == PLAIN);
    // What the label's lines have across, and the width they take: its room, for one that fills
    // it or has a line that wraps, else its widest line's, as an inline block shrinks to fit.
    let room = match (*full, *wrap) {
        (true, _) => scale * rect.w,
        (_, true) => scale * wrap_width(rect.w),
        _ => 0.0,
    };
    let mut width = if *full { room } else { 0.0 };
    for piece in &mut pieces {
        width = width.max(setting.fit(piece, room, alone));
    }
    let mut flow = setting.place(pieces, width, *align, tall.then_some(rect.h));
    let mut block = Rect::new(0.0, 0.0, width, flow.height);
    if *wrap || *full {
        block.x = share(*align) * (scale * wrap_width(rect.w) - width);
    }
    for part in &mut flow.parts {
        part.at.0 += block.x;
    }
    for (fill, _) in &mut flow.fills {
        fill.x += block.x;
    }
    if alone {
        let r = flow.parts.first()?.layout.extents().1;
        let [x, y, w, h] = [r.x(), r.y(), r.width(), r.height()].map(pixels);
        block = Rect::new(x, y, w, h);
    }
    Some(Laid {
        scale,
        parts: flow.parts.into(),
        fills: flow.fills.into(),
        block,
        baseline: flow.baseline.unwrap_or_default(),
        tops: flow.tops.into(),
        metrics,
    })
}

/// Pango's units of `pixels`.
fn units(pixels: f64) -> i32 {
    (pixels * f64::from(pango::SCALE)) as i32
}

fn pixels(units: i32) -> f64 {
    f64::from(units) / f64::from(pango::SCALE)
}

/// The part of the room to spare that is before what is aligned so.
fn share(align: Align) -> f64 {
    match align {
        Align::Left => 0.0,
        Align::Center => 0.5,
        Align::Right => 1.0,
    }
}

/// What a label's text is set with.
struct Setting<'a> {
    widget: &'a gtk::Widget,
    scale: f64,
    tint: Tint,
    declared: &'a Macros,
    font: &'a Font,
    desc: pango::FontDescription,
    html: bool,
    wrap: bool,
    /// The font's ascent and descent in page units.
    metrics: (f64, f64),
}

/// A block of a label or of a cell before it has its place, and how wide what is in it is.
struct Piece<'a> {
    block: &'a Block,
    kind: Kind<'a>,
    own: f64,
}

enum Kind<'a> {
    Text(pango::Layout, Vec<(Range<usize>, Span)>),
    Table {
        table: &'a Table,
        columns: Vec<Column>,
        cells: Vec<Vec<Piece<'a>>>,
    },
    /// A rule, or the margin a label ends with.
    Bare,
}

/// Blocks set one below the other, as [`Laid`] has a label's.
#[derive(Default)]
struct Flow {
    parts: Vec<Part>,
    fills: Vec<(Rect, Color)>,
    tops: Vec<f64>,
    baseline: Option<f64>,
    height: f64,
}

impl Setting<'_> {
    /// The blocks of `runs`, none of their lines wrapped.
    fn pieces<'r>(&self, runs: &'r [Run]) -> Vec<Piece<'r>> {
        let blocks = label::blocks(runs);
        let last = blocks.len().saturating_sub(1);
        let pieces = blocks.into_iter().enumerate().map(|(i, (block, lines))| {
            let margin = i == last && lines.is_empty() && block.marker.is_none();
            let (kind, own) = if let Some(table) = block.table.as_deref() {
                let cells: Vec<_> = (table.cells.iter())
                    .map(|cell| self.pieces(&cell.runs))
                    .collect();
                let text: Vec<_> = cells.iter().map(|cell| self.across(cell)).collect();
                let columns = table.columns(&text);
                let kind = Kind::Table {
                    table,
                    columns,
                    cells,
                };
                (kind, 0.0)
            } else if margin || block.rule.is_some() {
                (Kind::Bare, 0.0)
            } else {
                let (layout, spans) = self.text(lines, block.pre);
                let own = pixels(layout.extents().1.width());
                (Kind::Text(layout, spans), own)
            };
            Piece { block, kind, own }
        });
        pieces.collect()
    }

    /// How wide the text of a cell's `pieces` is at the least, wrapped at every word where the
    /// label wraps, and at the most, in page units.
    fn across(&self, pieces: &[Piece]) -> (f64, f64) {
        let (mut narrow, mut wide) = (0.0_f64, 0.0_f64);
        for Piece { block, kind, own } in pieces {
            let Kind::Text(layout, _) = kind else {
                continue;
            };
            let mut least = *own;
            if self.wrap && !block.pre {
                layout.set_wrap(pango::WrapMode::Word);
                layout.set_width(1);
                least = pixels(layout.extents().1.width());
                layout.set_width(-1);
            }
            let beside = block.indent + block.right;
            narrow = narrow.max(least / self.scale + beside);
            wide = wide.max(own / self.scale + beside);
        }
        (narrow, wide)
    }

    /// Wrap `piece` where it is wider than `room`, or in any case when it is `alone`, and say how
    /// wide it is with what is beside it.
    fn fit(&self, piece: &mut Piece, room: f64, alone: bool) -> f64 {
        let (left, right) = self.sides(piece.block);
        match &piece.kind {
            Kind::Bare => return 0.0,
            Kind::Text(layout, _) => {
                if self.wrap && !piece.block.pre && (alone || piece.own > room - left - right) {
                    piece.own = room - left - right;
                    layout.set_width(units(piece.own).max(1));
                    // Words only: draw.io's labels let a word too long for its box run over rather
                    // than break it (CSS `word-wrap: normal`).
                    layout.set_wrap(pango::WrapMode::Word);
                }
            }
            Kind::Table { table, columns, .. } => {
                let room = (room - left - right) / self.scale;
                piece.own = table.width(columns, room, None) * self.scale;
            }
        }
        left + piece.own + right
    }

    /// `pieces` one below the other across `width`, aligned as `align` unless they say otherwise,
    /// a table's height in percent being of `tall` page units.
    fn place(&self, pieces: Vec<Piece>, width: f64, align: Align, tall: Option<f64>) -> Flow {
        let scale = self.scale;
        let mut flow = Flow::default();
        for Piece { block, kind, own } in pieces {
            flow.height += block.above * scale;
            let y = flow.height;
            let (left, right) = self.sides(block);
            let first = flow.tops.len();
            let base = match kind {
                Kind::Bare => {
                    for (high, color) in block.rule.into_iter().flatten() {
                        let across = width - left - right;
                        let line = Rect::new(left, flow.height, across, high * scale);
                        flow.fills.push((line, color));
                        flow.height += line.h;
                    }
                    None
                }
                Kind::Text(layout, spans) => {
                    let align = block.align.unwrap_or(align);
                    layout.set_alignment(match align {
                        Align::Left => pango::Alignment::Left,
                        Align::Center => pango::Alignment::Center,
                        Align::Right => pango::Alignment::Right,
                    });
                    let mut iter = layout.iter();
                    flow.tops.push((y + pixels(iter.line_yrange().0)) / scale);
                    while iter.next_line() {
                        flow.tops.push((y + pixels(iter.line_yrange().0)) / scale);
                    }
                    let base = y + pixels(layout.baseline());
                    let spare = (width - (left + own + right)).max(0.0);
                    flow.height += pixels(layout.extents().1.height());
                    flow.parts.push(Part {
                        formulas: set(&layout, &spans),
                        layout,
                        at: (left + share(align) * spare, y),
                        first,
                    });
                    Some(base)
                }
                Kind::Table {
                    table,
                    columns,
                    cells,
                } => {
                    let room = (width - left - right) / scale;
                    let across = table.width(&columns, room, Some(room));
                    let widths = table.widths(&columns, across);
                    let cells = cells.into_iter().zip(&table.cells).enumerate();
                    let cells = cells.map(|(i, (mut pieces, cell))| {
                        let room = table.room(i, &widths) * scale;
                        for piece in &mut pieces {
                            // A 64th of a unit to spare, for text as wide as its column to stay on
                            // its line.
                            self.fit(piece, room + scale / 64.0, false);
                        }
                        self.place(pieces, room, cell.align.unwrap_or(align), None)
                    });
                    let cells: Vec<Flow> = cells.collect();
                    let heights: Vec<f64> = cells.iter().map(|text| text.height / scale).collect();
                    let placed = table.place(&widths, &heights, tall, self.font.color);
                    let x = left + share(table.align) * ((room - across) * scale).max(0.0);
                    let fills = placed.fills.into_iter().map(|(r, color)| {
                        let (w, h) = (r.w * scale, r.h * scale);
                        (Rect::new(x + r.x * scale, y + r.y * scale, w, h), color)
                    });
                    flow.fills.extend(fills);
                    let mut base = None;
                    for (text, at) in cells.into_iter().zip(placed.text) {
                        let down = y + at.y * scale;
                        base = base.or(text.baseline.map(|base| down + base));
                        flow.put(text, (x + at.x * scale, down), scale);
                    }
                    flow.height += placed.size.1 * scale;
                    base
                }
            };
            let Some(base) = base else {
                continue;
            };
            flow.baseline.get_or_insert(base);
            if let Some((marker, marks)) = block.marker.as_ref().filter(|(m, _)| !m.is_empty()) {
                let (layout, at) = self.marker(marker, marks, left, base);
                flow.parts.push(Part {
                    layout,
                    at,
                    first,
                    formulas: Rc::default(),
                });
            }
        }
        flow
    }

    /// What `block` stands in from the left and from the right.
    fn sides(&self, block: &Block) -> (f64, f64) {
        (block.indent * self.scale, block.right * self.scale)
    }

    /// A list item's `marker` in `marks`, left of `left`, and where it goes on the item's first
    /// baseline, `base`.
    fn marker(
        &self,
        marker: &str,
        marks: &Marks,
        left: f64,
        base: f64,
    ) -> (pango::Layout, (f64, f64)) {
        let (scale, font) = (self.scale, self.font);
        let size = marks.size.unwrap_or(font.size);
        let set_at = |size| {
            let (text, mut marks) = (marker.to_string(), marks.clone());
            marks.size = Some(size);
            self.text(&[Run::Text { text, marks }], false).0
        };
        let mut sign = set_at(size);
        let (ink, all) = sign.extents();
        let mut at = (left - pixels(all.width()), base - pixels(sign.baseline()));
        // Chromium ends a number where the item starts, and draws a shape as large and as far
        // from it as the font's ascent says (`ListMarker::InlineMarginsForOutside`,
        // `RelativeSymbolMarkerRect`): the character's ink takes that box.
        if marker.starts_with([label::DISC, label::CIRCLE, label::SQUARE]) {
            let ascent = (self.metrics.0 * size / font.size).round();
            let off = (ascent * 2.0 / 3.0).floor();
            let side = ((off + 1.0) / 2.0).floor();
            let up = ascent - (3.0 * (ascent - off) / 2.0).floor() - side / 2.0;
            sign = set_at(size * side * scale / pixels(ink.width()).max(1.0));
            let ink = sign.extents().0;
            let middle = |at: i32, long: i32| pixels(at) + pixels(long) / 2.0;
            at.0 = left - (off + 7.0 - side / 2.0) * scale - middle(ink.x(), ink.width());
            at.1 = base - up * scale - middle(ink.y(), ink.height());
        }
        (sign, at)
    }

    /// `runs` as one layout, not wrapped, with what each byte range of its text is; `pre` in the
    /// monospace face.
    fn text(&self, runs: &[Run], pre: bool) -> (pango::Layout, Vec<(Range<usize>, Span)>) {
        let (widget, scale, font) = (self.widget, self.scale, self.font);
        let px = |size: f64| units(size * scale);
        let (text, spans) = text_of(runs, |tex, display| {
            math::formula(widget, tex, display, font.size as f32, self.declared)
        });
        let layout = widget.create_pango_layout(Some(&text));
        layout.set_font_description(Some(&self.desc));
        let attrs = pango::AttrList::new();
        let put = |mut attr: pango::Attribute, range: &Range<usize>| {
            attr.set_start_index(range.start as u32);
            attr.set_end_index(range.end as u32);
            attrs.insert(attr);
        };
        if font.underline {
            put(
                pango::AttrInt::new_underline(pango::Underline::Single).into(),
                &(0..text.len()),
            );
        }
        if pre {
            let face = face(widget, "monospace");
            put(
                pango::AttrString::new_family(&face).into(),
                &(0..text.len()),
            );
        }
        // Each run's lines as far apart as its size sets them; a formula keeps the room it is
        // given, as the inline block MathJax sets one in does.
        let line =
            |size: f64| pango::AttrInt::new_line_height_absolute(px(line_height(size, self.html)));
        put(line(font.size).into(), &(0..text.len()));
        for (range, span) in &spans {
            let marks = match span {
                Span::Text(marks) => marks,
                Span::Source => {
                    put(pango::AttrString::new_family("monospace").into(), range);
                    put(
                        pango::AttrInt::new_foreground_alpha(u16::MAX / 5 * 3).into(),
                        range,
                    );
                    continue;
                }
                Span::Formula {
                    formula: f,
                    display,
                } => {
                    let units =
                        |v: f32| (f64::from(v) * scale * f64::from(pango::SCALE)).round() as i32;
                    let (ascent, height) = (units(f.ascent), units(f.ascent + f.descent));
                    let ink = pango::Rectangle::new(0, -ascent, units(f.width), height);
                    // A display formula's line has an em of room above and below it, as MathJax's
                    // display container has (`margin: .7em 0; padding: .3em 2px`).
                    let em = if *display { px(font.size) } else { 0 };
                    let room = pango::Rectangle::new(0, -ascent - em, ink.width(), height + 2 * em);
                    put(pango::AttrShape::new(&ink, &room).into(), range);
                    put(pango::AttrFloat::new_line_height(1.0).into(), range);
                    continue;
                }
            };
            if marks.bold {
                put(
                    pango::AttrInt::new_weight(pango::Weight::Bold).into(),
                    range,
                );
            }
            if marks.italic {
                put(
                    pango::AttrInt::new_style(pango::Style::Italic).into(),
                    range,
                );
            }
            if marks.underline {
                put(
                    pango::AttrInt::new_underline(pango::Underline::Single).into(),
                    range,
                );
            }
            if let Some(c) = marks.color.map(|c| self.tint.colour(c)) {
                let wide = |v: u8| u16::from(v) * 257;
                put(
                    pango::AttrColor::new_foreground(wide(c.r), wide(c.g), wide(c.b)).into(),
                    range,
                );
            }
            if let Some(size) = marks.size {
                put(pango::AttrSize::new_size_absolute(px(size)).into(), range);
                put(line(size).into(), range);
            }
        }
        layout.set_attributes(Some(&attrs));
        super::render::embed_as_drawn(&layout);
        (layout, spans)
    }
}

impl Flow {
    /// Take the blocks of a cell in, their corner at `(x, y)`.
    fn put(&mut self, cell: Flow, (x, y): (f64, f64), scale: f64) {
        let first = self.tops.len();
        self.tops
            .extend(cell.tops.into_iter().map(|top| top + y / scale));
        self.fills
            .extend((cell.fills.into_iter()).map(|(fill, color)| (fill.translate(x, y), color)));
        self.parts.extend(cell.parts.into_iter().map(|part| Part {
            at: (part.at.0 + x, part.at.1 + y),
            first: part.first + first,
            ..part
        }));
    }
}

/// The family the CSS family list `css` is drawn in (`super::face`), asked of Pango once a list.
fn face(widget: &gtk::Widget, css: &str) -> String {
    thread_local! {
        static CHOSEN: RefCell<HashMap<String, String>> = RefCell::default();
    }
    CHOSEN.with_borrow_mut(|chosen| {
        let context = widget.pango_context();
        let matched = |family: &str| {
            let mut desc = pango::FontDescription::new();
            desc.set_family(family);
            desc.set_absolute_size(f64::from(12 * pango::SCALE));
            let font = context.load_font(&desc)?;
            Some(font.describe().family()?.to_string())
        };
        let face = chosen.entry(css.to_string());
        let face = face.or_insert_with(|| super::face::chosen(css, matched));
        face.clone()
    })
}

/// Where Pango set each formula of `spans` in `layout`: its placeholder's left end and line's
/// baseline.
fn set(layout: &pango::Layout, spans: &[(Range<usize>, Span)]) -> Rc<[Set]> {
    let mut formulas = spans
        .iter()
        .filter_map(|(range, span)| match span {
            Span::Formula { formula, .. } => Some((range.start, formula)),
            _ => None,
        })
        .peekable();
    let mut sets = Vec::new();
    let mut iter = layout.iter();
    let px = |v: i32| v as f32 / pango::SCALE as f32;
    while let Some(&(start, formula)) = formulas.peek() {
        if iter.index() as usize == start {
            let at = (px(iter.char_extents().x()), px(iter.baseline()));
            sets.push(Set {
                formula: formula.clone(),
                at,
            });
            formulas.next();
        } else if !iter.next_char() {
            break;
        }
    }
    sets.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A formula that lays out is a placeholder, a display one on a line of its own; one that
    /// does not is its source.
    #[test]
    fn runs_become_one_string_with_their_marks() {
        let bold = Marks {
            bold: true,
            ..Marks::default()
        };
        let math = |tex: &str, display| Run::Math {
            tex: tex.into(),
            display,
        };
        let runs = [
            Run::Text {
                text: "ab".into(),
                marks: bold.clone(),
            },
            math("x^2", false),
            math("y", true),
            math("bad", false),
        ];
        let formula = Rc::new(accent_math::Layout {
            width: 10.0,
            ascent: 8.0,
            descent: 2.0,
            items: Vec::new(),
        });
        let (text, spans) = text_of(&runs, |tex, _| (tex != "bad").then(|| formula.clone()));
        assert_eq!(text, "ab\u{FFFC}\n\u{FFFC}\n\\(bad\\)");
        assert_eq!(spans[0], (0.."ab".len(), Span::Text(bold)));
        let laid = |display| Span::Formula {
            formula: formula.clone(),
            display,
        };
        assert_eq!(spans[1].1, laid(false));
        assert_eq!(
            (&text[spans[2].0.clone()], &spans[2].1),
            ("\u{FFFC}", &laid(true))
        );
        assert_eq!(
            (&text[spans[3].0.clone()], &spans[3].1),
            ("\\(bad\\)", &Span::Source)
        );
    }
}
