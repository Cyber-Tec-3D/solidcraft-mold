//! The mold's layout, worked out from numbers alone: no host calls here, so all of it is tested
//! natively.
//!
//! Everything is in the mold's own frame: `w` runs along the pull direction (the way the halves
//! come apart) and `u`, `v` across it. [`Frame`] turns those into world coordinates.

/// The pull direction as a world axis, and the two axes across it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// World axis index of `w`, the pull direction: 0 X, 1 Y, 2 Z.
    pub w: usize,
}

impl Frame {
    pub fn new(axis: usize) -> Self {
        Frame { w: axis }
    }
    fn u(self) -> usize {
        (self.w + 1) % 3
    }
    fn v(self) -> usize {
        (self.w + 2) % 3
    }
    /// The world point at (u, v, w).
    pub fn world(self, u: f64, v: f64, w: f64) -> [f64; 3] {
        let mut p = [0.0; 3];
        p[self.u()] = u;
        p[self.v()] = v;
        p[self.w] = w;
        p
    }
    /// (u, v, w) of a world point.
    pub fn local(self, p: [f64; 3]) -> [f64; 3] {
        [p[self.u()], p[self.v()], p[self.w]]
    }
    /// The world unit vector along w.
    pub fn normal(self) -> [f64; 3] {
        self.world(0.0, 0.0, 1.0)
    }
    /// The world unit vector along u.
    pub fn u_axis(self) -> [f64; 3] {
        self.world(1.0, 0.0, 0.0)
    }
    /// The world unit vector along v.
    pub fn v_axis(self) -> [f64; 3] {
        self.world(0.0, 1.0, 0.0)
    }
    pub fn axis_name(self) -> &'static str {
        ["X", "Y", "Z"][self.w]
    }
}

/// A box in the mold's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds {
    /// The box in the frame, from a world box.
    pub fn size(&self, i: usize) -> f64 {
        self.max[i] - self.min[i]
    }
    pub fn mid(&self, i: usize) -> f64 {
        (self.min[i] + self.max[i]) / 2.0
    }
    pub fn grown(&self, by: f64) -> Self {
        Bounds { min: self.min.map(|x| x - by), max: self.max.map(|x| x + by) }
    }
}

/// Columns across the part, along w, sampled on an `n` by `n` grid: where to look for material.
#[derive(Clone, Debug)]
pub struct Grid {
    pub n: usize,
    pub bounds: Bounds,
}

impl Grid {
    /// (u, v) of column `c`, the middle of its cell.
    pub fn column(&self, c: usize) -> (f64, f64) {
        let (i, j) = (c / self.n, c % self.n);
        let u = self.bounds.min[0] + (i as f64 + 0.5) / self.n as f64 * self.bounds.size(0);
        let v = self.bounds.min[1] + (j as f64 + 0.5) / self.n as f64 * self.bounds.size(1);
        (u, v)
    }
    pub fn columns(&self) -> usize {
        self.n * self.n
    }
    /// The columns next to `c`, diagonals included.
    pub fn neighbours(&self, c: usize) -> impl Iterator<Item = usize> + '_ {
        let (i, j) = ((c / self.n) as i64, (c % self.n) as i64);
        let n = self.n as i64;
        (-1..=1).flat_map(move |di| (-1..=1).map(move |dj| (di, dj))).filter_map(move |(di, dj)| {
            let (a, b) = (i + di, j + dj);
            ((di, dj) != (0, 0) && (0..n).contains(&a) && (0..n).contains(&b)).then_some((a * n + b) as usize)
        })
    }
}

/// The heights (w) the part is sampled at: `m` of them, each in the middle of its slice.
pub fn sample_heights(bounds: &Bounds, m: usize) -> Vec<f64> {
    (0..m).map(|k| bounds.min[2] + (k as f64 + 0.5) / m as f64 * bounds.size(2)).collect()
}

/// Where the mold splits, along w.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parting {
    Widest,
    Middle,
    /// This far above the part's base.
    Height(f64),
}

/// How far (mm) a base or top may stand from level and still be taken as level: below it, the
/// difference is the triangles' rounding, not the part.
pub const LEVEL: f64 = 0.01;

