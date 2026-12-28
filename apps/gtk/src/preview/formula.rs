//! Formulas in the page: a [`Formula`] paintable drawing `math`'s layout of the MathML the page's
//! worker wrote (refresh N10), its baseline the line's through the writer's rise tag. An inline
//! formula's capitals stand as tall as the prose's (N9); a display one is 1.15 times that, centred
//! on a line of its own and shrunk to the text's width where it is wider. A zoom lays them out
//! again. Rules are drawn on whole device pixels, wherever the line puts the formula.
//!
//! A table's cell is a label, on paper a layout, which holds no paintable: a U+FFFC sized as the
//! formula ([`rooms`]) keeps its place in the text, and what draws the cell draws it there
//! ([`places`]).

use super::Page;
use super::text::{Ink, Object, Writer};
use accent_math::Layout;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, pango};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

/// A display formula's size against an inline one's, as the stylesheet's `DISPLAY_MATH`.
const DISPLAY: f32 = 1.15;

glib::wrapper! {
    pub struct Formula(ObjectSubclass<imp::Formula>) @implements gdk::Paintable;
}

/// Stands for a formula in a cell's text, as GTK's buffer stands it for a paintable.
const OBJECT: char = '\u{fffc}';

/// `tex` at the writer, laid out from `mathml`, or its source where it does not lay out.
pub(super) fn insert(w: &mut Writer, tex: &str, mathml: &str, display: bool) {
    let source = source(tex, display);
    let page = w.page;
    let line = (w.cell().is_none()).then(|| line_width(page, &w.tags));
    let Some(formula) = Formula::new(page, line, tex, mathml, display) else {
        w.push(&page.tags.math);
        w.text(&source);
        w.pop();
        return;
    };
    if let Some(cell) = w.cell() {
        return cell.formula(formula);
    }
    if display {
        w.newline();
        w.push(&page.tags.display);
    }
    let line = w.at.offset();
    let solid = page.figures.solid(page);
    w.push(&solid);
    let object = Object::new("formula".into(), source);
    w.paintable(&formula, formula.descent(), object);
    w.pop();
    if display {
        w.newline();
        w.pop();
        super::text::adjoin(page, &page.buffer.iter_at_offset(line));
    }
}

fn source(tex: &str, display: bool) -> String {
    match display {
        true => format!("$${tex}$$"),
        false => format!("${tex}$"),
    }
}

/// How wide a display formula's line is under `tags`: the text's width less what a list, a quote
/// or a callout sets it in by, whose margins stand for the view's or, accumulative, beside them.
fn line_width(page: &Page, tags: &[gtk::TextTag]) -> f32 {
    let view = [page.view.left_margin(), page.view.right_margin()];
    let ([mut left, mut right], mut inset) = (view, 0);
    let mut tags = tags.to_vec();
    tags.sort_by_key(gtk::TextTag::priority);
    for tag in tags {
        match tag.is_accumulative_margin() {
            true => inset += tag.left_margin(),
            false if tag.is_left_margin_set() => left = tag.left_margin(),
            false => {}
        }
        if tag.is_right_margin_set() {
            right = tag.right_margin();
        }
    }
    let set_in = left + inset + right - view[0] - view[1];
    (page.text_width() - set_in).max(1) as f32
}

/// Every formula laid out again for the zoom and the text's width, lowered anew where its
/// descent changed.
pub(super) fn resize(page: &Page) {
    CAPS.set(caps(page));
    super::table::resize(page);
    let buffer = &page.buffer;
    let mut from = 0;
    loop {
        let at = buffer.iter_at_offset(from);
        let Some((start, end)) = at.forward_search("\u{fffc}", gtk::TextSearchFlags::empty(), None)
        else {
            return;
        };
        from = end.offset();
        let Some(formula) = start.paintable().and_downcast::<Formula>() else {
            continue;
        };
        let before = formula.descent();
        let line = line_width(page, &start.tags());
        if formula.lay(page, Some(line)) != Some(true) {
            continue;
        }
        let after = formula.descent();
        if after != before {
            if before != 0 {
                buffer.remove_tag(&page.rise(before), &start, &end);
            }
            if after != 0 {
                buffer.apply_tag(&page.rise(after), &start, &end);
            }
        }
        formula.invalidate_size();
    }
}

