//! A grid of columns through the part (or parts), along a frame's w: where each enters and
//! leaves the part. Everything about where to part, pour, vent and eject is read from it.

use crate::mesh::{Columns, Mesh};
use crate::parting;
use crate::plan::{self, Bounds, Grid, LEVEL, Parting, Undercut};

pub struct Survey {
    pub grid: Grid,
    /// Each column's runs of material, lowest first.
    pub runs: Vec<Vec<(f64, f64)>>,
    /// The heights of the part's level faces (square to w), lowest first.
    pub levels: Vec<f64>,
}

impl Survey {
    /// `local` is the mesh in the frame's coordinates; `bounds` its box there.
    pub fn new(local: &Mesh, bounds: Bounds, n: usize) -> Survey {
        let grid = Grid { n, bounds };
        let columns = Columns::new(local);
        let runs = (0..grid.columns())
            .map(|c| {
                let (u, v) = grid.column(c);
                columns.runs(u, v)
            })
            .collect();
        Survey { grid, runs, levels: levels(local) }
    }

    /// The heights to look for the widest section at: the middles of `m` slices. A thin plate can lie
    /// between two of those, so when the part is wider at one of its own level faces, or [`LEVEL`]
    /// above or below one, than in every slice, those heights are looked at too.
    pub fn heights(&self, m: usize) -> Vec<f64> {
        let bounds = &self.grid.bounds;
        let mut heights = plan::sample_heights(bounds, m);
        let faces: Vec<f64> = self
            .levels
            .iter()
            .flat_map(|&z| [z - LEVEL, z, z + LEVEL])
            .filter(|h| (bounds.min[2]..=bounds.max[2]).contains(h))
            .collect();
        let most = |heights: &[f64]| self.counts(heights).into_iter().max().unwrap_or(0);
        if most(&faces) > most(&heights) {
            heights.extend(faces);
            heights.sort_by(f64::total_cmp);
        }
        heights
    }

    /// The part's widest height, looked for in `m` slices and at its level faces
    /// ([`Survey::heights`], [`plan::parting_height`]); at a level face itself when it is within
    /// [`LEVEL`] of one, so that no split runs a hair beside a face.
    pub fn widest(&self, m: usize) -> f64 {
        let bounds = &self.grid.bounds;
        let heights = self.heights(m);
        let h = plan::parting_height(Parting::Widest, bounds, &heights, &self.counts(&heights), |h| self.base_under(h), |h| self.top_over(h)).unwrap_or(bounds.mid(2));
        let nearest = self.levels.iter().copied().min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs()));
        nearest.filter(|z| (z - h).abs() <= 1.01 * LEVEL).unwrap_or(h)
    }

    /// How many columns hold material at each height.
    pub fn counts(&self, heights: &[f64]) -> Vec<usize> {
        heights.iter().map(|&h| self.runs.iter().filter(|r| r.iter().any(|&(a, b)| a <= h && h <= b)).count()).collect()
    }

    /// The highest of the bottoms of the runs of material that reach height `h` (`h` itself when
    /// none do): where all of the part standing at `h` has started.
    pub fn base_under(&self, h: f64) -> f64 {
        self.runs.iter().flatten().filter(|&&(a, b)| a <= h && h <= b).map(|r| r.0).reduce(f64::max).map_or(h, |a| a.min(h))
    }

    /// The lowest of the tops of the runs of material that reach height `h` (`h` itself when none
    /// do): where all of the part standing at `h` has not yet ended.
    pub fn top_over(&self, h: f64) -> f64 {
        self.runs.iter().flatten().filter(|&&(a, b)| a <= h && h <= b).map(|r| r.1).reduce(f64::min).map_or(h, |b| b.max(h))
    }

    /// Each column's highest point of material.
    pub fn tops(&self) -> Vec<Option<f64>> {
        self.runs.iter().map(|r| r.last().map(|x| x.1)).collect()
    }

    /// The columns where a half can't pull straight off, against a parting height per column.
    /// Slivers thinner than 0.3 mm (or 1% of the part's height) are left out: on a surface that
    /// follows the outline they are where it is read between rays, not real undercuts.
    pub fn undercuts(&self, height: impl Fn(f64, f64) -> f64) -> Vec<Undercut> {
        let tol = 1e-3 * self.grid.bounds.size(2).max(1.0);
        let least = (0.01 * self.grid.bounds.size(2)).max(0.3);
        let mut out = Vec::new();
        for (c, runs) in self.runs.iter().enumerate() {
            let (u, v) = self.grid.column(c);
            let h = height(u, v);
            let (top, bottom) = parting::undercut(runs, h, tol);
            let (top, bottom) = (top > least, bottom > least);
            if top {
                out.push(Undercut { column: c, height: h, top: true });
            }
            if bottom {
                out.push(Undercut { column: c, height: h, top: false });
            }
        }
        out
    }

    /// The mold a column's undercut traps against a parting at `h` (`top`: the top insert's, under
    /// part material above it; else the bottom's, over part material below it): the first gap
    /// between the parting (or the part straddling it) and the part material locking it.
    pub fn gap(runs: &[(f64, f64)], h: f64, top: bool) -> (f64, f64) {
        if top {
            let mut floor = h;
            for r in runs.iter().filter(|r| r.1 > h) {
                if r.0 > floor + 1e-9 {
                    return (floor, r.0);
                }
                floor = floor.max(r.1);
            }
        } else {
            let mut ceiling = h;
            for r in runs.iter().rev().filter(|r| r.0 < h) {
                if r.1 < ceiling - 1e-9 {
                    return (r.1, ceiling);
                }
                ceiling = ceiling.min(r.0);
            }
        }
        (h, h)
    }

    /// How many columns of an `n` by `n` grid over the part hold material: its area seen along
    /// the pull, with [`crate::layout::projected_area`].
    pub fn covered(local: &Mesh, bounds: Bounds, n: usize) -> (usize, Grid) {
        let grid = Grid { n, bounds };
        let columns = Columns::new(local);
        let count = (0..grid.columns())
            .filter(|&c| {
                let (u, v) = grid.column(c);
                !columns.runs(u, v).is_empty()
            })
            .count();
        (count, grid)
    }
}