/// The parting height, given how many grid columns hold material at each sample height.
///
/// Widest takes the sample with most material; among equals, the one nearest the middle. A part
/// widest in its lowest (or highest) slice has a flat base (or top) there, so the mold parts at
/// that face itself: an open-faced cavity in one half and a flat lid for the other.
///
/// `base_under(h)` is where the material standing at `h` starts at its highest (the highest of the
/// bottoms of the columns' runs that reach `h`), and `top_over(h)` where it ends at its lowest: a
/// widest section that runs down to the part's base parts where all of that base has started, not
/// at its lowest point. On a level base the two are the same; on a base tilted or crowned a little,
/// the lowest point is a spot, and a parting there leaves the whole cavity closed in the top half
/// (#27).
pub fn parting_height(parting: Parting, bounds: &Bounds, heights: &[f64], counts: &[usize], base_under: impl Fn(f64) -> f64, top_over: impl Fn(f64) -> f64) -> Result<f64, String> {
    let (lo, hi) = (bounds.min[2], bounds.max[2]);
    match parting {
        Parting::Middle => Ok((lo + hi) / 2.0),
        Parting::Height(h) => {
            if !(0.0..=bounds.size(2) + 1e-9).contains(&h) {
                return Err(format!("the parting height must be between 0 and {} mm, the part's height", round(bounds.size(2))));
            }
            Ok(lo + h)
        }
        Parting::Widest => {
            let best = counts.iter().copied().max().unwrap_or(0);
            let middle = (lo + hi) / 2.0;
            if best == 0 || counts.len() < 2 {
                return Ok(middle);
            }
            // Runs of slices all at the widest, as (first, last) slice.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for k in 0..counts.len() {
                if counts[k] == best {
                    match runs.last_mut() {
                        Some((_, last)) if *last + 1 == k => *last = k,
                        _ => runs.push((k, k)),
                    }
                }
            }
            let last = counts.len() - 1;
            // A base or top within LEVEL of its extreme is level: the difference is the mesh's.
            let level = |extreme: f64, full: f64| if (full - extreme).abs() < LEVEL { extreme } else { full };
            // Each run's parting height: a run from the bottom slice is a flat base, so the base
            // itself; from the top slice, the top; through both, a prism, so the middle; else the
            // middle of the run, which for a ball is its equator, between two slices.
            let height = |&(a, b): &(usize, usize)| match (a == 0, b == last) {
                (true, true) => middle,
                (true, false) => level(lo, base_under(heights[b]).clamp(lo, heights[b])),
                (false, true) => level(hi, top_over(heights[a]).clamp(heights[a], hi)),
                (false, false) => (heights[a] + heights[b]) / 2.0,
            };
            Ok(runs.iter().map(height).min_by(|a, b| (a - middle).abs().total_cmp(&(b - middle).abs())).unwrap_or(middle))
        }
    }
}

/// Where a half can't pull straight off the casting: an undercut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Undercut {
    pub column: usize,
    /// The parting height over that column.
    pub height: f64,
    /// In the top half (else the bottom).
    pub top: bool,
}

/// The column to pour into: one of the highest (within a quarter of the part's height of the
/// top), the nearest of them to the middle of the part's widest section. `allowed` leaves out
/// columns a port must keep clear of (an insert, say).
pub fn spout_column(grid: &Grid, tops: &[Option<f64>], centre: (f64, f64)) -> Option<usize> {
    spout_column_allowed(grid, tops, centre, |_| true)
}

/// [`spout_column`] over the allowed columns only.
pub fn spout_column_allowed(grid: &Grid, tops: &[Option<f64>], centre: (f64, f64), allowed: impl Fn(usize) -> bool) -> Option<usize> {
    let highest = (0..tops.len()).filter(|&c| allowed(c)).filter_map(|c| tops[c]).fold(f64::NEG_INFINITY, f64::max);
    if !highest.is_finite() {
        return None;
    }
    let near = highest - grid.bounds.size(2) / 4.0;
    (0..tops.len())
        .filter(|&c| allowed(c) && tops[c].is_some_and(|t| t >= near))
        .min_by(|&a, &b| distance(grid.column(a), centre).total_cmp(&distance(grid.column(b), centre)))
}

/// Where to put a spout that is meant for the part's middle: the middle itself when the part is as
/// high there as at the chosen column (a flat top, say), else the column; and the height there. A
/// grid column is up to half a cell off the middle, which a flat-topped part shows.
pub fn centred_spout(column: (f64, f64), top_at_column: Option<f64>, top_at_middle: Option<f64>, middle: (f64, f64)) -> ((f64, f64), Option<f64>) {
    match (top_at_column, top_at_middle) {
        (Some(a), Some(b)) if b >= a - 0.05 => (middle, Some(b)),
        _ => (column, top_at_column),
    }
}

