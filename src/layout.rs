//! An injection mold's layout from numbers alone: where several cavities go, the runners that
//! feed them, how much plastic a shot takes and the force to hold the mold shut, and the side
//! actions that free undercuts. No host calls: tested natively.
//!
//! All in the mold's frame (u, v across, w the pull).

use crate::plan::{Bounds, Grid, Undercut};
use std::f64::consts::PI;

/// The cavities' arrangement: one, a pair side by side along u, or two columns of 2, 3 or 4.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub cols: usize,
    pub rows: usize,
    /// Each cavity's offset (u, v) from the part's own place, row by row from -v.
    pub offsets: Vec<(f64, f64)>,
}

impl Layout {
    /// `count` cavities of a part `size` (u, v) across, `gap` apart.
    #[cfg(test)]
    pub fn new(count: usize, size: (f64, f64), gap: f64) -> Result<Layout, String> {
        if ![1, 2, 4, 6, 8].contains(&count) {
            return Err(format!("{count} cavities: choose 1, 2, 4, 6 or 8"));
        }
        Ok(Layout::sized(&vec![size; count], gap))
    }

    /// Cavities of their own sizes (u, v) across, `gap` apart: one, or two columns filled row by
    /// row from -v, each column as wide as its widest cavity and each row as deep as its deepest.
    /// The offsets are each cavity's middle, from the layout's middle.
    pub fn sized(sizes: &[(f64, f64)], gap: f64) -> Layout {
        let n = sizes.len().max(1);
        let cols = if n == 1 { 1 } else { 2 };
        let rows = n.div_ceil(cols);
        let mut widths = vec![0.0f64; cols];
        let mut depths = vec![0.0f64; rows];
        for (k, s) in sizes.iter().enumerate() {
            widths[k % cols] = widths[k % cols].max(s.0);
            depths[k / cols] = depths[k / cols].max(s.1);
        }
        let middles = |sizes: &[f64]| -> Vec<f64> {
            let total: f64 = sizes.iter().sum::<f64>() + gap * (sizes.len() as f64 - 1.0);
            let mut at = -total / 2.0;
            sizes
                .iter()
                .map(|s| {
                    let m = at + s / 2.0;
                    at += s + gap;
                    m
                })
                .collect()
        };
        let (us, vs) = (middles(&widths), middles(&depths));
        let offsets = (0..sizes.len()).map(|k| (us[k % cols], vs[k / cols])).collect();
        Layout { cols, rows, offsets }
    }

    pub fn count(&self) -> usize {
        self.offsets.len()
    }
}

/// A straight run of the feed, from `from` to `to` (u, v) at the parting height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: (f64, f64),
    pub to: (f64, f64),
}

impl Run {
    pub fn length(&self) -> f64 {
        ((self.to.0 - self.from.0).powi(2) + (self.to.1 - self.from.1).powi(2)).sqrt()
    }
}

/// The feed of a mold of several cavities, gated on their -v sides: a main runner along u under
/// each row, a cross runner along v between the two columns joining them, and the sprue on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Feed {
    pub sprue: (f64, f64),
    /// The main and cross runners.
    pub runners: Vec<Run>,
    /// From each main runner up to each cavity's gate: one per cavity, in layout order.
    pub branches: Vec<Run>,
    /// Each cavity's flow length from the sprue to its gate.
    pub flow: Vec<f64>,
}