/// Cells of [`look`] along the part's longer side.
const FINE: usize = 200;

/// How closely [`look`] looks: mold trapped less deep than `least` (mm, along the pull), or in a strip
/// fewer than `cells` cells wide, is taken for rounding.
#[derive(Clone, Copy, Debug)]
pub struct Closeness {
    least: f64,
    cells: usize,
}

/// Against a flat parting: only the mesh's own facets, beside a round face's widest line, are in the way.
pub const FLAT: Closeness = Closeness { least: 0.05, cells: 2 };
/// Against a parting that follows the outline, known on its rays and read between them: on a tilted
/// 16 mm rod 43 mm long that leaves strips up to about 0.5 mm wide beside the rim, where the halves
/// themselves share next to nothing.
pub const FOLLOWING: Closeness = Closeness { least: 0.3, cells: 5 };

/// What a close look at a mold's cavity found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// A half can't pull straight off.
    pub holds: bool,
    /// A hook narrower than this (mm) may be missed.
    pub sees: f64,
}

/// Whether a half of the mold can't pull straight off the cavity `local`, looked at closely: columns
/// a 200th of the part apart. [`Survey::undercuts`] is coarser on purpose (it decides on side actions)
/// and passes over, say, a slab 0.6 mm deep under a whole 100 mm part. `within` is the box to look in,
/// `height` the parting at (u, v).
pub fn look(local: &Mesh, within: &Bounds, height: impl Fn(f64, f64) -> f64, close: Closeness) -> Look {
    let cell = (within.size(0).max(within.size(1)) / FINE as f64).max(1e-6);
    let n = [0, 1].map(|a| ((within.size(a) / cell).round() as usize).max(1));
    let size = [0, 1].map(|a| within.size(a) / n[a] as f64);
    // A part thinner than the strip asked for is looked at over its whole thickness.
    let cells = close.cells.min(n[0]).min(n[1]);
    let mut found = Look { holds: false, sees: (cells + 1) as f64 * cell };
    let columns = Columns::new(local);
    // The side of the largest square of trapped cells that ends at each cell of the row before, for
    // the top and for the bottom half.
    let mut row = vec![[0usize; 2]; n[1]];
    for i in 0..n[0] {
        let u = within.min[0] + (i as f64 + 0.5) * size[0];
        let mut now = vec![[0usize; 2]; n[1]];
        for j in 0..n[1] {
            let v = within.min[1] + (j as f64 + 0.5) * size[1];
            let (top, bottom) = parting::undercut(&columns.runs(u, v), height(u, v), 1e-3);
            for (k, depth) in [top, bottom].into_iter().enumerate() {
                if depth >= close.least {
                    now[j][k] = 1 + if j > 0 { now[j - 1][k].min(row[j][k]).min(row[j - 1][k]) } else { 0 };
                }
            }
            if now[j].iter().any(|&side| side >= cells) {
                found.holds = true;
                return found;
            }
        }
        row = now;
    }
    found
}