/// The room each of `formulas` takes at the U+FFFC standing for it in `text`, its baseline the
/// line's: a line's height is a share of its text's, never of a formula's.
pub(crate) fn rooms(text: &str, formulas: &[Formula]) -> pango::AttrList {
    let attrs = pango::AttrList::new();
    for ((at, object), formula) in text.match_indices(OBJECT).zip(formulas) {
        let (width, height) = (formula.intrinsic_width(), formula.intrinsic_height());
        let [top, width, height] =
            [formula.descent() - height, width, height].map(|v| v * pango::SCALE);
        let room = pango::Rectangle::new(0, top, width, height);
        let shape: pango::Attribute = pango::AttrShape::new(&room, &room).into();
        for mut attr in [shape, pango::AttrFloat::new_line_height(1.0).into()] {
            attr.set_start_index(at as u32);
            attr.set_end_index((at + object.len()) as u32);
            attrs.insert(attr);
        }
    }
    attrs
}

/// Each of `formulas` with its top left corner in `layout`, in pixels, which its [`rooms`] keep.
pub(crate) fn places<'a>(
    layout: &pango::Layout,
    formulas: &'a [Formula],
) -> Vec<(&'a Formula, f64, f64)> {
    let px = |v: i32| f64::from(v) / f64::from(pango::SCALE);
    let mut baselines = Vec::new();
    let mut lines = layout.iter();
    loop {
        baselines.push(px(lines.baseline()));
        if !lines.next_line() {
            break;
        }
    }
    let text = layout.text();
    let objects = text.match_indices(OBJECT).zip(formulas);
    objects
        .map(|((at, _), formula)| {
            let (line, _) = layout.index_to_line_x(at as i32, false);
            let baseline = baselines.get(line as usize).copied().unwrap_or_default();
            let above = formula.intrinsic_height() - formula.descent();
            let x = px(layout.index_to_pos(at as i32).x());
            (formula, x, baseline - f64::from(above))
        })
        .collect()
}

thread_local! {
    /// The prose's capitals over the math font's, measured on a zoom, which a new font comes
    /// with; 0 before the first.
    static CAPS: Cell<f32> = const { Cell::new(0.0) };
}

/// The size an inline formula is laid out at: the prose's, times its capitals over the math
/// font's, as the stylesheet's `font-size-adjust: cap-height` scales it.
fn inline_px(page: &Page) -> f32 {
    if CAPS.get() == 0.0 {
        CAPS.set(caps(page));
    }
    page.px.get() as f32 * CAPS.get()
}

/// [`CAPS`], the prose in the page's Preview Font or else the system's document font.
fn caps(page: &Page) -> f32 {
    let font = page.prose_font.borrow().clone();
    let font = font.unwrap_or_else(crate::platform::document_font);
    let family = pango::FontDescription::from_string(&font)
        .family()
        .map_or_else(|| "Sans".to_string(), |f| f.to_string());
    let prose = crate::export::css::cap_height(&family).unwrap_or(0.7) as f32;
    prose / crate::math::cap_height(&page.view)
}

impl Formula {
    fn new(
        page: &Page,
        line: Option<f32>,
        tex: &str,
        mathml: &str,
        display: bool,
    ) -> Option<Formula> {
        let formula: Formula = glib::Object::new();
        let imp = formula.imp();
        let _ = imp.tex.set(tex.to_string());
        let _ = imp.mathml.set(mathml.to_string());
        imp.display.set(display);
        let _ = imp.ink.set(page.ink.clone());
        formula.lay(page, line).map(|_| formula)
    }

    /// Lay it out for the zoom and, a display formula, for its `line`'s width, at whose right edge
    /// its tags stand, or in a table's cell, which has no `line`, the text's; whether that
    /// changed its size, `None` where it does not lay out.
    pub(super) fn lay(&self, page: &Page, line: Option<f32>) -> Option<bool> {
        let imp = self.imp();
        let mathml = imp.mathml.get()?;
        let display = imp.display.get();
        let size = inline_px(page) * if display { DISPLAY } else { 1.0 };
        let laid = crate::math::formula_of(&page.view, mathml, display, size)?;
        let across = line.and_then(|line| laid.across(line));
        let laid = across.map_or(laid, Rc::new);
        let width = line.unwrap_or(page.text_width() as f32);
        let shrink = match display && laid.width > width {
            true => width / laid.width,
            false => 1.0,
        };
        let wide = laid.width;
        let was = (imp.size.replace(size), imp.shrink.replace(shrink));
        let before = imp.layout.replace(Some(laid));
        Some(was != (size, shrink) || before.is_none_or(|f| f.width != wide))
    }

