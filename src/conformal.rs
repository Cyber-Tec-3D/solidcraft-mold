//! Conformal cooling (for 3D-printed inserts, #43's follow-up): one channel in each insert that
//! follows the part's shape at a set distance, instead of straight drilled lines. A printed
//! insert can have it; a machined one cannot be drilled that way.
//!
//! Seen along the opening direction, the channel runs to and fro across the part in rows along u
//! (a serpentine), turning outside the part's outline, with a straight leg in from the insert's
//! -u side to the first row and out again from the last, so a holder or plate can be drilled to
//! meet it. Along each row its height follows the part: in the cavity insert the channel's middle
//! stays `offset` above every point of the part within `offset` and a half step across (a height
//! map of the part's top, dilated), in the core `offset` below the part's bottom, and in both at
//! least `d / 2 + 2` clear of the parting surface and the insert's back. It is drawn as straight
//! segments (a 3D polyline, which SolidCraft pipes cleanly), so between two points it never dips
//! below them: the dilation covers the part between the samples.

use crate::plan::Bounds;

/// Which insert the channel is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Cavity,
    Core,
}

/// A height map of the part's top (cavity side) or bottom (core side) over a grid of cells; None
/// where the part isn't.
#[derive(Clone, Debug)]
pub struct Heights {
    pub min: [f64; 2],
    pub cell: f64,
    pub n: [usize; 2],
    pub h: Vec<Option<f64>>,
}

impl Heights {
    /// From the part's runs (lowest first) along lines at the cells' middles over `area`.
    pub fn read(runs: &dyn Fn(f64, f64) -> Vec<(f64, f64)>, area: &Bounds, cell: f64, side: Side) -> Self {
        let n = [((area.size(0) / cell).ceil() as usize).max(1), ((area.size(1) / cell).ceil() as usize).max(1)];
        let mut h = Vec::with_capacity(n[0] * n[1]);
        for i in 0..n[0] {
            for j in 0..n[1] {
                let (u, v) = (area.min[0] + (i as f64 + 0.5) * cell, area.min[1] + (j as f64 + 0.5) * cell);
                let r = runs(u, v);
                h.push(match side {
                    Side::Cavity => r.last().map(|x| x.1),
                    Side::Core => r.first().map(|x| x.0),
                });
            }
        }
        Heights { min: [area.min[0], area.min[1]], cell, n, h }
    }

    /// The highest top (cavity) or lowest bottom (core) of the part within `radius` across of
    /// (u, v), or None if the part isn't there.
    pub fn reach(&self, u: f64, v: f64, radius: f64, side: Side) -> Option<f64> {
        let span = (radius / self.cell).ceil() as isize + 1;
        let ci = ((u - self.min[0]) / self.cell).floor() as isize;
        let cj = ((v - self.min[1]) / self.cell).floor() as isize;
        let mut best: Option<f64> = None;
        for i in ci - span..=ci + span {
            for j in cj - span..=cj + span {
                if i < 0 || j < 0 || i >= self.n[0] as isize || j >= self.n[1] as isize {
                    continue;
                }
                let (cu, cv) = (self.min[0] + (i as f64 + 0.5) * self.cell, self.min[1] + (j as f64 + 0.5) * self.cell);
                // A cell counts if any of it is within the radius.
                let du = ((cu - u).abs() - self.cell / 2.0).max(0.0);
                let dv = ((cv - v).abs() - self.cell / 2.0).max(0.0);
                if du * du + dv * dv > radius * radius {
                    continue;
                }
                if let Some(h) = self.h[i as usize * self.n[1] + j as usize] {
                    best = Some(match (best, side) {
                        (None, _) => h,
                        (Some(b), Side::Cavity) => b.max(h),
                        (Some(b), Side::Core) => b.min(h),
                    });
                }
            }
        }
        best
    }
}

/// The rows across v: `pitch` apart, centred on the part's v range, at least half a pitch in from
/// its edges (where a gate may come in) unless only one fits, none within `avoid` (centre, half
/// width) of another line.
pub fn rows(part: (f64, f64), pitch: f64, avoid: &[(f64, f64)]) -> Vec<f64> {
    let span = part.1 - part.0;
    let n = ((span / pitch).floor() as usize).max(1);
    let first = (part.0 + part.1) / 2.0 - (n - 1) as f64 * pitch / 2.0;
    (0..n).map(|k| first + k as f64 * pitch).filter(|&v| avoid.iter().all(|&(c, half)| (v - c).abs() > half)).collect()
}