/// Columns for `count` air vents: the part's local high points first, highest first, then the
/// highest of the rest; each at least `spacing` from the spout at `spout` and from the other vents.
pub fn vent_columns(grid: &Grid, tops: &[Option<f64>], spout: Option<(f64, f64)>, count: usize, spacing: f64) -> Vec<usize> {
    vent_columns_allowed(grid, tops, spout, count, spacing, |_| true)
}

/// [`vent_columns`] over the allowed columns only.
pub fn vent_columns_allowed(grid: &Grid, tops: &[Option<f64>], spout: Option<(f64, f64)>, count: usize, spacing: f64, allowed: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tops.len()).filter(|&c| allowed(c) && tops[c].is_some()).collect();
    let peak = |c: usize| grid.neighbours(c).all(|d| tops[d].is_none_or(|t| t <= tops[c].unwrap_or(f64::NEG_INFINITY) + 1e-9));
    order.sort_by(|&a, &b| peak(b).cmp(&peak(a)).then(tops[b].unwrap_or(0.0).total_cmp(&tops[a].unwrap_or(0.0))).then(a.cmp(&b)));
    let mut taken: Vec<(f64, f64)> = spout.into_iter().collect();
    let mut vents = Vec::new();
    for c in order {
        if vents.len() == count {
            break;
        }
        let at = grid.column(c);
        if taken.iter().all(|&t| distance(t, at) >= spacing) {
            vents.push(c);
            taken.push(at);
        }
    }
    vents
}

/// The mold block around the cavity: the cavity's box grown by the wall on every side.
pub fn block(cavity: &Bounds, wall: f64) -> Bounds {
    cavity.grown(wall)
}

/// The side of the mold left without a key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    /// -u.
    #[allow(dead_code)]
    Low,
    /// +u: the casting mold's.
    High,
}

/// (u, v) of the registration keys, on the parting surface, in the middle of the wall on three
/// sides: with the fourth side left out, the top half fits on one way only.
pub fn key_positions(cavity: &Bounds, wall: f64, free: Side) -> Vec<(f64, f64)> {
    let (uc, vc) = (cavity.mid(0), cavity.mid(1));
    let h = wall / 2.0;
    let end = match free {
        Side::Low => (cavity.max[0] + h, vc),
        Side::High => (cavity.min[0] - h, vc),
    };
    vec![end, (uc, cavity.min[1] - h), (uc, cavity.max[1] + h)]
}

/// The four wall-midpoint places a registration key can sit on the parting plane, in the order
/// (-u, -v, +v, +u): any three of them key the halves one way only, so a wall cut away by an
/// exposed face or a hole can drop out without leaving only a symmetric pair opposite each other.
pub fn key_candidates(cavity: &Bounds, wall: f64) -> Vec<(f64, f64)> {
    let (uc, vc) = (cavity.mid(0), cavity.mid(1));
    let h = wall / 2.0;
    vec![
        (cavity.min[0] - h, vc),
        (uc, cavity.min[1] - h),
        (uc, cavity.max[1] + h),
        (cavity.max[0] + h, vc),
    ]
}

