//! Where each cavity goes in the mold: which part, turned how far about the pull, and moved how
//! far. All in the mold's frame (u, v across, w the pull). No host calls: tested natively.
//!
//! A cavity is its part turned a quarter turn at a time about the part's middle (counterclockwise
//! seen from +w), then moved `by` across and `dw` up.

use crate::layout::Way;
use crate::plan::Bounds;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Which of the parts.
    pub part: usize,
    /// Quarter turns, 0 to 3.
    pub turn: u8,
    /// The part's middle (u, v), which it turns about.
    pub mid: (f64, f64),
    pub by: (f64, f64),
    pub dw: f64,
}

/// (x, y) turned `q` quarter turns counterclockwise.
pub fn rot(q: u8, (x, y): (f64, f64)) -> (f64, f64) {
    match q % 4 {
        0 => (x, y),
        1 => (-y, x),
        2 => (-x, -y),
        _ => (y, -x),
    }
}

impl Slot {
    /// The part where it is: not turned or moved.
    pub fn home() -> Slot {
        Slot { part: 0, turn: 0, mid: (0.0, 0.0), by: (0.0, 0.0), dw: 0.0 }
    }

    pub fn is_home(&self) -> bool {
        self.turn == 0 && self.by == (0.0, 0.0) && self.dw == 0.0
    }

    /// A point of the part (u, v) where it is in the mold.
    pub fn to_mold(&self, u: f64, v: f64) -> (f64, f64) {
        let (x, y) = rot(self.turn, (u - self.mid.0, v - self.mid.1));
        (x + self.mid.0 + self.by.0, y + self.mid.1 + self.by.1)
    }

    /// A point in the mold (u, v) back on the part as it was.
    pub fn to_part(&self, u: f64, v: f64) -> (f64, f64) {
        let (x, y) = rot((4 - self.turn % 4) % 4, (u - self.mid.0 - self.by.0, v - self.mid.1 - self.by.1));
        (x + self.mid.0, y + self.mid.1)
    }

    /// A box on the part where it lands in the mold.
    pub fn bounds(&self, b: &Bounds) -> Bounds {
        let (a, c) = (self.to_mold(b.min[0], b.min[1]), self.to_mold(b.max[0], b.max[1]));
        Bounds { min: [a.0.min(c.0), a.1.min(c.1), b.min[2] + self.dw], max: [a.0.max(c.0), a.1.max(c.1), b.max[2] + self.dw] }
    }

    /// A way on the part, as it points in the mold.
    pub fn way_to_mold(&self, w: Way) -> Way {
        turn_way(self.turn, w)
    }

    /// A way in the mold, as it points on the part.
    pub fn way_to_part(&self, w: Way) -> Way {
        turn_way((4 - self.turn % 4) % 4, w)
    }

    /// The (u, v) size of a box on the part once turned.
    pub fn size(&self, b: &Bounds) -> (f64, f64) {
        if self.turn % 2 == 0 { (b.size(0), b.size(1)) } else { (b.size(1), b.size(0)) }
    }
}

fn turn_way(q: u8, w: Way) -> Way {
    let d = if w.axis == 0 { (w.sign, 0.0) } else { (0.0, w.sign) };
    let (x, y) = rot(q, d);
    if x.abs() > 0.5 { Way { axis: 0, sign: x.signum() } } else { Way { axis: 1, sign: y.signum() } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn_takes_plus_u_to_plus_v_and_back() {
        let s = Slot { part: 0, turn: 1, mid: (10.0, 5.0), by: (100.0, 0.0), dw: 2.0 };
        assert_eq!(s.to_mold(12.0, 5.0), (110.0, 7.0));
        let back = s.to_part(110.0, 7.0);
        assert!((back.0 - 12.0).abs() < 1e-12 && (back.1 - 5.0).abs() < 1e-12);
        assert_eq!(s.way_to_mold(Way { axis: 0, sign: 1.0 }), Way { axis: 1, sign: 1.0 });
        assert_eq!(s.way_to_part(Way { axis: 1, sign: 1.0 }), Way { axis: 0, sign: 1.0 });
        let b = s.bounds(&Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 10.0, 3.0] });
        assert_eq!((b.min, b.max), ([105.0, -5.0, 2.0], [115.0, 15.0, 5.0]));
        assert_eq!(s.size(&Bounds { min: [0.0; 3], max: [20.0, 10.0, 3.0] }), (10.0, 20.0));
    }

    #[test]
    fn half_a_turn_reverses_both_ways() {
        let s = Slot { part: 0, turn: 2, mid: (0.0, 0.0), by: (0.0, 0.0), dw: 0.0 };
        assert_eq!(s.way_to_mold(Way { axis: 1, sign: 1.0 }), Way { axis: 1, sign: -1.0 });
        assert_eq!(s.to_mold(3.0, 4.0), (-3.0, -4.0));
        assert!(Slot { part: 0, turn: 0, mid: (1.0, 2.0), by: (0.0, 0.0), dw: 0.0 }.is_home());
    }
}
