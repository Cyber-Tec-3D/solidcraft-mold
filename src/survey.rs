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

    /// Each column's lowest point of material.
    pub fn bottoms(&self) -> Vec<Option<f64>> {
        self.runs.iter().map(|r| r.first().map(|x| x.0)).collect()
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

    /// Whether every column within `radius` of column `c` holds material: room for an ejector
    /// pin or a gate there.
    pub fn solid_around(&self, c: usize, radius: f64) -> bool {
        let (u, v) = self.grid.column(c);
        (0..self.runs.len()).all(|d| {
            let (a, b) = self.grid.column(d);
            ((a - u).powi(2) + (b - v).powi(2)).sqrt() > radius || !self.runs[d].is_empty()
        })
    }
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

/// `count` columns spread as far apart as they go (each the farthest from those already taken,
/// starting with the farthest from `centre`), from those `allowed`.
pub fn spread(grid: &Grid, allowed: &[usize], count: usize, centre: (f64, f64)) -> Vec<usize> {
    let d = |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let mut taken: Vec<usize> = Vec::new();
    while taken.len() < count {
        let next = allowed
            .iter()
            .copied()
            .filter(|c| !taken.contains(c))
            .max_by(|&a, &b| {
                let score = |c: usize| {
                    if taken.is_empty() {
                        d(grid.column(c), centre)
                    } else {
                        taken.iter().map(|&t| d(grid.column(t), grid.column(c))).fold(f64::INFINITY, f64::min)
                    }
                };
                score(a).total_cmp(&score(b)).then(b.cmp(&a))
            });
        match next {
            Some(c) => taken.push(c),
            None => break,
        }
    }
    taken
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
        assert!(s.solid_around(5, 3.0));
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
    fn spread_takes_far_apart_columns() {
        let grid = Grid { n: 5, bounds: Bounds { min: [0.0, 0.0, 0.0], max: [50.0, 50.0, 1.0] } };
        let all: Vec<usize> = (0..25).collect();
        let picks = spread(&grid, &all, 4, (25.0, 25.0));
        let mut corners = picks.clone();
        corners.sort();
        assert_eq!(corners, vec![0, 4, 20, 24]);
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
