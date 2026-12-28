//! accent's own drawings of the shapes that draw.io's Basic palette draws in code. The names
//! (`mxgraph.basic.…`), the style keys and their defaults are draw.io's, as a file relies on them,
//! while every outline here is plain geometry and the connection points are places on it.

use super::constraints::at;
use super::{Margins, Part, ellipse, polyline, rect};
use crate::geom::{self, PathCmd, Point, Rect};
use crate::route::Constraint;
use crate::style::Resolved;

/// A shape's pieces, background first, and the places on it where an edge end can be pinned.
pub(super) struct Figure {
    pub parts: Vec<Part>,
    pub points: Vec<Constraint>,
}

/// The figure `shape` names, drawn into `b`, or `None` where it names none of these.
pub(super) fn figure(shape: &str, b: Rect, style: &Resolved) -> Option<Figure> {
    use Finish::{Rounded, Scooped, Sharp, Snipped};
    let shape = shape.strip_prefix("mxgraph.basic.")?;
    let key = |name, default, most| limited(style, name, default, most);
    let half = b.w.min(b.h) / 2.0;
    // `dx` as half a corner's depth, as a band's width, and as a share of the box.
    let depth = 2.0 * key("dx", 0.5, half / 2.0);
    let band = key("dx", 0.5, half);
    let share = key("dx", 0.5, 1.0);
    let every_side = &[0, 1, 2, 3];
    Some(match shape {
        "diag_round_rect" => cornered(b, depth, [Rounded, Sharp, Rounded, Sharp]),
        "corner_round_rect" => cornered(b, depth, [Rounded, Sharp, Sharp, Sharp]),
        "three_corner_round_rect" => cornered(b, depth, [Rounded, Rounded, Rounded, Sharp]),
        "diag_snip_rect" => cornered(b, depth, [Snipped, Sharp, Snipped, Sharp]),
        "octagon2" => cornered(b, depth, [Snipped; 4]),
        "plaque" => cornered(b, depth, [Scooped(1.0); 4]),
        "frame" => {
            let hole = rect(b.grow(-band));
            ring(b, band, rect(b), hole, &[0.0, 0.25, 0.5, 0.75])
        }
        "rounded_frame" => {
            let d = depth / 2.0;
            let hole = finished(b.grow(-d), d, [Rounded; 4]);
            ring(b, d, finished(b, depth, [Rounded; 4]), hole, &[0.5])
        }
        "plaque_frame" => {
            let d = depth / 2.0;
            let hole = finished(b.grow(-d), d, [Scooped(2.0); 4]);
            ring(b, d, finished(b, d, [Scooped(1.0); 4]), hole, &[0.5])
        }
        "donut" => ring(b, band, ellipse(b), ellipse(b.grow(-band)), &[]),
        // The top and left side of a frame, its two ends mitred.
        "frame_corner" => {
            let [top_left, top_right, _, bottom_left] = corners(0.0);
            let [inner, right, _, bottom] = corners(band);
            let around = [top_left, top_right, right, inner, bottom, bottom_left];
            polygon(b, &around, &[0, 2, 3, 5])
        }
        // From corner to corner, the lower edge moved along the sides as far as `dx` is on a box
        // 100 wide and high.
        "diag_stripe" => {
            let down = (100.0 * key("dx", 0.5, 2.0 * half) / (b.w * b.h)).min(1.0);
            let around = [(0.0, 1.0), (1.0, 0.0), (1.0, down), (down, 1.0)];
            polygon(b, &around.map(spot), every_side)
        }
        "layered_rect" => layered_rect(b, band),
        "cross2" => cross(b, key("dx", 0.5, b.w / 2.0), key("dx", 0.5, b.h / 2.0)),
        "acute_triangle" => {
            let around = [(0.0, 1.0), (share, 0.0), (1.0, 1.0)];
            polygon(b, &around.map(spot), &[0, 1, 2])
        }
        "obtuse_triangle" => {
            let around = [(share, 1.0), (0.0, 0.0), (1.0, 1.0)];
            polygon(b, &around.map(spot), &[0, 1, 2])
        }
        // A tip at the middle of each side, and between two tips a corner on the box's diagonal.
        "4_point_star_2" => {
            let near = key("dx", 0.8, 1.0) / 2.0;
            let far = 1.0 - near;
            let around = [
                [(0.0, 0.5), (near, near)],
                [(0.5, 0.0), (far, near)],
                [(1.0, 0.5), (far, far)],
                [(0.5, 1.0), (near, far)],
            ];
            polygon(b, around.map(|pair| pair.map(spot)).as_flattened(), &[])
        }
        "drop" => teardrop(b),
        "wave2" => wave(b, key("dy", 0.5, 1.0)),
        // `isoAngle` counts hundredths of a right angle.
        "isocube" => {
            let angle = key("isoAngle", 15.0, 94.0) * 0.9;
            isocube(b, (b.w * angle.to_radians().tan()).min(b.h / 2.0))
        }
        "cone2" => cone(b, share, key("dy", 0.9, 1.0)),
        "pyramid" => {
            let [tip, front] = [("dx1", 0.5, 0.0), ("dx2", 0.6, 1.0)]
                .map(|(name, default, y)| spot((key(name, default, 1.0), y)));
            let [left, right] = [("dy1", 0.9, 0.0), ("dy2", 0.8, 1.0)]
                .map(|(name, default, x)| spot((x, key(name, default, 1.0))));
            let mut figure = polygon(b, &[tip, right, front, left], every_side);
            let edge = polyline(&[place(b, tip), place(b, front)]);
            figure.parts.push(Part::line(edge));
            figure
        }
        _ => return None,
    })
}