    /// The markdown it stands for.
    pub(super) fn source(&self) -> String {
        source(
            self.imp().tex.get().map_or("", String::as_str),
            self.is_display(),
        )
    }

    /// Whether it is one on a line of its own.
    pub(super) fn is_display(&self) -> bool {
        self.imp().display.get()
    }

    /// Whole pixels below the baseline, which the writer's rise lowers it by.
    fn descent(&self) -> i32 {
        let imp = self.imp();
        let shrink = imp.shrink.get();
        imp.layout
            .borrow()
            .as_ref()
            .map_or(0, |f| (f.descent * shrink).ceil() as i32)
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Formula {
        pub(super) tex: OnceCell<String>,
        pub(super) mathml: OnceCell<String>,
        pub(super) display: Cell<bool>,
        pub(super) ink: OnceCell<Rc<Ink>>,
        pub(super) layout: RefCell<Option<Rc<Layout>>>,
        /// The size it is laid out at, in pixels.
        pub(super) size: Cell<f32>,
        /// What a display formula wider than the text is drawn at, 1 for the rest.
        pub(super) shrink: Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Formula {
        const NAME: &'static str = "AccentPreviewFormula";
        type Type = super::Formula;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Formula {}

    impl Formula {
        /// A side of the layout in pixels, one at least where it has ink: a lone `\smash` or
        /// `\mathrlap` takes no room, and GTK paints nothing in none.
        fn side(&self, of: impl Fn(&Layout) -> i32) -> i32 {
            let layout = self.layout.borrow();
            (layout.as_ref()).map_or(0, |f| of(f).max(i32::from(!f.items.is_empty())))
        }
    }

    impl PaintableImpl for Formula {
        fn intrinsic_width(&self) -> i32 {
            let shrink = self.shrink.get();
            self.side(|f| (f.width * shrink).ceil() as i32)
        }

        /// Whole pixels above and below the baseline, so the rise lowering it by its descent
        /// puts its baseline on the line's.
        fn intrinsic_height(&self) -> i32 {
            let shrink = self.shrink.get();
            self.side(|f| (f.ascent * shrink).ceil() as i32 + (f.descent * shrink).ceil() as i32)
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, _width: f64, _height: f64) {
            let layout = self.layout.borrow();
            let (Some(snapshot), Some(f), Some(ink)) = (
                snapshot.downcast_ref::<gtk::Snapshot>(),
                layout.as_ref(),
                self.ink.get(),
            ) else {
                return;
            };
            let colour =
                |c: accent_math::Color| crate::theme::rgba([c.r, c.g, c.b], f32::from(c.a) / 255.0);
            let shrink = self.shrink.get();
            let baseline = (self.intrinsic_height() - self.obj().descent()) as f32;
            crate::math::paint_snapped(snapshot, f, (0.0, baseline), shrink, &ink.fg.get(), colour);
        }
    }
}

/// Every formula on the page, in order, the tables' after the text's: its TeX, whether it is a
/// display one, and its size as drawn against an inline formula's.
#[cfg(feature = "bench")]
pub(super) fn probe(page: &Page) -> Vec<(String, bool, f32)> {
    let mut found = Vec::new();
    let mut at = page.buffer.start_iter();
    loop {
        found.extend(at.paintable().and_downcast::<Formula>());
        if !at.forward_find_char(|c| c == OBJECT, None) {
            break;
        }
    }
    found.extend(super::table::formulas(page));
    let inline = inline_px(page);
    let told = found.iter().map(|f| {
        let imp = f.imp();
        let tex = imp.tex.get().cloned().unwrap_or_default();
        let drawn = imp.size.get() * imp.shrink.get();
        (tex, imp.display.get(), drawn / inline)
    });
    told.collect()
}