/// The heights of a mesh's level faces, lowest first, each once. A triangle is level when its corners
/// are within a tenth of [`LEVEL`] of one height.
fn levels(local: &Mesh) -> Vec<f64> {
    let mut out: Vec<f64> = local
        .triangles
        .iter()
        .filter_map(|t| {
            let w = t.map(|i| local.points[i][2]);
            let (lo, hi) = (w[0].min(w[1]).min(w[2]), w[0].max(w[1]).max(w[2]));
            (hi - lo <= 0.1 * LEVEL).then_some((lo + hi) / 2.0)
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup_by(|b, a| *b - *a <= 0.1 * LEVEL);
    out
}

/// `count` of the places `at` spread as far apart as they go (each the farthest from those already
/// taken, starting with the farthest from `centre`); fewer when no more are left at least `apart`
/// from the others. Their numbers in `at`.
pub fn spread(at: &[(f64, f64)], count: usize, centre: (f64, f64), apart: f64) -> Vec<usize> {
    let mut taken: Vec<usize> = Vec::new();
    while taken.len() < count {
        let near = |c: usize| taken.iter().map(|&t| between(at[t], at[c])).fold(f64::INFINITY, f64::min);
        let score = |c: usize| if taken.is_empty() { between(at[c], centre) } else { near(c) };
        let next = (0..at.len()).filter(|c| !taken.contains(c) && near(*c) >= apart).max_by(|&a, &b| score(a).total_cmp(&score(b)).then(b.cmp(&a)));
        match next {
            Some(c) => taken.push(c),
            None => break,
        }
    }
    taken
}

/// How far apart the nearest two of the places are (infinite with fewer than two).
pub fn nearest_two(at: &[(f64, f64)]) -> f64 {
    at.iter().enumerate().flat_map(|(i, &a)| at[..i].iter().map(move |&b| between(a, b))).fold(f64::INFINITY, f64::min)
}

fn between(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    #[test]
    fn a_box_is_full_everywhere_and_has_no_undercuts_parted_on_its_walls() {
        let m = cuboid([0.0, 0.0, 0.0], [10.0, 10.0, 6.0]);
        let s = Survey::new(&m, Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 6.0] }, 4);
        assert_eq!(s.counts(&[1.0, 5.0, 7.0]), vec![16, 16, 0]);
        assert!(s.tops().iter().all(|t| *t == Some(6.0)));
        assert!(s.undercuts(|_, _| 3.0).is_empty());
    }

    #[test]
    fn an_overhang_is_an_undercut_on_a_flat_parting_but_not_one_that_steps() {
        // An upside-down L: a post with a ledge out to +u at the top.
        let m = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [4.0, 4.0, 10.0]), cuboid([4.0, 0.0, 8.0], [12.0, 4.0, 10.0])]);
        let s = Survey::new(&m, Bounds { min: [0.0, 0.0, 0.0], max: [12.0, 4.0, 10.0] }, 6);
        // Parted at the bottom: the ledge, with mold under it, locks the top half.
        assert!(s.undercuts(|_, _| 0.0).iter().any(|x| x.top));
        // Parted under the ledge where it is and at the bottom elsewhere: free.
        assert!(s.undercuts(|u, _| if u > 4.0 { 8.0 } else { 0.0 }).is_empty());
    }

    /// A 30 x 30 mm post from 0 to 221 with a 100 x 100 x 2 mm plate round it from `z`, in four
    /// pieces beside the post.
    fn plate_on_a_post(z: f64) -> Survey {
        let piece = |a: [f64; 2], b: [f64; 2]| cuboid([a[0], a[1], z], [b[0], b[1], z + 2.0]);
        let m = Mesh::merged(&[
            cuboid([35.0, 35.0, 0.0], [65.0, 65.0, 221.0]),
            piece([0.0, 0.0], [35.0, 100.0]),
            piece([65.0, 0.0], [100.0, 100.0]),
            piece([35.0, 0.0], [65.0, 35.0]),
            piece([35.0, 65.0], [65.0, 100.0]),
        ]);
        let (min, max) = m.bounds();
        Survey::new(&m, Bounds { min, max }, 32)
    }

    #[test]
    fn a_thin_wide_plate_between_two_slices_is_the_widest() {
        // At the base or the top, its own outer face.
        let base = plate_on_a_post(0.0);
        assert_eq!(base.levels, vec![0.0, 2.0, 221.0]);
        assert_eq!(base.widest(48), 0.0);
        assert!(base.undercuts(|_, _| 0.0).is_empty() && !base.undercuts(|_, _| 110.5).is_empty());
        assert_eq!(plate_on_a_post(219.0).widest(48), 221.0);
        // Round the post, the plate's middle when no slice meets it: also near the part's own, 110.5.
        for z in [50.0, 109.0, 110.0] {
            assert!((plate_on_a_post(z).widest(48) - (z + 1.0)).abs() < 1e-9, "{z}");
        }
        // Wherever it is, a height in the plate.
        for k in 0..=219 {
            let (s, z) = (plate_on_a_post(k as f64), k as f64);
            let h = s.widest(48);
            assert!((z..=z + 2.0).contains(&h), "{z}: {h}");
            assert!(s.undercuts(|_, _| h).is_empty());
        }
    }

    #[test]
    fn level_faces_are_looked_at_only_where_they_are_wider_than_every_slice() {
        let m = cuboid([0.0; 3], [10.0, 10.0, 6.0]);
        let s = Survey::new(&m, Bounds { min: [0.0; 3], max: [10.0, 10.0, 6.0] }, 8);
        assert_eq!(s.heights(4), vec![0.75, 2.25, 3.75, 5.25]);
        assert_eq!(s.widest(4), 3.0);
        // Two steps that meet at 4: all of both is there, and only there.
        let m = Mesh::merged(&[cuboid([0.0; 3], [10.0, 10.0, 4.0]), cuboid([5.0, 0.0, 4.0], [15.0, 10.0, 20.0])]);
        let s = Survey::new(&m, Bounds { min: [0.0; 3], max: [15.0, 10.0, 20.0] }, 32);
        assert_eq!(s.widest(48), 4.0);
        assert!(s.undercuts(|_, _| 4.0).is_empty());
    }

    #[test]
    fn a_close_look_sees_a_shallow_slab_the_survey_passes_over() {
        // A 100 mm tower on a mark 0.6 mm high, parted at the mark's underside: the top half has a
        // 0.6 mm slab under the whole tower. The survey leaves out what is under 1 % of the height.
        let m = Mesh::merged(&[cuboid([0.0, 0.0, 0.6], [60.0, 60.0, 100.6]), cuboid([24.0, 28.0, 0.0], [36.0, 32.0, 0.6])]);
        let b = || Bounds { min: [0.0; 3], max: [60.0, 60.0, 100.6] };
        assert!(Survey::new(&m, b(), 32).undercuts(|_, _| 0.0).is_empty());
        assert!(look(&m, &b(), |_, _| 0.0, FLAT).holds);
        // Free with the parting at the tower's own base.
        assert!(!look(&m, &b(), |_, _| 0.6, FLAT).holds);
    }

    #[test]
    fn a_close_look_finds_a_small_hook_either_way_up_and_only_where_it_is_asked_to() {
        // A 1 mm ledge near the top of a 50 mm post, and one near its foot.
        let hook = |z: f64| Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 20.0]), cuboid([50.0, 20.0, z], [51.0, 30.0, z + 2.0])]);
        let b = Bounds { min: [0.0; 3], max: [51.0, 50.0, 20.0] };
        assert!(look(&hook(15.0), &b, |_, _| 0.0, FLAT).holds);
        assert!(look(&hook(3.0), &b, |_, _| 20.0, FLAT).holds);
        assert!(!look(&hook(15.0), &b, |_, _| 16.0, FLAT).holds);
        // A parting that steps up to the ledge frees it.
        assert!(!look(&hook(15.0), &b, |u, _| if u > 50.0 { 15.0 } else { 0.0 }, FLAT).holds);
        // Against a parting that follows the outline a narrow strip may be its rounding; the look says how
        // wide a hook it is sure to see.
        let slight = Mesh::merged(&[cuboid([0.0; 3], [50.3, 50.0, 20.0]), cuboid([50.3, 20.0, 15.0], [51.0, 30.0, 17.0])]);
        let rough = look(&slight, &b, |_, _| 0.0, FOLLOWING);
        assert!(!rough.holds && rough.sees > 1.0 && rough.sees < 1.6, "{rough:?}");
        assert!(look(&slight, &b, |_, _| 0.0, FLAT).holds);
        let wide = Mesh::merged(&[cuboid([0.0; 3], [49.0, 50.0, 20.0]), cuboid([49.0, 20.0, 15.0], [51.0, 30.0, 17.0])]);
        assert!(look(&wide, &b, |_, _| 0.0, FOLLOWING).holds);
        assert!(look(&hook(15.0), &b, |_, _| 0.0, FLAT).sees < 0.8);
        // Another part's undercut is not this one's.
        let post = Bounds { min: [0.0; 3], max: [49.0, 50.0, 20.0] };
        assert!(!look(&hook(15.0), &post, |_, _| 0.0, FLAT).holds);
    }

    #[test]
    fn a_round_part_split_through_its_axis_is_free_whatever_its_facets() {
        // A rod along u, 20 mm across, turned a little so that no corner lies on the parting. From 32
        // facets on they stand off the round by under 0.05 mm, as a small part's mesh does.
        for facets in 32..90usize {
            let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
            for k in 0..facets {
                let a = (k as f64 + 0.37) / facets as f64 * std::f64::consts::TAU;
                let (v, w) = (10.0 * a.cos(), 10.0 * a.sin());
                m.points.extend([[0.0, v, w], [50.0, v, w]]);
            }
            m.points.extend([[0.0; 3], [50.0, 0.0, 0.0]]);
            for k in 0..facets {
                let (p, q) = (2 * k, 2 * ((k + 1) % facets));
                m.triangles.extend([[p, p + 1, q], [q, p + 1, q + 1], [2 * facets, p, q], [2 * facets + 1, q + 1, p + 1]]);
            }
            let b = Bounds { min: [0.0, -10.0, -10.0], max: [50.0, 10.0, 10.0] };
            assert!(!look(&m, &b, |_, _| 0.0, FLAT).holds, "{facets}");
            assert!(look(&m, &b, |_, _| 3.0, FLAT).holds, "{facets}");
        }
    }

    /// A rod 16 mm across and 40 mm long, tilted (the test part `tube` is one at 20 degrees).
    fn tilted_rod(degrees: f64) -> (Mesh, Bounds) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let facets = 64;
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        let mut add = |along: f64, v: f64, w: f64| m.points.push([along * cos - w * sin, v, along * sin + w * cos]);
        for k in 0..facets {
            let (w, v) = (k as f64 / facets as f64 * std::f64::consts::TAU).sin_cos();
            add(-20.0, 8.0 * v, 8.0 * w);
            add(20.0, 8.0 * v, 8.0 * w);
        }
        add(-20.0, 0.0, 0.0);
        add(20.0, 0.0, 0.0);
        for k in 0..facets {
            let (p, q) = (2 * k, 2 * ((k + 1) % facets));
            m.triangles.extend([[p, p + 1, q], [q, p + 1, q + 1], [2 * facets, p, q], [2 * facets + 1, q + 1, p + 1]]);
        }
        let (min, max) = m.bounds();
        (m, Bounds { min, max })
    }

    #[test]
    fn a_parting_read_between_its_rays_does_not_hold_and_a_flat_one_through_a_tilted_rod_does() {
        let (m, b) = tilted_rod(20.0);
        for rays in [24, 28, 32, 36] {
            let line = parting::Outline::follow(&m, rays, 8, parting::Walls::Middle).unwrap();
            assert!(!look(&m, &b, |u, v| line.height_at(u, v), FOLLOWING).holds, "{rays}");
        }
        assert!(look(&m, &b, |_, _| 0.0, FLAT).holds && look(&m, &b, |_, _| 0.0, FOLLOWING).holds);
    }

    #[test]
    fn spread_takes_far_apart_columns() {
        let grid = Grid { n: 5, bounds: Bounds { min: [0.0, 0.0, 0.0], max: [50.0, 50.0, 1.0] } };
        let all: Vec<(f64, f64)> = (0..25).map(|c| grid.column(c)).collect();
        let picks = spread(&all, 4, (25.0, 25.0), 5.0);
        let mut corners = picks.clone();
        corners.sort();
        assert_eq!(corners, vec![0, 4, 20, 24]);
        // Never nearer than asked: after the corners and the middle, the next would be 20 mm off.
        assert_eq!(spread(&all, 9, (25.0, 25.0), 25.0).len(), 5);
        assert_eq!(nearest_two(&picks.iter().map(|&c| all[c]).collect::<Vec<_>>()), 40.0);
        assert_eq!(nearest_two(&all[..1]), f64::INFINITY);
    }

    #[test]
    fn the_trapped_gap_is_under_the_overhang_only() {
        // A wall with a hole: material 0-4 and 8-12, parted at 0.2: the top insert fills 4-8.
        assert_eq!(Survey::gap(&[(0.0, 4.0), (8.0, 12.0)], 0.2, true), (4.0, 8.0));
        // Material floating just above the parting: the sliver under it.
        assert_eq!(Survey::gap(&[(0.5, 6.0)], 0.2, true), (0.2, 0.5));
        // Below: a hook under the parting.
        assert_eq!(Survey::gap(&[(-6.0, -4.0), (-1.0, 3.0)], 1.0, false), (-4.0, -1.0));
    }
}