/// The style's `name`, or `default` where it has none, from 0 to `most`.
pub(super) fn limited(style: &Resolved, name: &str, default: f64, most: f64) -> f64 {
    style.num(name, default).min(most).max(0.0)
}

/// With `boundedLbl=1` a layered rectangle's label keeps to the front box.
pub(super) fn layered_rect_margins(r: Rect, style: &Resolved) -> Margins {
    let back = limited(style, "dx", 0.5, r.w.min(r.h) / 2.0);
    Margins {
        right: back,
        bottom: back,
        ..Margins::default()
    }
}

/// The place at (`x`, `y`) of the box, both shares of it.
fn spot((x, y): (f64, f64)) -> Constraint {
    at(x, y, 0.0, 0.0)
}

/// Where `spot` lies in `b`.
fn place(b: Rect, spot: Constraint) -> Point {
    Point::new(
        b.x + b.w * spot.point.x + spot.dx,
        b.y + b.h * spot.point.y + spot.dy,
    )
}

/// The place `t` of the way from `from` to `to`, beyond it past 1.
fn between(from: Constraint, to: Constraint, t: f64) -> Constraint {
    let mix = |from: f64, to: f64| from + (to - from) * t;
    at(
        mix(from.point.x, to.point.x),
        mix(from.point.y, to.point.y),
        mix(from.dx, to.dx),
        mix(from.dy, to.dy),
    )
}

/// The box's corners moved `inset` into it, clockwise from the top-left.
fn corners(inset: f64) -> [Constraint; 4] {
    // Subtracted, as a file would write the -0 that negating 0 gives.
    let back = 0.0 - inset;
    [
        at(0.0, 0.0, inset, inset),
        at(1.0, 0.0, back, inset),
        at(1.0, 1.0, back, back),
        at(0.0, 1.0, inset, back),
    ]
}

/// The places at `shares` of each of `sides`, a side running from its corner of `around` to the
/// next one.
fn along(around: &[Constraint], sides: &[usize], shares: &[f64]) -> Vec<Constraint> {
    let on = |&i: &usize| {
        let (from, to) = (around[i], around[(i + 1) % around.len()]);
        shares.iter().map(move |&t| between(from, to, t))
    };
    sides.iter().flat_map(on).collect()
}

/// A straight-sided figure with a point on each corner and in the middle of each of `middles`.
fn polygon(b: Rect, around: &[Constraint], middles: &[usize]) -> Figure {
    let mut path = Vec::new();
    for &corner in around {
        line_to(&mut path, place(b, corner));
    }
    path.push(PathCmd::Close);
    let mut points = around.to_vec();
    points.extend(along(around, middles, &[0.5]));
    Figure {
        parts: vec![Part::body(path)],
        points,
    }
}

