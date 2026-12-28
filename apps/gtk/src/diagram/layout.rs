//! A label's text laid out for [`super::paint`]: its blocks as Pango layouts, and its formulas
//! where those set them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use accent_core::markdown::Macros;
use accent_drawio::label::{self, Block};
use accent_drawio::scene::{line_height, wrap_width};
use accent_drawio::{Align, Color, Marks, Prim, Rect, Run};
use gtk::pango;
use gtk::prelude::*;

use super::paint::Tint;
use crate::math;

/// A label laid out at a scale: its parts, its rules' lines in their colours, the box they take
/// and their first baseline in the layout's pixels, and in page units each line's top and its
/// font's ascent and descent.
#[derive(Clone)]
pub(super) struct Laid {
    pub scale: f64,
    pub parts: Rc<[Part]>,
    pub rules: Rc<[(Rect, Color)]>,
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

/// The Pango layouts of label `prim` at `scale`, one for each of its blocks and list markers,
/// wrapped where it wraps and its lines as far apart as draw.io sets them, its runs' own colours
/// through `tint`, and where its formulas are set; `None` for anything but a label. A formula is
/// laid out at the label's font size, in page units, so a zoom lays out only the Pango layouts
/// again, and read after `declared`.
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
        html,
        font,
        runs,
        ..
    } = prim
    else {
        return None;
    };
    let px = |size: f64| (size * scale * f64::from(pango::SCALE)) as i32;
    let mut desc = pango::FontDescription::new();
    desc.set_family(&face(widget, &font.family));
    desc.set_absolute_size(f64::from(px(font.size)));
    if font.bold {
        desc.set_weight(pango::Weight::Bold);
    }
    if font.italic {
        desc.set_style(pango::Style::Italic);
    }
    let lay = |runs: &[Run], pre: bool| {
        let (text, spans) = text_of(runs, |tex, display| {
            math::formula(widget, tex, display, font.size as f32, declared)
        });
        let layout = widget.create_pango_layout(Some(&text));
        layout.set_font_description(Some(&desc));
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
            |size: f64| pango::AttrInt::new_line_height_absolute(px(line_height(size, *html)));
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
            if let Some(c) = marks.color.map(|c| tint.colour(c)) {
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
    };
    let pixels = |v: i32| f64::from(v) / f64::from(pango::SCALE);
    let metrics = (widget.pango_context().load_font(&desc)).map(|f| f.metrics(None));
    let metrics = metrics.map_or((0.0, 0.0), |m| {
        (pixels(m.ascent()) / scale, pixels(m.descent()) / scale)
    });
    let blocks = label::blocks(runs);
    let alone = !full && matches!(&blocks[..], [(block, _)] if *block == Block::default());
    let share = |align: Align| match align {
        Align::Left => 0.0,
        Align::Center => 0.5,
        Align::Right => 1.0,
    };
    // What the label's lines have across, and the width they take: its room, for one that fills
    // it or has a line that wraps, else its widest line's, as an inline block shrinks to fit.
    let room = scale * if *full { rect.w } else { wrap_width(rect.w) };
    let (mut width, mut y) = (if *full { room } else { 0.0 }, 0.0);
    // Each part, how much of the width it leaves is before it, and what it takes of that.
    let (mut parts, mut tops, mut baseline) = (Vec::new(), Vec::new(), None);
    let mut rules = Vec::new();
    for (i, (block, lines)) in blocks.iter().enumerate() {
        y += block.above * scale;
        let (left, right) = (block.indent * scale, block.right * scale);
        for (high, color) in block.rule.into_iter().flatten() {
            // Across the label, whose width is known once its lines are laid out.
            rules.push((Rect::new(left, y, -left - right, high * scale), color));
            y += high * scale;
        }
        if block.rule.is_some() {
            continue;
        }
        // The margin the label ends with.
        if lines.is_empty() && block.marker.is_none() && i + 1 == blocks.len() {
            break;
        }
        let (layout, spans) = lay(lines, block.pre);
        let align = block.align.unwrap_or(*align);
        layout.set_alignment(match align {
            Align::Left => pango::Alignment::Left,
            Align::Center => pango::Alignment::Center,
            Align::Right => pango::Alignment::Right,
        });
        let mut own = pixels(layout.extents().1.width());
        if *wrap && !block.pre && (alone || own > room - left - right) {
            own = room - left - right;
            layout.set_width(((own * f64::from(pango::SCALE)) as i32).max(1));
            // Words only: draw.io's labels let a word too long for its box run over rather than
            // break it (CSS `word-wrap: normal`).
            layout.set_wrap(pango::WrapMode::Word);
        }
        width = width.max(left + own + right);
        let first = tops.len();
        let mut iter = layout.iter();
        tops.push((y + pixels(iter.line_yrange().0)) / scale);
        while iter.next_line() {
            tops.push((y + pixels(iter.line_yrange().0)) / scale);
        }
        let base = y + pixels(layout.baseline());
        baseline.get_or_insert(base);
        if let Some((marker, marks)) = block.marker.as_ref().filter(|(m, _)| !m.is_empty()) {
            let size = marks.size.unwrap_or(font.size);
            let set_at = |size| {
                let (text, mut marks) = (marker.clone(), marks.clone());
                marks.size = Some(size);
                lay(&[Run::Text { text, marks }], false).0
            };
            let mut sign = set_at(size);
            let (ink, all) = sign.extents();
            let mut at = (left - pixels(all.width()), base - pixels(sign.baseline()));
            // Chromium ends a number where the item starts, and draws a shape as large and as far
            // from it as the font's ascent says (`ListMarker::InlineMarginsForOutside`,
            // `RelativeSymbolMarkerRect`): the character's ink takes that box.
            if marker.starts_with([label::DISC, label::CIRCLE, label::SQUARE]) {
                let ascent = (metrics.0 * size / font.size).round();
                let off = (ascent * 2.0 / 3.0).floor();
                let side = ((off + 1.0) / 2.0).floor();
                let up = ascent - (3.0 * (ascent - off) / 2.0).floor() - side / 2.0;
                sign = set_at(size * side * scale / pixels(ink.width()).max(1.0));
                let ink = sign.extents().0;
                let middle = |at: i32, long: i32| pixels(at) + pixels(long) / 2.0;
                at.0 = left - (off + 7.0 - side / 2.0) * scale - middle(ink.x(), ink.width());
                at.1 = base - up * scale - middle(ink.y(), ink.height());
            }
            let marker = Part {
                layout: sign,
                at,
                first,
                formulas: Rc::default(),
            };
            parts.push((marker, 0.0, 0.0));
        }
        let height = pixels(layout.extents().1.height());
        let text = Part {
            formulas: set(&layout, &spans),
            layout,
            at: (left, y),
            first,
        };
        parts.push((text, share(align), left + own + right));
        y += height;
    }
    let mut block = Rect::new(0.0, 0.0, width, y);
    if *wrap || *full {
        block.x = share(*align) * (scale * wrap_width(rect.w) - width);
    }
    for (part, share, taken) in &mut parts {
        part.at.0 += block.x + *share * (width - *taken).max(0.0);
    }
    for (line, _) in &mut rules {
        line.x += block.x;
        line.w += width;
    }
    if alone {
        let r = parts.first()?.0.layout.extents().1;
        let [x, y, w, h] = [r.x(), r.y(), r.width(), r.height()].map(pixels);
        block = Rect::new(x, y, w, h);
    }
    Some(Laid {
        scale,
        parts: parts.into_iter().map(|(part, ..)| part).collect(),
        rules: rules.into(),
        block,
        baseline: baseline.unwrap_or_default(),
        tops: tops.into(),
        metrics,
    })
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