/// (u, v) of the clamp bolt holes: one at each corner, in the middle of the wall.
pub fn bolt_positions(cavity: &Bounds, wall: f64) -> Vec<(f64, f64)> {
    let h = wall / 2.0;
    let (u0, u1, v0, v1) = (cavity.min[0] - h, cavity.max[0] + h, cavity.min[1] - h, cavity.max[1] + h);
    vec![(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
}

/// The least material left either side of a key's socket or a bolt hole, so the wall holds.
pub const MIN_MATERIAL: f64 = 1.5;

/// Checks the wall is thick enough for the keys and bolt holes; the error says how thick it must
/// be.
pub fn check_wall(wall: f64, key: Option<(f64, f64)>, bolt: Option<f64>) -> Result<(), String> {
    let mut need = 0.0f64;
    let mut what = "";
    if let Some((d, clearance)) = key {
        let n = d + 2.0 * clearance + 2.0 * MIN_MATERIAL;
        if n > need {
            need = n;
            what = "the registration keys";
        }
    }
    if let Some(d) = bolt {
        let n = d + 2.0 * MIN_MATERIAL;
        if n > need {
            need = n;
            what = "the bolt holes";
        }
    }
    if wall + 1e-9 < need {
        return Err(format!("a {} mm wall is too thin for {what}: make the wall at least {} mm, or make them smaller", round(wall), round(need)));
    }
    Ok(())
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// A length as people read it: three decimals at most.
pub fn round(x: f64) -> f64 {
    // `+ 0.0` turns -0 into 0, so a reply never shows "-0.0".
    (x * 1000.0).round() / 1000.0 + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Bounds {
        Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 20.0] }
    }

    #[test]
    fn frame_maps_round_trip() {
        for w in 0..3 {
            let f = Frame::new(w);
            let p = [1.0, 2.0, 3.0];
            let l = f.local(p);
            assert_eq!(f.world(l[0], l[1], l[2]), p);
            assert_eq!(f.normal()[w], 1.0);
        }
        assert_eq!(Frame::new(2).world(1.0, 2.0, 3.0), [1.0, 2.0, 3.0]);
        assert_eq!(Frame::new(0).world(1.0, 2.0, 3.0), [3.0, 1.0, 2.0]);
    }

    #[test]
    fn widest_parts_at_the_fullest_slice_nearest_the_middle() {
        let b = cube();
        let h = sample_heights(&b, 4);
        assert_eq!(h, vec![2.5, 7.5, 12.5, 17.5]);
        // A ball: fullest in the two middle slices, so its equator between them.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[3, 9, 9, 3], |_| 0.0, |_| 20.0).unwrap(), 10.0);
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[3, 5, 9, 3], |_| 0.0, |_| 20.0).unwrap(), 12.5);
        // Two separate widest places: the one nearer the middle.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[3, 9, 3, 9], |_| 0.0, |_| 20.0).unwrap(), 7.5);
    }

    #[test]
    fn widest_at_the_base_parts_on_the_base_itself() {
        let b = cube();
        let h = sample_heights(&b, 4);
        // A cone standing on its base.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[9, 6, 3, 1], |_| 0.0, |_| 20.0).unwrap(), 0.0);
        // Upside down.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[1, 3, 6, 9], |_| 0.0, |_| 20.0).unwrap(), 20.0);
        // A prism, the same all the way up: the middle.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[9, 9, 9, 9], |_| 0.0, |_| 20.0).unwrap(), 10.0);
    }

    #[test]
    fn a_base_tilted_or_crowned_a_little_parts_where_all_of_it_has_started() {
        let b = cube();
        let h = sample_heights(&b, 4);
        // A cone whose base rises 0.5 mm from one side to the other (#27): where the base is
        // highest, not at its lowest spot, where the plane would only touch it.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[9, 6, 3, 1], |_| 0.5, |_| 20.0).unwrap(), 0.5);
        // Upside down, its top dips 0.5 mm.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[1, 3, 6, 9], |_| 0.0, |_| 19.5).unwrap(), 19.5);
        // Within LEVEL of the extreme: level, the rest is the mesh.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[9, 6, 3, 1], |_| 0.004, |_| 20.0).unwrap(), 0.0);
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[1, 3, 6, 9], |_| 0.0, |_| 19.996).unwrap(), 20.0);
        // Never past the widest stretch's own slices.
        assert_eq!(parting_height(Parting::Widest, &b, &h, &[9, 6, 3, 1], |_| 4.0, |_| 20.0).unwrap(), 2.5);
    }

    #[test]
    fn a_given_height_is_measured_from_the_base_and_checked() {
        let b = Bounds { min: [0.0, 0.0, 5.0], max: [1.0, 1.0, 25.0] };
        assert_eq!(parting_height(Parting::Height(4.0), &b, &[], &[], |_| 5.0, |_| 25.0).unwrap(), 9.0);
        assert!(parting_height(Parting::Height(21.0), &b, &[], &[], |_| 5.0, |_| 25.0).is_err());
        assert_eq!(parting_height(Parting::Middle, &b, &[], &[], |_| 5.0, |_| 25.0).unwrap(), 15.0);
    }

    #[test]
    fn a_spout_snaps_to_the_middle_only_where_the_part_is_as_high() {
        assert_eq!(centred_spout((19.0, 14.25), Some(20.0), Some(20.0), (20.0, 15.0)), ((20.0, 15.0), Some(20.0)));
        // A higher middle takes the spout there at its own height, not the column's lower top.
        assert_eq!(centred_spout((19.0, 14.25), Some(20.0), Some(24.0), (20.0, 15.0)), ((20.0, 15.0), Some(24.0)));
        assert_eq!(centred_spout((19.0, 14.25), Some(20.0), Some(19.0), (20.0, 15.0)), ((19.0, 14.25), Some(20.0)));
        assert_eq!(centred_spout((19.0, 14.25), Some(20.0), None, (20.0, 15.0)), ((19.0, 14.25), Some(20.0)));
    }

    #[test]
    fn spout_goes_in_the_middle_of_the_high_ground_and_vents_on_other_peaks() {
        // 5 by 5 columns over 0..50: a high middle, and two lower bumps at the corners.
        let grid = Grid { n: 5, bounds: Bounds { min: [0.0, 0.0, 0.0], max: [50.0, 50.0, 40.0] } };
        let mut tops = vec![Some(10.0); 25];
        tops[12] = Some(40.0);
        tops[0] = Some(25.0);
        tops[24] = Some(20.0);
        tops[4] = None;
        let spout = spout_column(&grid, &tops, (25.0, 25.0));
        assert_eq!(spout, Some(12));
        let spout_at = spout.map(|c| grid.column(c));
        let vents = vent_columns(&grid, &tops, spout_at, 2, 10.0);
        assert_eq!(vents, vec![0, 24]);
        // Spaced apart: two vents can't both go next to each other.
        let close = vent_columns(&grid, &tops, spout_at, 3, 25.0);
        assert!(close.iter().all(|&c| distance(grid.column(c), grid.column(12)) >= 25.0));
        // The spout's actual place is what vents keep clear of (it can move off its column to the middle).
        let shifted = vent_columns(&grid, &tops, Some((5.0, 5.0)), 2, 10.0);
        assert!(!shifted.contains(&0));
        assert!(shifted.iter().all(|&c| distance(grid.column(c), (5.0, 5.0)) >= 10.0));
        // Allowed columns: a spout moves to the nearest kept high point, and none when all are out.
        let blocked = spout_column_allowed(&grid, &tops, (25.0, 25.0), |c| c != 12);
        assert!(blocked.is_some() && blocked != Some(12));
        assert_eq!(spout_column_allowed(&grid, &tops, (25.0, 25.0), |_| false), None);
        let kept_out = vent_columns_allowed(&grid, &tops, spout_at, 2, 10.0, |c| c != 0);
        assert!(!kept_out.contains(&0) && kept_out.contains(&24));
    }

    #[test]
    fn keys_and_bolts_sit_in_the_wall() {
        let c = cube();
        let w = 10.0;
        for (u, v) in key_positions(&c, w, Side::High).into_iter().chain(bolt_positions(&c, w)) {
            let outside_u = u < c.min[0] || u > c.max[0];
            let outside_v = v < c.min[1] || v > c.max[1];
            assert!(outside_u || outside_v, "({u}, {v}) is over the cavity");
            let blk = block(&c, w);
            assert!(u > blk.min[0] && u < blk.max[0] && v > blk.min[1] && v < blk.max[1]);
        }
        // Three keys, so the halves go together one way only.
        assert_eq!(key_positions(&c, w, Side::Low).len(), 3);
        // All four wall centres are offered, and any three are asymmetric.
        let all = key_candidates(&c, w);
        assert_eq!(all.len(), 4);
        assert_eq!(&all[..3], &key_positions(&c, w, Side::High)[..]);
        assert!(all.iter().all(|&(u, v)| (u < c.min[0] || u > c.max[0]) != (v < c.min[1] || v > c.max[1])));
        // The free side has no key.
        assert!(key_positions(&c, w, Side::Low).iter().all(|k| k.0 > c.min[0]));
        assert!(key_positions(&c, w, Side::High).iter().all(|k| k.0 < c.max[0]));
    }

    #[test]
    fn a_thin_wall_is_refused_with_the_thickness_needed() {
        assert!(check_wall(12.0, Some((6.0, 0.2)), Some(3.4)).is_ok());
        let e = check_wall(6.0, Some((6.0, 0.2)), Some(3.4)).unwrap_err();
        assert!(e.contains("9.4 mm"), "{e}");
        assert!(e.contains("keys"), "{e}");
        assert!(check_wall(3.0, None, None).is_ok());
    }
}