/// On to `p`, where an empty path starts.
fn line_to(path: &mut Vec<PathCmd>, p: Point) {
    path.push(match path.is_empty() {
        true => PathCmd::MoveTo(p),
        false => PathCmd::LineTo(p),
    });
}

/// On along the ellipse of `radii` about `centre`, in degrees clockwise from the right: a cubic
/// for each quarter turn or less, its middle on the curve.
fn arc(path: &mut Vec<PathCmd>, centre: Point, radii: (f64, f64), from: f64, sweep: f64) {
    let pieces = (sweep.abs() / 90.0).ceil().max(1.0);
    let step = (sweep / pieces).to_radians();
    let pull = 4.0 / 3.0 * (step / 4.0).tan();
    // The curve at `angle`, moved `ahead` along its tangent there.
    let on = |angle: f64, ahead: f64| {
        let (sin, cos) = angle.sin_cos();
        Point::new(
            centre.x + radii.0 * (cos - ahead * sin),
            centre.y + radii.1 * (sin + ahead * cos),
        )
    };
    let from = from.to_radians();
    line_to(path, on(from, 0.0));
    for piece in 0..pieces as usize {
        let start = from + step * piece as f64;
        let end = start + step;
        path.push(PathCmd::CurveTo(
            on(start, pull),
            on(end, -pull),
            on(end, 0.0),
        ));
    }
}

/// How a box's corner is finished.
#[derive(Clone, Copy)]
enum Finish {
    Sharp,
    Rounded,
    /// Cut straight off.
    Snipped,
    /// Curved into the box, its radius this many times its depth: at 1 a quarter circle about the
    /// corner, and flatter beyond.
    Scooped(f64),
}

/// The outline of `b` with its corners, clockwise from the top-left, finished `depth` deep.
fn finished(b: Rect, depth: f64, corners: [Finish; 4]) -> Vec<PathCmd> {
    if depth == 0.0 {
        return rect(b);
    }
    // Which way each corner's side runs on, clockwise round the box.
    const AHEAD: [(f64, f64); 4] = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
    let tips = geom::corners(&b, b.centre(), 0.0);
    // From where the top side starts, so its corner comes last.
    let mut path = vec![PathCmd::MoveTo(Point::new(b.x + depth, b.y))];
    for i in [1, 2, 3, 0] {
        let corner = tips[i];
        // `on` along the side after the corner and `back` along the one before it.
        let near = |on: f64, back: f64| {
            let (ahead, behind) = (AHEAD[i], AHEAD[(i + 1) % 4]);
            Point::new(
                corner.x + on * ahead.0 + back * behind.0,
                corner.y + on * ahead.1 + back * behind.1,
            )
        };
        let turned = 90.0 * i as f64;
        match corners[i] {
            Finish::Sharp => line_to(&mut path, corner),
            Finish::Snipped => {
                line_to(&mut path, near(0.0, depth));
                line_to(&mut path, near(depth, 0.0));
            }
            Finish::Rounded => {
                let centre = near(depth, depth);
                arc(&mut path, centre, (depth, depth), turned + 180.0, 90.0);
            }
            Finish::Scooped(flat) => {
                // The centre is as far outside the corner as puts both ends `depth` along.
                let out = depth * (1.0 - (2.0 * flat * flat - 1.0).sqrt()) / 2.0;
                let half = (std::f64::consts::FRAC_1_SQRT_2 / flat).asin().to_degrees();
                let (centre, radius) = (near(out, out), depth * flat);
                let from = turned + 45.0 + half;
                arc(&mut path, centre, (radius, radius), from, -2.0 * half);
            }
        }
    }
    path.push(PathCmd::Close);
    path
}

