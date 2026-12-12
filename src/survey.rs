//! A grid of columns through the part (or parts), along a frame's w: where each enters and
//! leaves the part. Everything about where to part, pour, vent and eject is read from it.

use crate::mesh::{Columns, Mesh};
use crate::parting;
use crate::plan::{Bounds, Grid, Undercut};

pub struct Survey {
    pub grid: Grid,
    /// Each column's runs of material, lowest first.
    pub runs: Vec<Vec<(f64, f64)>>,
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
        Survey { grid, runs }
    }

    /// How many columns hold material at each height.
    pub fn counts(&self, heights: &[f64]) -> Vec<usize> {
        heights.iter().map(|&h| self.runs.iter().filter(|r| r.iter().any(|&(a, b)| a <= h && h <= b)).count()).collect()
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

    /// The columns where the finished inserts lock on the part, for the cavity this survey's
    /// part is placed in by `place` ((u, v) in the part to (u, v) in the mold) and raised `dw`:
    /// part material above the lowest point of the top insert (it can't lift off), or below the
    /// highest point of the bottom insert. With each, the heights of the mold it traps, in the
    /// part's own place. Slivers as [`Survey::undercuts`] leaves out.
    pub fn locked_by(&self, top: &Mesh, bottom: &Mesh, place: impl Fn(f64, f64) -> (f64, f64), dw: f64, at_least: f64) -> Vec<(Undercut, f64, f64)> {
        let least = (0.01 * self.grid.bounds.size(2)).max(0.3).max(at_least);
        let (top_c, bottom_c) = (Columns::new(top), Columns::new(bottom));
        let mut out = Vec::new();
        for (c, runs) in self.runs.iter().enumerate() {
            if runs.is_empty() {
                continue;
            }
            let (u, v) = self.grid.column(c);
            let (u, v) = place(u, v);
            if let Some(lo) = top_c.runs(u, v).first().map(|r| r.0 - dw)
                && let Some(r) = runs.iter().find(|r| r.0 > lo + least)
            {
                out.push((Undercut { column: c, height: r.0, top: true }, lo, r.0));
            }
            if let Some(hi) = bottom_c.runs(u, v).last().map(|r| r.1 - dw)
                && let Some(r) = runs.iter().rev().find(|r| r.1 < hi - least)
            {
                out.push((Undercut { column: c, height: r.1, top: false }, r.1, hi));
            }
        }
        out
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
