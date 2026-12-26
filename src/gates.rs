//! The injection mold's fan and tunnel gates, besides the plain edge gate: their shapes from
//! numbers, worked out along the gate's way out of the part (`axis`, `sign`: the way from the
//! part towards the runner) and mapped to (u, v) at the end.
//!
//! - A **fan gate** spreads from the runner's end to a wide, thin slot along the part's side, so a
//!   flat or wide part fills evenly from one side with less flow marking and warp. Its outline in
//!   the parting is the land (as wide as the fan, [`LAND`](crate::injection) long) and a taper out
//!   to the runner's width; it is as thick as the gate thickness.
//! - A **tunnel gate** (submarine gate) is a cone from the runner's end, down at an angle through
//!   the core insert to the part's side below the parting. The ejected part shears off at its small
//!   end, so the runner comes away by itself. Its tip is the small end.

/// A point `along` the gate's way and `across` it, in (u, v).
pub fn uv(axis: usize, along: f64, across: f64) -> (f64, f64) {
    if axis == 0 { (along, across) } else { (across, along) }
}

/// A fan gate: its outline in (u, v), closed, from 0.5 mm inside the part's side at `edge`, out
/// across the land at full `width`, then tapering over `length` to the runner's diameter; and
/// its area.
pub struct Fan {
    pub outline: Vec<(f64, f64)>,
    pub area: f64,
    /// Where the runner meets it (along the way).
    pub outer: f64,
}

/// The taper's length: its sides spread no more than about 27° from the way, so plastic fills it
/// to the corners.
pub fn fan_length(width: f64, runner: f64) -> f64 {
    (width - runner).max(2.0)
}

pub fn fan(axis: usize, sign: f64, edge: f64, across: f64, width: f64, runner: f64, land: f64) -> Fan {
    let length = fan_length(width, runner);
    let (w, r) = (width / 2.0, runner.min(width) / 2.0);
    let (inner, land_end, outer) = (edge - sign * 0.5, edge + sign * land, edge + sign * (land + length));
    let outline = vec![
        uv(axis, inner, across - w),
        uv(axis, land_end, across - w),
        uv(axis, outer, across - r),
        uv(axis, outer, across + r),
        uv(axis, land_end, across + w),
        uv(axis, inner, across + w),
    ];
    let area = width * (land + 0.5) + (w + r) * length;
    Fan { outline, area, outer }
}

/// A tunnel gate's cone: from the runner's end (`from`, at the parting) to its tip in the part's
/// side (`to`, 0.3 mm in), with the radii at each end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tunnel {
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub radii: (f64, f64),
    /// Where the runner meets it (along the way).
    pub outer: f64,
}

/// The cone `angle` (degrees) from the opening direction, reaching the part's side at `wall`
/// (along the way), `depth` under the parting `h`, with a tip of `tip` diameter. Its wide end is
/// inside the runner, at the runner's end.
pub fn tunnel(axis: usize, sign: f64, wall: f64, across: f64, h: f64, depth: f64, angle: f64, tip: f64, runner: f64) -> Tunnel {
    let outer = wall + sign * depth * angle.to_radians().tan();
    let (fu, fv) = uv(axis, outer, across);
    // 0.3 mm on along the cone's line, into the part.
    let len = (depth * depth + (outer - wall).powi(2)).sqrt();
    let k = 0.3 / len.max(1e-9);
    let (tu, tv) = uv(axis, wall - sign * (outer - wall).abs() * k, across);
    Tunnel { from: [fu, fv, h], to: [tu, tv, h - depth - depth * k], radii: ((0.4 * runner).max(tip / 2.0), tip / 2.0), outer }
}

impl Tunnel {
    pub fn length(&self) -> f64 {
        (0..3).map(|i| (self.to[i] - self.from[i]).powi(2)).sum::<f64>().sqrt()
    }

    /// Its plastic: a frustum.
    pub fn volume(&self) -> f64 {
        let (a, b) = self.radii;
        std::f64::consts::PI * self.length() / 3.0 * (a * a + a * b + b * b)
    }

    /// Points along its middle from the wide end to `until` (0..1) of the way, `n` of them.
    pub fn line(&self, n: usize, until: f64) -> Vec<[f64; 3]> {
        (0..n).map(|i| {
            let t = until * i as f64 / (n - 1).max(1) as f64;
            [0, 1, 2].map(|j| self.from[j] + t * (self.to[j] - self.from[j]))
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fan_spreads_from_the_runner_to_its_width() {
        // Gated from -u: the part's side at u = -10, the runner out at -u.
        let f = fan(0, -1.0, -10.0, 0.0, 12.0, 4.0, 1.5);
        assert_eq!(f.outer, -10.0 - 1.5 - 8.0);
        assert_eq!(f.outline[0], (-9.5, -6.0));
        assert_eq!(f.outline[2], (-19.5, -2.0));
        assert_eq!(f.outline[3], (-19.5, 2.0));
        // A land 12 x 2 and a taper (12 + 4) / 2 x 8.
        assert!((f.area - (24.0 + 64.0)).abs() < 1e-9);
        // Along v the same, turned.
        let g = fan(1, 1.0, 5.0, 3.0, 12.0, 4.0, 1.5);
        assert_eq!(g.outline[0], (-3.0, 4.5));
        assert_eq!(g.outer, 5.0 + 9.5);
        // Narrower than the runner: a straight slot.
        assert_eq!(fan_length(3.0, 4.0), 2.0);
    }

    #[test]
    fn a_tunnel_runs_down_at_its_angle_to_the_side_under_the_parting() {
        let t = tunnel(0, -1.0, -10.0, 0.0, 0.0, 3.0, 45.0, 1.0, 4.0);
        assert!((t.outer + 13.0).abs() < 1e-9);
        assert_eq!(t.from, [-13.0, 0.0, 0.0]);
        // 0.3 mm on past the wall, still at 45°.
        assert!((t.to[0] - (-10.0 + 0.3 / 2f64.sqrt())).abs() < 1e-9, "{:?}", t.to);
        assert!((t.to[2] - (-3.0 - 0.3 / 2f64.sqrt())).abs() < 1e-9);
        assert_eq!(t.radii, (1.6, 0.5));
        assert!((t.length() - (18f64.sqrt() + 0.3)).abs() < 1e-9);
        let l = t.line(3, 1.0);
        assert_eq!(l[0], t.from);
        assert_eq!(l[2], t.to);
    }
}