/// A box with its corners finished: a point in the middle of each side of the box, on each sharp
/// corner and in the middle of each cut.
fn cornered(b: Rect, depth: f64, finish: [Finish; 4]) -> Figure {
    let mut points = along(&corners(0.0), &[0, 1, 2, 3], &[0.5]);
    for (i, finish) in finish.into_iter().enumerate() {
        match finish {
            Finish::Sharp => points.push(corners(0.0)[i]),
            Finish::Snipped => points.push(corners(depth / 2.0)[i]),
            Finish::Rounded | Finish::Scooped(_) => {}
        }
    }
    Figure {
        parts: vec![Part::body(finished(b, depth, finish))],
        points,
    }
}

/// `outer` with `hole` cut out of it, `band` in from the box's sides, and points at `shares` of
/// each side outside and in.
fn ring(
    b: Rect,
    band: f64,
    mut outer: Vec<PathCmd>,
    mut hole: Vec<PathCmd>,
    shares: &[f64],
) -> Figure {
    // Each hole is its own mirror image, and mirrored it runs the other way round, which is what
    // leaves it open under the canvas's winding fill.
    let middle = b.centre().x;
    geom::map_path(&mut hole, |p| Point::new(2.0 * middle - p.x, p.y));
    outer.append(&mut hole);
    let sides = |inset| along(&corners(inset), &[0, 1, 2, 3], shares);
    Figure {
        parts: vec![Part::body(outer)],
        points: [sides(0.0), sides(band)].concat(),
    }
}

/// Three boxes, the front one at the top-left and the back one `back` right of and below it: a
/// point on each corner of the whole and at the quarters of its four long sides.
fn layered_rect(b: Rect, back: f64) -> Figure {
    let layer = |n: f64| {
        let off = n * back / 2.0;
        Part::body(rect(Rect::new(
            b.x + off,
            b.y + off,
            b.w - back,
            b.h - back,
        )))
    };
    let (up, step) = (0.0 - back, back / 2.0);
    let around = [
        at(0.0, 0.0, 0.0, 0.0),
        at(1.0, 0.0, up, 0.0),
        at(1.0, 0.0, up + step, step),
        at(1.0, 0.0, 0.0, back),
        at(1.0, 1.0, 0.0, 0.0),
        at(0.0, 1.0, back, 0.0),
        at(0.0, 1.0, step, up + step),
        at(0.0, 1.0, 0.0, up),
    ];
    let mut points = around.to_vec();
    points.extend(along(&around, &[0, 3, 4, 7], &[0.25, 0.5, 0.75]));
    Figure {
        parts: vec![layer(2.0), layer(1.0), layer(0.0)],
        points,
    }
}

/// A plus, its upright arms `x` and its level ones `y` to each side of the middle. draw.io offers
/// no points on it.
fn cross(b: Rect, x: f64, y: f64) -> Figure {
    let quarter = |(sx, sy): (f64, f64)| {
        let upright = at(0.5, (sy + 1.0) / 2.0, sx * x, 0.0);
        let level = at((sx + 1.0) / 2.0, 0.5, 0.0, sy * y);
        let inner = at(0.5, 0.5, sx * x, sy * y);
        // Clockwise, two of the quarters come to their level arm first.
        match sx * sy < 0.0 {
            true => [upright, inner, level],
            false => [level, inner, upright],
        }
    };
    let around = [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)].map(quarter);
    Figure {
        points: Vec::new(),
        ..polygon(b, around.as_flattened(), &[])
    }
}

/// A circle as wide as the shorter side at the bottom, and the two lines from the middle of the
/// top that touch it. draw.io offers no points on it.
fn teardrop(b: Rect) -> Figure {
    let radius = b.w.min(b.h) / 2.0;
    let centre = Point::new(b.centre().x, b.bottom() - radius);
    // A tangent meets its radius at a right angle, which gives the angle between that radius and
    // the way up to the tip.
    let apart = (radius / (centre.y - b.y)).min(1.0).acos().to_degrees();
    let mut path = vec![PathCmd::MoveTo(Point::new(centre.x, b.y))];
    let sweep = 360.0 - 2.0 * apart;
    arc(&mut path, centre, (radius, radius), apart - 90.0, sweep);
    path.push(PathCmd::Close);
    Figure {
        parts: vec![Part::body(path)],
        points: Vec::new(),
    }
}