/// The feed for cavities whose -v gate (its outer end) is at `gates[i]` (u, v), each in a
/// pocket reaching `pocket` below the cavity's -v side (`low[i]` is that side's v).
pub fn feed(layout: &Layout, gates: &[(f64, f64)], low: &[f64], pocket: f64, runner: f64) -> Feed {
    let centre_u = gates.iter().map(|g| g.0).sum::<f64>() / gates.len() as f64;
    let row = |j: usize| (0..gates.len()).filter(move |k| k / layout.cols == j);
    // Each row's main runner, clear below its pockets.
    let mains: Vec<f64> = (0..layout.rows).map(|j| row(j).map(|k| low[k]).fold(f64::INFINITY, f64::min) - pocket - runner / 2.0 - 1.5).collect();
    let mut runners = Vec::new();
    for (j, &v) in mains.iter().enumerate() {
        let (a, b) = row(j).fold((centre_u, centre_u), |(a, b), k| (a.min(gates[k].0), b.max(gates[k].0)));
        if b > a {
            runners.push(Run { from: (a, v), to: (b, v) });
        }
    }
    let sprue = (centre_u, (mains[0] + mains[mains.len() - 1]) / 2.0);
    if mains.len() > 1 {
        runners.push(Run { from: (centre_u, mains[0]), to: (centre_u, mains[mains.len() - 1]) });
    }
    let mut branches = Vec::new();
    let mut flow = Vec::new();
    for (k, g) in gates.iter().enumerate() {
        let v = mains[k / layout.cols];
        let branch = Run { from: (g.0, v), to: *g };
        flow.push((sprue.1 - v).abs() + (sprue.0 - g.0).abs() + branch.length());
        branches.push(branch);
    }
    Feed { sprue, runners, branches, flow }
}

/// A frustum's volume (a tapered sprue).
pub fn frustum(r1: f64, r2: f64, h: f64) -> f64 {
    PI * h / 3.0 * (r1 * r1 + r1 * r2 + r2 * r2)
}

/// A round runner's volume.
pub fn rod(d: f64, length: f64) -> f64 {
    PI * d * d / 4.0 * length
}

/// The plastic in the sprue on through the plate above the inserts (a holder's back, a mold
/// base's top clamp plate), `thick` mm, `d` across, mm³: below the deepest of the press's seats
/// (diameter, depth) cut in that plate, where the nozzle meets it.
pub fn sprue_below_seats_mm3(thick: f64, d: f64, seats: &[(f64, f64)]) -> f64 {
    let deepest = seats.iter().map(|x| x.1).fold(0.0, f64::max);
    rod(d, (thick - deepest).max(0.0))
}

/// The shot and the press it needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub parts_mm3: f64,
    pub feed_mm3: f64,
    pub projected_mm2: f64,
    /// N.
    pub clamp: f64,
}

impl Shot {
    pub fn total_mm3(&self) -> f64 {
        self.parts_mm3 + self.feed_mm3
    }
    /// The force to keep the mold shut against `pressure` MPa (N/mm²) over the projected area.
    pub fn new(parts_mm3: f64, feed_mm3: f64, projected_mm2: f64, pressure: f64) -> Shot {
        Shot { parts_mm3, feed_mm3, projected_mm2, clamp: projected_mm2 * pressure }
    }
}

/// The area a part covers seen along the pull: columns with material on a fine grid.
pub fn projected_area(columns_with_material: usize, grid: &Grid) -> f64 {
    let cell = grid.bounds.size(0) / grid.n as f64 * grid.bounds.size(1) / grid.n as f64;
    columns_with_material as f64 * cell
}

/// A block of mold that holds the part where the inserts can't pull straight off, and how to
/// take it out sideways.
#[derive(Clone, Debug, PartialEq)]
pub struct Trapped {
    /// The mold it is in: the top (cavity) insert or the bottom (core).
    pub top: bool,
    pub bounds: Bounds,
    pub columns: usize,
    /// The mold it traps, mm³ (each column's cell times the heights it traps).
    pub volume: f64,
    /// Which of `locked` it holds.
    pub members: Vec<usize>,
}

/// Less mold than this trapped (mm³) is a sliver, not an undercut: where the parting surface,
/// straight between its rays, dips a fraction of a millimetre past a rim. Real undercuts trap
/// tens to thousands (a 4 mm side hole 23, a snap bead 143).
pub const SLIVER_MM3: f64 = 2.0;

