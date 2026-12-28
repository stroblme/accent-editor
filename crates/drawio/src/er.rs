//! The line ends of entity-relationship diagrams, accent's own drawings of the crow's foot
//! notation: a bar across the line stands for one, a foot with three toes for many and a circle
//! for none. The names (`ERone`, `ERzeroToMany`) are draw.io's.

use crate::geom::{Point, Rect};
use crate::marker::Marker;
use crate::shapes::{ellipse, polyline};
use crate::style::Color;

/// The outlines of head `kind` at `end`, pointing along `unit`, or `None` where it is none of
/// these. The line runs on to `end` under a bar, a foot and a `filled` circle, which is white and
/// covers it, and `end` moves back to where it stops at a hollow one.
pub(crate) fn head(
    kind: &str,
    end: &mut Point,
    unit: Point,
    size: f64,
    sw: f64,
    filled: bool,
) -> Option<Vec<Marker>> {
    // One symbol's length along the line, and its width across it.
    let room = size + sw + 1.0;
    let tip = *end;
    let at = |back: f64, aside: f64| {
        Point::new(
            tip.x - back * unit.x - aside * unit.y,
            tip.y - back * unit.y + aside * unit.x,
        )
    };
    let bar = |back: f64| vec![at(back, -room / 2.0), at(back, room / 2.0)];
    // The outer toes. The line itself is the middle one.
    let foot = || vec![at(0.0, -room / 2.0), at(room, 0.0), at(0.0, room / 2.0)];
    let (mut strokes, zero) = match kind {
        "ERone" => (vec![bar(room / 2.0)], false),
        "ERmandOne" => (vec![bar(room / 2.0), bar(room)], false),
        "ERmany" => (vec![foot()], false),
        "ERoneToMany" => (vec![foot(), bar(room)], false),
        "ERzeroToOne" => (vec![bar(room / 2.0)], true),
        "ERzeroToMany" => (vec![foot()], true),
        _ => return None,
    };
    let mut heads = Vec::new();
    if zero {
        let (middle, radius) = (1.5 * room, size / 2.0);
        let centre = at(middle, 0.0);
        // The line stops half a unit off the ring, under its stroke.
        let reach = radius + 0.5;
        heads.push(Marker {
            path: ellipse(Rect::new(centre.x, centre.y, 0.0, 0.0).grow(radius)),
            fill: filled.then_some(Color::WHITE),
        });
        if !filled {
            *end = at(middle + reach, 0.0);
            strokes.push(vec![at(middle - reach, 0.0), tip]);
        }
    }
    heads.push(Marker {
        path: strokes.iter().flat_map(|s| polyline(s)).collect(),
        fill: None,
    });
    Some(heads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::path_bounds;

    /// `kind` at (100, 0) pointing right, size 6 and stroke 1, so 8 to a symbol: the boxes of its
    /// outlines, whether the first is white, and where the line ends.
    fn drawn(kind: &str, filled: bool) -> (Vec<Rect>, bool, f64) {
        let mut end = Point::new(100.0, 0.0);
        let heads = head(kind, &mut end, Point::new(1.0, 0.0), 6.0, 1.0, filled).expect(kind);
        let boxes = heads.iter().filter_map(|m| path_bounds(&m.path)).collect();
        (boxes, heads[0].fill == Some(Color::WHITE), end.x)
    }

    #[test]
    fn a_bar_is_one_and_a_foot_many_and_the_line_runs_on_under_both() {
        for (kind, from, to) in [
            ("ERone", 96.0, 96.0),
            ("ERmandOne", 92.0, 96.0),
            ("ERmany", 92.0, 100.0),
            ("ERoneToMany", 92.0, 100.0),
        ] {
            let across = Rect::new(from, -4.0, to - from, 8.0);
            assert_eq!(drawn(kind, true), (vec![across], false, 100.0), "{kind}");
        }
    }

    #[test]
    fn a_circle_is_none_and_the_line_stops_at_its_back_unless_white_covers_it() {
        for kind in ["ERzeroToOne", "ERzeroToMany"] {
            for (filled, line) in [(true, 100.0), (false, 84.5)] {
                let (boxes, white, end) = drawn(kind, filled);
                assert_eq!((boxes[0].x, boxes[0].right()), (85.0, 91.0), "{kind}");
                assert_eq!((white, end), (filled, line), "{kind}");
            }
        }
    }
}