/// A band whose top and bottom are the same wave, which takes `dy` of the height: a point on each
/// crest, crossing and end, and in the middle of both sides.
fn wave(b: Rect, dy: f64) -> Figure {
    // Up, down and up again about the middle of its room, a tenth short of filling it.
    let edge = |top: f64| {
        std::array::from_fn::<_, 7, _>(|sixth| {
            let swing = [0.0, -0.45, 0.0, 0.45][sixth % 4];
            spot((sixth as f64 / 6.0, top + dy * (0.5 + swing)))
        })
    };
    let (top, mut bottom) = (edge(0.0), edge(1.0 - dy));
    bottom.reverse();
    let mut path = Vec::new();
    for side in [top, bottom] {
        line_to(&mut path, place(b, side[0]));
        // Each half wave is a parabola, its control point twice as far out as its crest.
        for half in [0, 2, 4] {
            let level = between(side[half], side[half + 2], 0.5);
            let control = between(level, side[half + 1], 2.0);
            path.push(PathCmd::QuadTo(place(b, control), place(b, side[half + 2])));
        }
    }
    path.push(PathCmd::Close);
    let sides = [
        between(top[6], bottom[0], 0.5),
        between(bottom[6], top[0], 0.5),
    ];
    Figure {
        parts: vec![Part::body(path)],
        points: [&top[..], &bottom[..], &sides[..]].concat(),
    }
}

/// A cube seen from above one of its corners, its lid's left and right corners `fall` below the
/// tip, with the three edges of the corner in front drawn over it.
fn isocube(b: Rect, fall: f64) -> Figure {
    let rise = 0.0 - fall;
    let (tip, foot) = (spot((0.5, 0.0)), spot((0.5, 1.0)));
    let (left, right) = (at(0.0, 0.0, 0.0, fall), at(1.0, 0.0, 0.0, fall));
    let around = [
        tip,
        right,
        at(1.0, 1.0, 0.0, rise),
        foot,
        at(0.0, 1.0, 0.0, rise),
        left,
    ];
    let mut figure = polygon(b, &around, &[1, 4]);
    let front = at(0.5, 0.0, 0.0, 2.0 * fall);
    let mut edges = polyline(&[left, front, right].map(|c| place(b, c)));
    edges.extend(polyline(&[place(b, front), place(b, foot)]));
    figure.parts.push(Part::line(edges));
    figure
}

