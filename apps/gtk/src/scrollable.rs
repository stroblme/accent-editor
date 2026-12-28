//! Share scroll adjustments between the PDF view and diagram canvas.
//!
//! [`Adjustments`] follows adjustments weakly and configures their content bounds. Widgets
//! still declare the four `GtkScrollable` properties because GObject accesses them by name.

use std::cell::{Cell, RefCell};

use gtk::glib;
use gtk::prelude::*;

/// The horizontal and the vertical adjustment, and the handler on each.
#[derive(Default)]
pub struct Adjustments {
    slots: [RefCell<Option<gtk::Adjustment>>; 2],
    handlers: [RefCell<Option<glib::SignalHandlerId>>; 2],
}

impl Adjustments {
    pub fn h(&self) -> Option<gtk::Adjustment> {
        self.slots[0].borrow().clone()
    }

    pub fn v(&self) -> Option<gtk::Adjustment> {
        self.slots[1].borrow().clone()
    }

    /// Follow horizontal (`slot` 0) or vertical (1) `adjustment`, replacing its previous handler
    /// and requesting layout. Changes call `moved` on `widget`.
    ///
    /// Handlers hold widgets weakly: widgets retain adjustments after their scrolled window
    /// closes, so strong captures would keep canvases and their rendering resources alive.
    pub fn adopt<W: IsA<gtk::Widget>>(
        &self,
        widget: &W,
        slot: usize,
        adjustment: Option<gtk::Adjustment>,
        moved: impl Fn(&W) + 'static,
    ) {
        let old = self.slots[slot].replace(adjustment.clone());
        if let (Some(old), Some(id)) = (old, self.handlers[slot].take()) {
            old.disconnect(id);
        }
        if let Some(adjustment) = adjustment {
            let weak = widget.downgrade();
            let id = adjustment.connect_value_changed(move |_| {
                if let Some(widget) = weak.upgrade() {
                    moved(&widget);
                }
            });
            self.handlers[slot].replace(Some(id));
        }
        widget.queue_allocate();
    }

    /// Where the content is scrolled to.
    pub fn scroll(&self) -> (f64, f64) {
        let value = |a: Option<gtk::Adjustment>| a.map_or(0.0, |a| a.value());
        (value(self.h()), value(self.v()))
    }

    pub fn set_scroll(&self, (x, y): (f64, f64)) {
        if let Some(a) = self.h() {
            a.set_value(x);
        }
        if let Some(a) = self.v() {
            a.set_value(y);
        }
    }

    /// Point both at content of `size` shown in a `viewport`, keeping where they are scrolled
    /// to as far as the new size allows.
    pub fn configure(&self, size: (f64, f64), viewport: (f64, f64)) {
        configure(self.h(), size.0, viewport.0);
        configure(self.v(), size.1, viewport.1);
    }
}

/// How fast a drag at a view's very edge, or past it, scrolls the view, in pixels a second: the
/// Outline's thumbnail strip and a diagram's canvas alike.
const EDGE_SPEED: f64 = 720.0;

/// The longest step of an [`edge_scroll`], in seconds, so a view that stalled goes on from where
/// it was and leaps nowhere.
const LONGEST_STEP: f64 = 0.1;

/// Call `step` on `widget` each frame with the seconds to scroll for, until it breaks, so a drag
/// at the edge scrolls as fast whatever the frame rate.
pub fn edge_scroll<W: IsA<gtk::Widget>>(
    widget: &W,
    step: impl Fn(&W, f64) -> glib::ControlFlow + 'static,
) {
    let last = Cell::new(None);
    widget.add_tick_callback(move |widget, clock| {
        let now = clock.frame_time();
        step(widget, step_seconds(last.replace(Some(now)), now))
    });
}

/// How long the frame at `now` scrolls for, `last` being the frame before, both in microseconds.
/// Never nothing, as a step that moves a view nowhere ends its scroll: the first is a 60th.
fn step_seconds(last: Option<i64>, now: i64) -> f64 {
    let passed = last.map_or(1.0 / 60.0, |last| (now - last) as f64 / 1e6);
    passed.clamp(0.001, LONGEST_STEP)
}

/// How fast a drag at `at` along a view `length` long scrolls it, in pixels a second: nothing
/// further than `zone` from the edges, up to [`EDGE_SPEED`] at them and past them, negative
/// towards the start.
pub fn edge_speed(at: f64, length: f64, zone: f64) -> f64 {
    let into = |edge: f64| (zone - edge).clamp(0.0, zone) / zone * EDGE_SPEED;
    into(length - at) - into(at)
}

/// Clamp adjustment upper bounds to at least page size, as GTK requires.
/// Content smaller than its viewport has no scroll and clamps to zero.
fn configure(adjustment: Option<gtk::Adjustment>, upper: f64, page: f64) {
    let Some(adjustment) = adjustment else {
        return;
    };
    let value = adjustment.value().min((upper - page).max(0.0));
    adjustment.configure(value, 0.0, upper.max(page), page * 0.1, page * 0.9, page);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second at the edge scrolls as far at 144 Hz as at 60 Hz and at 20, and a stall no
    /// further than its longest step.
    #[test]
    fn an_edge_scroll_goes_as_fast_at_any_frame_rate() {
        let speed = edge_speed(0.0, 500.0, 20.0);
        assert_eq!(speed, -EDGE_SPEED);
        let scrolled = |hz: i64| -> f64 {
            let step = |i| step_seconds(Some((i - 1) * 1_000_000 / hz), i * 1_000_000 / hz);
            (1..=hz).map(|i| speed * step(i)).sum()
        };
        for hz in [20, 60, 144] {
            assert!((scrolled(hz) + EDGE_SPEED).abs() < 1e-6, "{hz} Hz");
        }
        assert_eq!(step_seconds(Some(0), 3_000_000), LONGEST_STEP);
        assert!(step_seconds(None, 0) > 0.0 && step_seconds(Some(5), 5) > 0.0);
    }
}