/// The rows either side of a sprue at `centre`: half a pitch from it, then a pitch apart, as
/// many as are within the part's v range (at least the two beside the sprue).
pub fn rows_round(centre: f64, part: (f64, f64), pitch: f64) -> Vec<f64> {
    let mut out = Vec::new();
    for k in 0.. {
        let off = (k as f64 + 0.5) * pitch;
        let (lo, hi) = (centre - off, centre + off);
        let (lo_in, hi_in) = (lo >= part.0, hi <= part.1);
        if k > 0 && !lo_in && !hi_in {
            break;
        }
        if k == 0 || lo_in {
            out.insert(0, lo);
        }
        if k == 0 || hi_in {
            out.push(hi);
        }
    }
    out
}

/// What the channel must keep to.
pub struct Limits<'a> {
    pub side: Side,
    pub diameter: f64,
    /// From the part's surface to the channel's middle.
    pub offset: f64,
    /// Points along a row, this far apart.
    pub step: f64,
    /// The insert (its back at the far side from the part).
    pub insert: Bounds,
    /// The rows run across this u range (past the part's outline) and turn outside it.
    pub u_range: (f64, f64),
    /// The parting surface's height at (u, v).
    pub parting: &'a dyn Fn(f64, f64) -> f64,
}

/// The channel's path, or why there is none: in along -u at the first row's height, to and fro
/// along the rows, out along -u (an even number of rows) or +u (odd) from the last.
pub fn path(heights: &Heights, row_vs: &[f64], l: &Limits) -> Result<Vec<[f64; 3]>, String> {
    if row_vs.is_empty() {
        return Err("no room for a row of the channel clear of the sprue".into());
    }
    let room = l.diameter / 2.0 + 2.0;
    let radius = l.offset + l.step / 2.0;
    // The channel's height at (u, v): clear of the part and the parting.
    let at = |u: f64, v: f64| -> f64 {
        let parting = (l.parting)(u, v);
        match l.side {
            Side::Cavity => heights.reach(u, v, radius, l.side).map_or(parting + room, |top| top + l.offset).max(parting + room),
            Side::Core => heights.reach(u, v, radius, l.side).map_or(parting - room, |bottom| bottom - l.offset).min(parting - room),
        }
    };
    let (u0, u1) = l.u_range;
    let steps = (((u1 - u0) / l.step).ceil() as usize).max(1);
    let mut pts: Vec<[f64; 3]> = Vec::new();
    for (k, &v) in row_vs.iter().enumerate() {
        let forward = k.is_multiple_of(2);
        let mut row: Vec<[f64; 3]> = (0..=steps)
            .map(|s| {
                let t = s as f64 / steps as f64;
                let u = if forward { u0 + t * (u1 - u0) } else { u1 - t * (u1 - u0) };
                [u, v, at(u, v)]
            })
            .collect();
        // No steeper than 45°, by moving points further from the part (never nearer): water
        // flows round gentle bends, and a print needs no support inside them.
        let rise = (u1 - u0) / steps as f64;
        for pass in 0..2 {
            for i in 1..row.len() {
                let (a, b) = if pass == 0 { (i - 1, i) } else { (row.len() - i, row.len() - i - 1) };
                row[b][2] = match l.side {
                    Side::Cavity => row[b][2].max(row[a][2] - rise),
                    Side::Core => row[b][2].min(row[a][2] + rise),
                };
            }
        }
        if k == 0 {
            // In from the insert's -u side, level with the row's start.
            pts.push([l.insert.min[0] - 1.0, v, row[0][2]]);
        }
        // From the second row on, the turn from the last row is straight across, past the part.
        pts.extend(row);
    }
    // Out from the last row, level, through the side it ended on.
    if let Some(&last) = pts.last() {
        let out = if row_vs.len().is_multiple_of(2) { l.insert.min[0] - 1.0 } else { l.insert.max[0] + 1.0 };
        pts.push([out, last[1], last[2]]);
    }
    // Clear of the insert's back everywhere: the most it lacks, for the message.
    let need = pts
        .iter()
        .map(|p| match l.side {
            Side::Cavity => p[2] + room - l.insert.max[2],
            Side::Core => l.insert.min[2] + room - p[2],
        })
        .fold(f64::NEG_INFINITY, f64::max);
    if need > 1e-9 {
        return Err(format!(
            "the {} is too thin for a conformal channel {} mm from the part: make the wall {} mm thicker, or the offset smaller",
            if l.side == Side::Cavity { "cavity insert" } else { "core insert" },
            crate::plan::round(l.offset),
            crate::plan::round((need * 10.0).ceil() / 10.0)
        ));
    }
    // Drop points in line with their neighbours (a straight run along a flat part).
    let mut kept: Vec<[f64; 3]> = Vec::with_capacity(pts.len());
    for p in pts {
        if kept.len() >= 2 {
            let (a, b) = (kept[kept.len() - 2], kept[kept.len() - 1]);
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let bp = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
            let cross = [ab[1] * bp[2] - ab[2] * bp[1], ab[2] * bp[0] - ab[0] * bp[2], ab[0] * bp[1] - ab[1] * bp[0]];
            if cross.iter().all(|c| c.abs() < 1e-9) && ab.iter().zip(&bp).map(|(x, y)| x * y).sum::<f64>() > 0.0 {
                kept.pop();
            }
        }
        kept.push(p);
    }
    Ok(kept)
}