/// A cone with its tip `dx` along the top, standing on the front half of an ellipse that reaches
/// from `dy` down to the bottom: a point on the tip, on both ends of the base and at its lowest.
fn cone(b: Rect, dx: f64, dy: f64) -> Figure {
    let tip = spot((dx, 0.0));
    let base = place(b, spot((0.5, dy)));
    let mut path = vec![PathCmd::MoveTo(place(b, tip))];
    let radii = (b.w / 2.0, b.bottom() - base.y);
    arc(&mut path, base, radii, 0.0, 180.0);
    path.push(PathCmd::Close);
    Figure {
        parts: vec![Part::body(path)],
        points: [(dx, 0.0), (1.0, dy), (0.5, 1.0), (0.0, dy)]
            .map(spot)
            .to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::tests::{near, style};
    use crate::shapes::{KNOWN, label_bounds};

    /// Every shape drawn here, by the name a file gives it.
    fn names() -> impl Iterator<Item = &'static str> {
        let own = |s: &&str| s.starts_with("mxgraph.basic.") && *s != "mxgraph.basic.rect";
        KNOWN.iter().copied().filter(own)
    }

    fn drawn(shape: &str, b: Rect, keys: &str) -> Figure {
        let shape = format!("mxgraph.basic.{shape}");
        figure(&shape, b, &style(keys, false)).expect(&shape)
    }

    #[test]
    fn an_outline_keeps_to_its_box_and_its_points_to_the_outline() {
        let keys = |v: f64| {
            ["dx", "dy", "dx1", "dx2", "dy1", "dy2", "isoAngle"]
                .map(|key| format!("{key}={v};"))
                .concat()
        };
        let styles = [0.0, 0.3, 1.0, 7.0, 500.0, -5.0].map(keys);
        for name in names() {
            for (w, h) in [(100.0, 60.0), (40.0, 90.0), (0.0, 0.0)] {
                for keys in styles.iter().map(String::as_str).chain([""]) {
                    let b = Rect::new(10.0, 20.0, w, h);
                    let figure = figure(name, b, &style(keys, false)).expect(name);
                    let mut lines = Vec::new();
                    for part in &figure.parts {
                        lines.extend(geom::flatten(&part.path));
                    }
                    let said = format!("{name} {w}x{h} {keys}");
                    let on_outline = |p: Point| {
                        let mut sides = lines.iter().flat_map(|l| l.windows(2));
                        sides.any(|s| geom::distance_to_segment(p, s[0], s[1]) < 1e-6)
                    };
                    for p in lines.iter().flatten() {
                        assert!(b.grow(1e-6).contains(*p), "{said} {p:?}");
                    }
                    for c in &figure.points {
                        assert!(on_outline(place(b, *c)), "{said} {c:?}");
                        let signed = [c.dx, c.dy].map(|d| d == 0.0 && d.is_sign_negative());
                        assert_eq!(signed, [false; 2], "{said} would write -0");
                    }
                }
            }
        }
    }

    #[test]
    fn a_key_moves_what_it_names() {
        let b = Rect::new(0.0, 0.0, 100.0, 60.0);
        for (shape, keys, x, y) in [
            ("diag_snip_rect", "dx=6;", 6.0, 6.0),
            ("frame", "dx=10;", 10.0, 10.0),
            ("rounded_frame", "dx=10;", 50.0, 10.0),
            ("frame_corner", "dx=10;", 90.0, 10.0),
            ("diag_stripe", "dx=9;", 100.0, 9.0),
            ("layered_rect", "dx=10;", 95.0, 5.0),
            ("acute_triangle", "dx=0.2;", 20.0, 0.0),
            ("obtuse_triangle", "dx=0.2;", 20.0, 60.0),
            ("4_point_star_2", "dx=0.5;", 25.0, 15.0),
            ("wave2", "dy=0.4;", 0.0, 12.0),
            (
                "isocube",
                "isoAngle=10;",
                0.0,
                100.0 * 9f64.to_radians().tan(),
            ),
            ("cone2", "dx=0.3;", 30.0, 0.0),
            ("cone2", "dy=0.7;", 100.0, 42.0),
            ("pyramid", "dx1=0.3;", 30.0, 0.0),
            ("pyramid", "dx2=0.3;", 30.0, 60.0),
            ("pyramid", "dy1=0.5;", 0.0, 30.0),
            ("pyramid", "dy2=0.5;", 100.0, 30.0),
        ] {
            let at = |c: &Constraint| near(place(b, *c), Point::new(x, y));
            assert!(
                drawn(shape, b, keys).points.iter().any(at),
                "{shape} {keys}"
            );
        }
    }

    #[test]
    fn a_hole_runs_the_other_way_round_which_leaves_it_open() {
        let area = |line: &Vec<Point>| -> f64 {
            line.windows(2)
                .map(|s| s[0].x * s[1].y - s[1].x * s[0].y)
                .sum()
        };
        let b = Rect::new(0.0, 0.0, 100.0, 60.0);
        for shape in ["frame", "rounded_frame", "plaque_frame", "donut"] {
            let lines = geom::flatten(&drawn(shape, b, "dx=10;").parts[0].path);
            let [outer, hole] = lines.as_slice() else {
                panic!("{shape} {lines:?}")
            };
            assert!(area(outer) > 0.0 && area(hole) < 0.0, "{shape}");
        }
    }

    #[test]
    fn a_layered_rect_s_label_keeps_to_its_front_box() {
        let r = Rect::new(0.0, 0.0, 100.0, 60.0);
        let label =
            |keys: &str| label_bounds("mxgraph.basic.layered_rect", r, &style(keys, false), false);
        assert_eq!(label("dx=10;"), r, "only with boundedLbl");
        let front = Rect::new(0.0, 0.0, 90.0, 50.0);
        assert_eq!(label("dx=10;boundedLbl=1;"), front);
    }
}