/// A piece of a split smaller than this (mm³) is kernel debris where cut faces meet, not a sliver
/// worth reshaping the parting surface for: it is removed. Real slivers are tenths to units of a
/// cubic millimetre; debris seen in tests is under 0.1.
pub const DEBRIS_MM3: f64 = 0.1;

/// Groups locked columns (with the mold heights each traps, `w0..w1`) into blocks: columns next
/// to each other (diagonals too) in the same insert go together; slivers left out. At most
/// `most`, largest first.
pub fn trapped(grid: &Grid, locked: &[(Undercut, f64, f64)], most: usize) -> Vec<Trapped> {
    let mut seen = vec![false; locked.len()];
    let mut out = Vec::new();
    let cell = (grid.bounds.size(0) / grid.n as f64, grid.bounds.size(1) / grid.n as f64);
    for s in 0..locked.len() {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let mut group = vec![s];
        let mut k = 0;
        while k < group.len() {
            let (a, _, _) = locked[group[k]];
            let (ai, aj) = (a.column / grid.n, a.column % grid.n);
            for t in 0..locked.len() {
                if seen[t] || locked[t].0.top != a.top {
                    continue;
                }
                let (bi, bj) = (locked[t].0.column / grid.n, locked[t].0.column % grid.n);
                if ai.abs_diff(bi) <= 1 && aj.abs_diff(bj) <= 1 {
                    seen[t] = true;
                    group.push(t);
                }
            }
            k += 1;
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for &g in &group {
            let (x, w0, w1) = locked[g];
            let (u, v) = grid.column(x.column);
            min = [min[0].min(u - cell.0 / 2.0), min[1].min(v - cell.1 / 2.0), min[2].min(w0)];
            max = [max[0].max(u + cell.0 / 2.0), max[1].max(v + cell.1 / 2.0), max[2].max(w1)];
        }
        let volume = group.iter().map(|&g| (locked[g].2 - locked[g].1).max(0.0)).sum::<f64>() * cell.0 * cell.1;
        if volume >= SLIVER_MM3 {
            out.push(Trapped { top: locked[s].0.top, bounds: Bounds { min, max }, columns: group.len(), volume, members: group });
        }
    }
    out.sort_by(|a, b| b.columns.cmp(&a.columns));
    out.truncate(most);
    out
}

/// One of the four ways a side action can pull, across the pull: along +u, -u, +v or -v.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// 0 for u, 1 for v.
    pub axis: usize,
    pub sign: f64,
}

impl Way {
    pub const ALL: [Way; 4] = [Way { axis: 0, sign: -1.0 }, Way { axis: 0, sign: 1.0 }, Way { axis: 1, sign: -1.0 }, Way { axis: 1, sign: 1.0 }];
}

/// The ways a side action of cavity `k` may pull without running into another cavity or the
/// feed. One cavity: any way but the gate's side. Several: only out of the layout's outer sides,
/// and never to -v, where the runners are.
pub fn outward(layout: &Layout, k: usize, gate: Way) -> Vec<Way> {
    if layout.count() == 1 {
        return Way::ALL.into_iter().filter(|w| *w != gate).collect();
    }
    let (i, j) = (k % layout.cols, k / layout.cols);
    Way::ALL
        .into_iter()
        .filter(|w| match (w.axis, w.sign > 0.0) {
            (0, false) => i == 0,
            (0, true) => i + 1 == layout.cols,
            (_, true) => j + 1 == layout.rows,
            _ => false,
        })
        .collect()
}

/// Whether a side action's box (u, v from `min` to `max`) comes within `r` of any of `points`
/// (the alignment keys), which it would cut in two.
pub fn hits(min: [f64; 3], max: [f64; 3], points: &[(f64, f64)], r: f64) -> bool {
    points.iter().any(|&(u, v)| u > min[0] - r && u < max[0] + r && v > min[1] - r && v < max[1] + r)
}