/// The path's length.
pub fn length(pts: &[[f64; 3]]) -> f64 {
    pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt()).sum()
}

/// The least distance across (u, v) from the path to a point, and whether that part of the path
/// is within `w_range` in height.
pub fn passes_near(pts: &[[f64; 3]], at: (f64, f64), w_range: (f64, f64)) -> f64 {
    let mut best = f64::INFINITY;
    for s in pts.windows(2) {
        let (a, b) = (s[0], s[1]);
        let (du, dv) = (b[0] - a[0], b[1] - a[1]);
        let len2 = du * du + dv * dv;
        let t = if len2 > 0.0 { (((at.0 - a[0]) * du + (at.1 - a[1]) * dv) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let w = a[2] + t * (b[2] - a[2]);
        if w < w_range.0 || w > w_range.1 {
            continue;
        }
        let (pu, pv) = (a[0] + t * du, a[1] + t * dv);
        best = best.min(((pu - at.0).powi(2) + (pv - at.1).powi(2)).sqrt());
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dome-ish part: a 40 x 20 box 10 high with a 10 x 10 boss 5 higher in its middle.
    fn part(u: f64, v: f64) -> Vec<(f64, f64)> {
        if !(-20.0..20.0).contains(&u) || !(-10.0..10.0).contains(&v) {
            return Vec::new();
        }
        let top = if (-5.0..5.0).contains(&u) && (-5.0..5.0).contains(&v) { 15.0 } else { 10.0 };
        vec![(0.0, top)]
    }

    fn area() -> Bounds {
        Bounds { min: [-40.0, -30.0, -20.0], max: [40.0, 30.0, 40.0] }
    }

    fn limits(side: Side, parting: &dyn Fn(f64, f64) -> f64) -> Limits<'_> {
        Limits { side, diameter: 6.0, offset: 8.0, step: 2.0, insert: area(), u_range: (-28.0, 28.0), parting }
    }

    #[test]
    fn the_reach_is_the_part_within_the_radius() {
        let h = Heights::read(&part, &area(), 1.0, Side::Cavity);
        assert_eq!(h.reach(0.0, 0.0, 1.0, Side::Cavity), Some(15.0));
        assert_eq!(h.reach(-15.0, 0.0, 1.0, Side::Cavity), Some(10.0));
        // 4 mm off the boss's edge, a 5 mm radius still sees it.
        assert_eq!(h.reach(9.0, 0.0, 5.0, Side::Cavity), Some(15.0));
        assert_eq!(h.reach(30.0, 0.0, 5.0, Side::Cavity), None);
        let b = Heights::read(&part, &area(), 1.0, Side::Core);
        assert_eq!(b.reach(0.0, 0.0, 2.0, Side::Core), Some(0.0));
    }

    #[test]
    fn rows_are_centred_and_keep_off_the_sprue() {
        assert_eq!(rows((-10.0, 10.0), 10.0, &[]), vec![-5.0, 5.0]);
        assert_eq!(rows((-15.0, 15.0), 10.0, &[]), vec![-10.0, 0.0, 10.0]);
        assert_eq!(rows((-15.0, 15.0), 10.0, &[(0.0, 4.0)]), vec![-10.0, 10.0]);
        assert_eq!(rows((-2.0, 2.0), 10.0, &[]), vec![0.0]);
    }

    #[test]
    fn rows_round_a_sprue_are_either_side_of_it() {
        assert_eq!(rows_round(0.0, (-17.0, 17.0), 16.0), vec![-8.0, 8.0]);
        assert_eq!(rows_round(0.0, (-30.0, 30.0), 16.0), vec![-24.0, -8.0, 8.0, 24.0]);
        assert_eq!(rows_round(5.0, (-30.0, 30.0), 16.0), vec![-19.0, -3.0, 13.0, 29.0]);
        assert_eq!(rows_round(0.0, (-4.0, 4.0), 16.0), vec![-8.0, 8.0]);
    }

    #[test]
    fn the_cavity_channel_follows_the_top_at_the_offset_and_stays_clear() {
        let parting = |_: f64, _: f64| 0.0;
        let h = Heights::read(&part, &area(), 0.5, Side::Cavity);
        let l = limits(Side::Cavity, &parting);
        let p = path(&h, &[0.0], &l).unwrap();
        // In at -u, out at +u (one row), level legs.
        assert_eq!(p.first().unwrap()[0], -41.0);
        assert_eq!(p.last().unwrap()[0], 41.0);
        // Over the boss: 8 above 15; over the box away from the boss (past the 45° slope down from
        // the boss): 8 above 10.
        let over = |u: f64| {
            p.windows(2).find(|w| (w[0][0] - u) * (w[1][0] - u) <= 0.0 && w[0][0] != w[1][0]).map(|w| {
                let t = (u - w[0][0]) / (w[1][0] - w[0][0]);
                w[0][2] + t * (w[1][2] - w[0][2])
            })
        };
        assert_eq!(over(0.0), Some(23.0));
        assert_eq!(over(-21.0), Some(18.0));
        // Every point is at least the offset above any part point within the offset across.
        for q in &p {
            if let Some(top) = h.reach(q[0], q[1], 8.0, Side::Cavity) {
                assert!(q[2] >= top + 8.0 - 1e-9, "{q:?}");
            }
            assert!(q[2] >= 0.0 + 5.0);
        }
    }

    #[test]
    fn the_core_channel_runs_under_the_part_and_two_rows_come_back_to_the_same_side() {
        let parting = |_: f64, _: f64| 0.0;
        let h = Heights::read(&part, &area(), 0.5, Side::Core);
        let l = limits(Side::Core, &parting);
        let p = path(&h, &[-5.0, 5.0], &l).unwrap();
        assert!(p.iter().all(|q| q[2] <= -5.0));
        assert!(p.iter().filter(|q| (-20.0..20.0).contains(&q[0])).all(|q| q[2] <= -8.0 + 1e-9));
        assert_eq!(p.first().unwrap()[0], -41.0);
        assert_eq!(p.last().unwrap()[0], -41.0);
        // The turn goes straight across at the end of the range, at +u.
        assert!(p.windows(2).any(|w| w[0][0] == 28.0 && w[1][0] == 28.0 && w[0][1] == -5.0 && w[1][1] == 5.0));
    }

    #[test]
    fn the_channel_is_never_steeper_than_45_degrees() {
        let parting = |_: f64, _: f64| 0.0;
        let h = Heights::read(&part, &area(), 0.5, Side::Cavity);
        let p = path(&h, &[0.0], &limits(Side::Cavity, &parting)).unwrap();
        for w in p.windows(2) {
            let run = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
            assert!((w[1][2] - w[0][2]).abs() <= run + 1e-9, "{w:?}");
        }
    }

    #[test]
    fn too_thin_an_insert_is_refused_with_how_much_thicker() {
        let parting = |_: f64, _: f64| 0.0;
        let h = Heights::read(&part, &area(), 0.5, Side::Cavity);
        let mut l = limits(Side::Cavity, &parting);
        l.insert.max[2] = 20.0;
        let e = path(&h, &[0.0], &l).unwrap_err();
        assert!(e.contains("cavity insert is too thin") && e.contains("8 mm thicker"), "{e}");
    }

    #[test]
    fn the_distance_to_a_sprue_counts_only_where_the_channel_is_in_its_height() {
        let p = vec![[-10.0, 0.0, 20.0], [10.0, 0.0, 20.0]];
        assert_eq!(passes_near(&p, (0.0, 3.0), (0.0, 30.0)), 3.0);
        assert_eq!(passes_near(&p, (0.0, 3.0), (25.0, 30.0)), f64::INFINITY);
        assert!((length(&p) - 20.0).abs() < 1e-9);
    }
}
