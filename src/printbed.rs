//! The 3D printer a printed mold's pieces must fit: its size, and whether a piece fits, turned on the
//! bed if that helps.
//!
//! Nothing here makes host calls: tested natively.

use crate::casting::{num, positive};
use crate::craft::plugin::types::PluginError;
use crate::invalid;
use serde_json::Value;

/// The build volume the dialog starts with, mm: a common small printer's. Our choice.
pub const PRINTER: [f64; 3] = [220.0, 220.0, 250.0];

/// Kept clear inside each edge of the bed, mm, for a skirt or a brim. Our choice.
pub const EDGE: f64 = 2.0;

/// Sizes this close to the bed's count as fitting, mm.
const EPS: f64 = 1e-6;

/// The room on the printer a piece may take: the bed less its edges, and the height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// The printer's fields of a dialog.
#[derive(Clone, Copy, Debug)]
pub struct Printer {
    /// Its build volume.
    pub size: [f64; 3],
    pub edge: f64,
}

impl Printer {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let size = [
            positive(p, "printer_width", PRINTER[0])?,
            positive(p, "printer_depth", PRINTER[1])?,
            positive(p, "printer_height", PRINTER[2])?,
        ];
        let edge = num(p, "edge", EDGE);
        if !(edge.is_finite() && edge >= 0.0) {
            return Err(invalid("edge", "give 0 mm or more"));
        }
        if 2.0 * edge >= size[0].min(size[1]) {
            return Err(invalid("edge", "the edges leave nothing of the bed: make this smaller"));
        }
        Ok(Printer { size, edge })
    }

    pub fn room(&self) -> Room {
        Room { x: self.size[0] - 2.0 * self.edge, y: self.size[1] - 2.0 * self.edge, z: self.size[2] }
    }
}

/// The convex hull of points on the bed (Andrew's monotone chain).
fn hull(mut p: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let turn = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let chain = |points: &mut dyn Iterator<Item = (f64, f64)>| {
        let mut c: Vec<(f64, f64)> = Vec::new();
        for q in points {
            while c.len() >= 2 && turn(c[c.len() - 2], c[c.len() - 1], q) <= 0.0 {
                c.pop();
            }
            c.push(q);
        }
        c.pop();
        c
    };
    let mut h = chain(&mut p.iter().copied());
    h.extend(chain(&mut p.iter().rev().copied()));
    h
}

/// How far an outline reaches across the bed's x and y, turned by `deg`.
fn turned(outline: &[(f64, f64)], deg: f64) -> (f64, f64) {
    let (s, c) = deg.to_radians().sin_cos();
    let (mut x, mut y) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
    for &(u, v) in outline {
        let (a, b) = (u * c - v * s, u * s + v * c);
        x = (x.0.min(a), x.1.max(a));
        y = (y.0.min(b), y.1.max(b));
    }
    (x.1 - x.0, y.1 - y.0)
}

/// How far a piece `tall` that has to print as modeled is over the printer, mm (0 when it fits), turned on
/// the bed the best way, from points across the bed whose hull is its outline.
pub fn over_upright(points: Vec<(f64, f64)>, tall: f64, room: Room) -> f64 {
    let outline = hull(points);
    // Ranked by the bed alone: the height is the same whichever way it is turned.
    let bed = |deg: f64| {
        let (w, d) = turned(&outline, deg);
        (w - room.x).max(d - room.y)
    };
    let roomiest = |degrees: &mut dyn Iterator<Item = f64>| degrees.map(|d| (bed(d), d)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f64::INFINITY, 0.0));
    let (mut least, turn) = roomiest(&mut (0..180).map(f64::from));
    if least > EPS {
        // A tight fit can lie between two whole degrees.
        least = roomiest(&mut (-9..10).map(|k| turn + f64::from(k) / 10.0)).0;
    }
    let over = least.max(tall - room.z);
    if over <= EPS { 0.0 } else { over }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ROOM: Room = Room { x: 300.0, y: 300.0, z: 300.0 };

    fn over(w: f64, d: f64, tall: f64, room: Room) -> f64 {
        over_upright(vec![(0.0, 0.0), (w, 0.0), (w, d), (0.0, d)], tall, room)
    }

    #[test]
    fn a_long_bar_goes_corner_to_corner() {
        // At 45 degrees a 380 x 20 bar takes (380 + 20) / √2 = 282.8 mm each way.
        assert_eq!(over(380.0, 20.0, 20.0, ROOM), 0.0);
        // 410 x 20 takes 304.1: over by 4.1, whichever way it lies.
        let o = over(410.0, 20.0, 20.0, ROOM);
        assert!((o - (430.0 / 2f64.sqrt() - 300.0)).abs() < 1e-9, "{o}");
    }

    #[test]
    fn an_oblong_bed_takes_a_piece_turned_a_quarter() {
        assert_eq!(over(290.0, 190.0, 50.0, Room { x: 200.0, y: 300.0, z: 100.0 }), 0.0);
    }

    #[test]
    fn a_piece_too_big_says_by_how_much() {
        assert!((over(400.0, 400.0, 100.0, ROOM) - 100.0).abs() < 1e-9);
        assert!((over(100.0, 100.0, 330.0, ROOM) - 30.0).abs() < 1e-9);
    }

    #[test]
    fn a_ring_sector_fits_by_its_outline_where_its_box_does_not() {
        // Mould Maker's case: a 45 degree wedge, 310 mm out.
        let wedge = |r: f64| -> Vec<(f64, f64)> {
            let rim = (0..=64).map(|k| (45.0 * k as f64 / 64.0).to_radians().sin_cos()).map(|(s, c)| (r * c, r * s));
            std::iter::once((0.0, 0.0)).chain(rim).collect()
        };
        assert_eq!(over_upright(wedge(310.0), 245.0, ROOM), 0.0);
        assert!(over_upright(wedge(420.0), 245.0, ROOM) > 0.0);
    }

    #[test]
    fn a_way_between_whole_degrees_is_found() {
        // A sliver half a millimeter shorter than the diagonal of an oblong bed, which runs at atan(200 / 300)
        // = 33.69 degrees.
        assert_eq!(over(300f64.hypot(200.0) - 0.5, 0.001, 10.0, Room { x: 300.0, y: 200.0, z: 50.0 }), 0.0);
    }

    #[test]
    fn the_edge_comes_off_both_sides_of_the_bed_and_not_the_height() {
        let o = Printer::read(&json!({"printer_width": 300, "printer_depth": 200, "printer_height": 100, "edge": 5})).unwrap();
        assert_eq!(o.room(), Room { x: 290.0, y: 190.0, z: 100.0 });
        assert!(Printer::read(&json!({"edge": 110})).is_err());
        assert!(Printer::read(&json!({"edge": -1})).is_err());
        assert!(Printer::read(&json!({"printer_height": 0})).is_err());
    }
}