/// Whether a side action can pull along `way`: on a line along it, the part's runs (along the
/// line, increasing) from where the block starts (`start`, the block's back face) out: the
/// action is blocked if mold lies before any of the part's material, or between two pieces of
/// it. `runs` are along the axis, increasing; for a negative way they are mirrored here.
pub fn clear(runs: &[(f64, f64)], start: f64, way: Way, tol: f64) -> bool {
    let along: Vec<(f64, f64)> = if way.sign > 0.0 {
        runs.iter().filter(|r| r.1 > start + tol).map(|&(a, b)| (a.max(start), b)).collect()
    } else {
        let mut m: Vec<(f64, f64)> = runs.iter().filter(|r| r.0 < start - tol).map(|&(a, b)| (-b.min(start), -a)).collect();
        m.sort_by(|x, y| x.0.total_cmp(&y.0));
        m
    };
    let from = if way.sign > 0.0 { start } else { -start };
    match along.as_slice() {
        [] => true,
        [only] => only.0 <= from + tol,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sprue_past_the_inserts_is_counted_below_the_seats() {
        // 4.5 mm across, 30 mm long (a holder's back): 477.1 mm³; a 8 mm deep seat leaves 22 mm.
        assert!((sprue_below_seats_mm3(30.0, 4.5, &[]) - 477.129).abs() < 0.01);
        assert!((sprue_below_seats_mm3(30.0, 4.5, &[(40.0, 5.0), (12.0, 8.0)]) - 349.895).abs() < 0.01);
        // A mold base's 15 mm top clamp plate: 238.56 mm³, the hole measured in its plate; with a
        // 10 mm bushing seat, 5 mm of it; a seat as deep as the plate leaves none.
        assert!((sprue_below_seats_mm3(15.0, 4.5, &[]) - 238.565).abs() < 0.01);
        assert!((sprue_below_seats_mm3(15.0, 4.5, &[(12.0, 10.0)]) - 79.522).abs() < 0.01);
        assert_eq!(sprue_below_seats_mm3(15.0, 4.5, &[(12.0, 15.0)]), 0.0);
    }

    #[test]
    fn layouts_are_two_columns_centred_on_the_part() {
        let l = Layout::new(4, (20.0, 10.0), 10.0).unwrap();
        assert_eq!(l.offsets, vec![(-15.0, -10.0), (15.0, -10.0), (-15.0, 10.0), (15.0, 10.0)]);
        assert_eq!(Layout::new(1, (20.0, 10.0), 10.0).unwrap().offsets, vec![(0.0, 0.0)]);
        assert_eq!(Layout::new(6, (1.0, 1.0), 1.0).unwrap().rows, 3);
        assert!(Layout::new(3, (1.0, 1.0), 1.0).is_err());
    }

    #[test]
    fn a_pair_is_fed_from_between_them_evenly() {
        let l = Layout::new(2, (20.0, 10.0), 10.0).unwrap();
        // Gates at the -v side of each, v = -6 (outer end); the cavities' -v sides at -5.
        let f = feed(&l, &[(-15.0, -6.0), (15.0, -6.0)], &[-5.0, -5.0], 2.0, 4.0);
        assert_eq!(f.sprue, (0.0, -5.0 - 2.0 - 2.0 - 1.5));
        assert_eq!(f.runners.len(), 1);
        assert!((f.flow[0] - f.flow[1]).abs() < 1e-9);
        assert!((f.branches[0].length() - 4.5).abs() < 1e-9);
    }

    #[test]
    fn four_cavities_have_a_cross_runner_and_the_far_row_flows_farther() {
        let l = Layout::new(4, (20.0, 10.0), 12.0).unwrap();
        let gates = [(-16.0, -17.0), (16.0, -17.0), (-16.0, 5.0), (16.0, 5.0)];
        let low = [-16.0, -16.0, 6.0, 6.0];
        let f = feed(&l, &gates, &low, 2.0, 4.0);
        assert_eq!(f.runners.len(), 3);
        assert_eq!(f.sprue.0, 0.0);
        // Symmetric about u: each row's two cavities fill alike.
        assert!((f.flow[0] - f.flow[1]).abs() < 1e-9 && (f.flow[2] - f.flow[3]).abs() < 1e-9);
    }

    #[test]
    fn shot_and_clamp_add_up() {
        assert!((frustum(1.0, 1.0, 2.0) - rod(2.0, 2.0)).abs() < 1e-9);
        let s = Shot::new(1000.0, 200.0, 400.0, 30.0);
        assert_eq!(s.total_mm3(), 1200.0);
        assert_eq!(s.clamp, 12_000.0);
        let g = Grid { n: 10, bounds: Bounds { min: [0.0; 3], max: [10.0, 20.0, 1.0] } };
        assert_eq!(projected_area(50, &g), 100.0);
    }

    #[test]
    fn neighbouring_locked_columns_make_one_block_per_insert() {
        let g = Grid { n: 10, bounds: Bounds { min: [0.0; 3], max: [10.0, 10.0, 10.0] } };
        let u = |c: usize, top: bool| Undercut { column: c, height: 0.0, top };
        // 1 mm cells: the blocks trap 4, 2.5 and 2 mm³; column 55 only 0.5, a sliver.
        let locked = vec![(u(11, true), 2.0, 4.0), (u(12, true), 3.0, 5.0), (u(88, true), 1.0, 3.5), (u(13, false), 6.0, 8.0), (u(55, true), 1.0, 1.5)];
        let t = trapped(&g, &locked, 4);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].volume, 4.0);
        assert!(t.iter().all(|x| !x.members.contains(&4)));
        assert_eq!(t[0].columns, 2);
        assert_eq!(t[0].bounds.min, [1.0, 1.0, 2.0]);
        assert_eq!(t[0].bounds.max, [2.0, 3.0, 5.0]);
    }

    #[test]
    fn a_side_action_is_clear_unless_mold_lies_behind_part_along_its_way() {
        let plus = Way { axis: 0, sign: 1.0 };
        let minus = Way { axis: 0, sign: -1.0 };
        // A hole along u from 0 to 5 in a wall from 5 to 8: starting in the hole (at 0) the line
        // meets the wall: blocked out along +u; along -u, nothing: clear.
        assert!(!clear(&[(5.0, 8.0)], 0.0, plus, 1e-6));
        assert!(clear(&[(5.0, 8.0)], 0.0, minus, 1e-6));
        // Starting inside the wall, out along +u: clear.
        assert!(clear(&[(5.0, 8.0)], 6.0, plus, 1e-6));
        // Two walls ahead: blocked.
        assert!(!clear(&[(-4.0, -3.0), (-2.0, -1.0)], 0.0, minus, 1e-6));
    }
    #[test]
    fn side_actions_leave_by_the_outer_sides() {
        let gate = Way { axis: 0, sign: -1.0 };
        let one = Layout::new(1, (10.0, 10.0), 5.0).unwrap();
        assert_eq!(outward(&one, 0, gate).len(), 3);
        assert!(!outward(&one, 0, gate).contains(&gate));
        let four = Layout::new(4, (10.0, 10.0), 5.0).unwrap();
        // Bottom row: only out to the sides; top row: the sides and up.
        assert_eq!(outward(&four, 0, gate), vec![Way { axis: 0, sign: -1.0 }]);
        assert_eq!(outward(&four, 1, gate), vec![Way { axis: 0, sign: 1.0 }]);
        assert_eq!(outward(&four, 3, gate), vec![Way { axis: 0, sign: 1.0 }, Way { axis: 1, sign: 1.0 }]);
        let six = Layout::new(6, (10.0, 10.0), 5.0).unwrap();
        assert_eq!(outward(&six, 2, gate), vec![Way { axis: 0, sign: -1.0 }]);
        assert!(hits([0.0, 0.0, 0.0], [10.0, 4.0, 1.0], &[(12.0, 2.0)], 3.0));
        assert!(!hits([0.0, 0.0, 0.0], [10.0, 4.0, 1.0], &[(12.0, 9.0)], 3.0));
    }
}
