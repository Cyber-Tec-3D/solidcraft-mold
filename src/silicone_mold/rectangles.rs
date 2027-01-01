//! The rectangular footprint without a backing insert: the silicone added over each flat supported
//! face's bounding rectangle, what is under it, and the mold it may cut loose.

use super::choices::SupportFootprint;
use super::options::Options;
use super::outlines::outline_prism;
use super::planes::{FacePlane, dot, inside_outline, poly_area, slab_bounds_span};
use super::{BoxAndShells, CHANGES_LAYER, Calls, LEAST_WALL, RunCuts, SupportGeom, maybe, support_insert_footprint, support_layer, sure};
use crate::craft::plugin::types::PluginError;
use crate::invalid;
use crate::layout;
use crate::mesh::{Columns, Mesh};

/// Whether the run adds silicone over the bounding rectangles of its flat supported faces: the
/// rectangular footprint with no backing insert, and more silicone over the faces.
pub(super) fn adds_rectangles(o: &Options) -> bool {
    !o.support_insert && o.support_footprint == SupportFootprint::Plate && o.support_offset > CHANGES_LAYER
}

/// Host calls the rectangles take, on every layer method: a prism (sketch, line, finish, extrude,
/// history) and a combine (with a join if it splits) for each flat face, and the looks at a mold in
/// one piece and at the doors. The other looks for loose mold measure pieces that are measured anyway.
pub(super) fn rectangle_calls(o: &Options, cuts: &RunCuts) -> Calls {
    if !adds_rectangles(o) {
        return sure(0);
    }
    let flat = cuts.support_geom.iter().filter(|g| g.is_flat()).count();
    (sure(6) + maybe(1)) * flat + maybe(1 + usize::from(cuts.doors.is_some_and(|(places, _)| places > 0)))
}

/// The bounding rectangle of a flat supported face, as a loop in the face's plane.
fn support_rectangle(g: &SupportGeom) -> Vec<(f64, f64)> {
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    vec![(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])]
}

/// The least distance from a flat supported face's rectangle, `t` thick, to the outside of the mold
/// block, and the side (axis, sign) it is on. `open` is a side with no wall to keep: the exposed
/// face, where the block ends the silicone anyway.
pub(super) fn rectangle_wall(g: &SupportGeom, fp: &FacePlane, t: f64, wmin: [f64; 3], wmax: [f64; 3], open: Option<(usize, f64)>) -> (f64, (usize, f64)) {
    let mut least = (f64::INFINITY, (0, 1.0));
    for (u, v) in support_rectangle(g) {
        for w in [0.0, t] {
            let p = fp.along(fp.at(u, v), w);
            for i in 0..3 {
                for (sign, gap) in [(-1.0, p[i] - wmin[i]), (1.0, wmax[i] - p[i])] {
                    if open != Some((i, sign)) && gap < least.0 {
                        least = (gap, (i, sign));
                    }
                }
            }
        }
    }
    least
}

/// What is under a flat supported face's rectangle.
#[derive(Debug, Default, PartialEq)]
pub(super) struct UnderRectangle {
    /// Rigid mold reaches under the rectangle: the part drops away there by more than the layer.
    pub(super) overhangs: bool,
    /// Some of that mold is thinner than the least wall: how thick it is downwards, or infinite where
    /// it is an upright blade.
    pub(super) thin: Option<f64>,
    /// Another flat supported face lies under the rectangle, near enough for it to thicken the layer
    /// there.
    pub(super) covers: Option<usize>,
}

/// Whether a flat supported face is its own bounding rectangle, so that nothing is added beside it.
fn fills_rectangle(g: &SupportGeom) -> bool {
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    let face = g.outline.iter().map(|l| poly_area(l).abs()).enumerate().fold(0.0, |a, (i, x)| if i == 0 { x } else { a - x });
    (hi[0] - lo[0]) * (hi[1] - lo[1]) - face < 1.0
}

/// A grid over a rectangle and a margin round it.
struct RectangleGrid {
    lo: [f64; 2],
    cell: [f64; 2],
    /// Cells along each side of the rectangle, and in the margin at each end.
    n: [usize; 2],
    pad: [usize; 2],
}

impl RectangleGrid {
    /// Cells of about `step` over the rectangle, and at least `margin` round it.
    fn new(lo: [f64; 2], hi: [f64; 2], step: f64, margin: f64) -> Self {
        let size = [hi[0] - lo[0], hi[1] - lo[1]];
        let n = size.map(|s| (s / step).ceil().max(1.0) as usize);
        let cell = [size[0] / n[0] as f64, size[1] / n[1] as f64];
        RectangleGrid { lo, cell, n, pad: cell.map(|c| (margin / c).ceil() as usize + 1) }
    }
    fn across(&self, a: usize) -> usize {
        self.n[a] + 2 * self.pad[a]
    }
    fn len(&self) -> usize {
        self.across(0) * self.across(1)
    }
    fn split(&self, k: usize) -> [usize; 2] {
        [k / self.across(1), k % self.across(1)]
    }
    /// The middle of a cell, in the face's plane.
    fn place(&self, k: usize) -> (f64, f64) {
        let ij = self.split(k);
        let [u, v] = [0, 1].map(|a| self.lo[a] + (ij[a] as f64 + 0.5 - self.pad[a] as f64) * self.cell[a]);
        (u, v)
    }
    /// Whether a cell is in the rectangle itself, not its margin.
    fn within(&self, k: usize) -> bool {
        let ij = self.split(k);
        (0..2).all(|a| ij[a] >= self.pad[a] && ij[a] < self.pad[a] + self.n[a])
    }
    /// The up to four cells beside one.
    fn beside(&self, k: usize) -> impl Iterator<Item = usize> {
        let ([i, j], [ni, nj]) = (self.split(k), [self.across(0), self.across(1)]);
        [(i > 0).then(|| k - nj), (i + 1 < ni).then(|| k + nj), (j > 0).then(|| k - 1), (j + 1 < nj).then(|| k + 1)].into_iter().flatten()
    }
    /// Calls `visit` with every cell whose middle is within `radius` of cell `k`'s, and the square of
    /// that distance.
    fn disc(&self, k: usize, radius: f64, mut visit: impl FnMut(usize, f64)) {
        let (ij, wide) = (self.split(k), self.across(1));
        let d = self.cell.map(|c| (radius / c) as usize);
        for i in ij[0].saturating_sub(d[0])..(ij[0] + d[0] + 1).min(self.across(0)) {
            let x = i.abs_diff(ij[0]) as f64 * self.cell[0];
            for j in ij[1].saturating_sub(d[1])..(ij[1] + d[1] + 1).min(wide) {
                let y = j.abs_diff(ij[1]) as f64 * self.cell[1];
                let q = x * x + y * y;
                if q <= radius * radius {
                    visit(i * wide + j, q);
                }
            }
        }
    }
    /// The cells within `radius` of a marked one. Only cells at the edge of a marked patch are looked
    /// round: from any other, the way out passes nearer to one of those.
    fn near(&self, marked: &[bool], radius: f64) -> Vec<bool> {
        let mut out = marked.to_vec();
        for k in (0..marked.len()).filter(|&k| marked[k] && self.beside(k).any(|b| !marked[b])) {
            self.disc(k, radius, |b, _| out[b] = true);
        }
        out
    }
}

/// Looks at what is under the rectangle of flat supported face `k`, before any edit: a map, over the
/// rectangle and the layer's width round it, of how high the silicone on the part reaches. The map is
/// coarse, to stay well inside the plugin's fuel whatever the part, and takes the layer for an exact
/// offset, so what it says of the mold is for a note, not a refusal.
pub(super) fn under_rectangle(geoms: &[SupportGeom], k: usize, mesh: &Mesh, silicone: f64, support: f64) -> UnderRectangle {
    let mut found = UnderRectangle::default();
    let g = &geoms[k];
    let Some(fp) = g.fp.as_ref() else { return found };
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    let reach = silicone.max(support);
    // At most some 125 by 125 cells, each looking at most 13 cells round it.
    let step = (silicone / 10.0).max(reach / 12.0).max(size[0].max(size[1]) / 96.0);
    // A sliver has no room for any mold.
    if fills_rectangle(g) || size[0].min(size[1]) < step {
        return found;
    }
    let points = mesh
        .points
        .iter()
        .map(|p| {
            let d = [0, 1, 2].map(|i| p[i] - mesh.shift[i] - fp.c[i]);
            [dot(d, fp.e1), dot(d, fp.e2), dot(d, fp.n)]
        })
        .collect();
    let flat = Mesh { points, triangles: mesh.triangles.clone(), shift: [0.0; 3] };
    let columns = Columns::new(&flat);
    let grid = RectangleGrid::new(lo, hi, step, reach);
    // The part's top in each cell, no higher than the face, and the thickness of the layer over it.
    // Material that starts above the face hangs over the rectangle, not under it.
    let tops: Vec<Option<(f64, f64)>> = (0..grid.len())
        .map(|c| {
            let (u, v) = grid.place(c);
            let runs = columns.runs(u, v);
            let top = runs.iter().rfind(|r| r.0 < 0.01)?.1.min(0.0);
            if top > -CHANGES_LAYER {
                return Some((top, silicone));
            }
            let p = fp.along(fp.at(u, v), top);
            let other = geoms.iter().enumerate().position(|(m, h)| {
                m != k
                    && h.fp.as_ref().is_some_and(|hp| {
                        let d = [0, 1, 2].map(|a| p[a] - hp.c[a]);
                        dot(d, hp.n).abs() < 0.05 && dot(hp.n, fp.n) > 0.1 && inside_outline(&h.outline, dot(d, hp.e1), dot(d, hp.e2))
                    })
            });
            // Its own layer reaching the rectangle's underside counts: the two then make one.
            if grid.within(c) && top > -support - 0.01 {
                found.covers = found.covers.or(other);
            }
            Some((top, if other.is_some() { support } else { silicone }))
        })
        .collect();
    // How far the mold goes down from the face's plane before it meets the layer, in each cell. On a
    // level patch only the cells at its edge reach past it.
    let mut depth = vec![f64::INFINITY; grid.len()];
    for c in 0..grid.len() {
        let Some((top, layer)) = tops[c] else { continue };
        if grid.beside(c).all(|b| tops[b].is_some_and(|(z, l)| (z - top).abs() < 1e-6 && l == layer)) {
            depth[c] = depth[c].min(-top - layer);
        } else {
            grid.disc(c, layer, |b, q| depth[b] = depth[b].min(-top - (layer * layer - q).sqrt()));
        }
    }
    let mold: Vec<bool> = depth.iter().map(|&d| d > 0.01).collect();
    let under: Vec<usize> = (0..grid.len()).filter(|&c| mold[c] && grid.within(c)).collect();
    // The tip of a corner just past the layer holds nothing.
    found.overhangs = under.len() as f64 * grid.cell[0] * grid.cell[1] > 1.0;
    // Mold thick enough every way: as deep, and as wide, as the least wall. Edges and corners taper
    // off beside it; mold further from any is a fin or a blade.
    let shallow: Vec<bool> = (0..grid.len()).map(|c| !mold[c] || (grid.within(c) && depth[c] < LEAST_WALL - 0.01)).collect();
    let middle: Vec<bool> = grid.near(&shallow, LEAST_WALL / 2.0).iter().map(|x| !x).collect();
    let sound = grid.near(&grid.near(&middle, LEAST_WALL / 2.0), LEAST_WALL + step);
    found.thin = under.iter().filter(|&&c| !sound[c]).map(|&c| if shallow[c] { depth[c] } else { f64::INFINITY }).reduce(f64::min);
    found
}

/// Looks for mold that a rectangle cut loose, in the pieces of the finished mold: whether it is depends
/// on the partings, the exposed side and the other rectangles together.
pub(super) struct LooseCheck<'a> {
    pub(super) support_geom: &'a [SupportGeom],
    pub(super) support: f64,
    /// The mold block, its exposed side, and whether a floor closes that.
    pub(super) wmin: [f64; 3],
    pub(super) wmax: [f64; 3],
    pub(super) exposed: Option<(usize, f64)>,
    pub(super) floor: bool,
    /// Whether the mold was in one piece before the rectangles. Otherwise its shells tell nothing.
    pub(super) whole: bool,
}

impl LooseCheck<'_> {
    /// Whether a piece reaches the outside of the block, where the rest of the mold is or a hand can
    /// hold it. The exposed side is open: only a floor there holds anything.
    fn reaches_outside(&self, lo: &[f64; 3], hi: &[f64; 3]) -> bool {
        (0..3).any(|i| {
            [(-1.0, self.wmin[i] - lo[i]), (1.0, hi[i] - self.wmax[i])].into_iter().any(|(sign, past)| if self.exposed == Some((i, sign)) { self.floor && past > 0.05 } else { past > -0.05 })
        })
    }
    /// Whether a piece lies at a rectangle, looked at both square to the world and in the face's plane.
    fn at_rectangle(&self, lo: &[f64; 3], hi: &[f64; 3]) -> bool {
        self.support_geom.iter().filter(|g| !fills_rectangle(g)).any(|g| {
            let Some(fp) = g.fp.as_ref() else { return false };
            let (_, a, b) = support_insert_footprint(g, SupportFootprint::Plate);
            let (rlo, rhi) = slab_bounds_span(fp, a[0], b[0], a[1], b[1], 0.0, self.support);
            let (mut plo, mut phi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for k in 0..8 {
                let d = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] } - fp.c[i]);
                for (i, e) in [fp.e1, fp.e2, fp.n].iter().enumerate() {
                    plo[i] = plo[i].min(dot(d, *e));
                    phi[i] = phi[i].max(dot(d, *e));
                }
            }
            let (flo, fhi) = ([a[0], a[1], 0.0], [b[0], b[1], self.support]);
            (0..3).all(|i| lo[i] < rhi[i] + 0.1 && hi[i] > rlo[i] - 0.1 && plo[i] < fhi[i] + 0.1 && phi[i] > flo[i] - 0.1)
        })
    }
    /// Refuses the run when one of the `pieces` is loose: a body at a rectangle that does not reach the
    /// outside, or a lump inside a body, which gives it a second shell.
    pub(super) fn refuse(&self, pieces: &[BoxAndShells]) -> Result<(), PluginError> {
        let loose = pieces.iter().any(|BoxAndShells { lo, hi, shells, .. }| {
            let speck = (0..3).map(|i| hi[i] - lo[i]).product::<f64>() < layout::DEBRIS_MM3;
            !speck && (self.whole && shells.is_some_and(|n| n > 1) || !self.reaches_outside(lo, hi) && self.at_rectangle(lo, hi))
        });
        if loose {
            return Err(invalid(
                "support_footprint",
                "with a rectangle round a supported face, a piece of the mold comes loose, where nothing holds it for the pour: set Reinforcement footprint to Tight, or try another parting or Exposed face",
            ));
        }
        Ok(())
    }
}

/// The extra silicone of the rectangular footprint without a backing insert: a prism over each flat
/// supported face's bounding rectangle, from the face out to the support layer, which `combine`
/// joins to the grown layer or cuts from the mold. It only ever adds silicone,
/// so the layer over anything that rises inside the rectangle never gets thinner. Where `combine` gives `false`, as
/// SolidCraft refuses, it stops and gives that prism's bodies, which are left.
pub(super) fn support_rectangles(o: &Options, support_geom: &[SupportGeom], mut combine: impl FnMut(&[String]) -> Result<bool, PluginError>) -> Result<Option<Vec<String>>, PluginError> {
    for (k, g) in support_geom.iter().enumerate() {
        let Some(fp) = g.fp.as_ref() else { continue };
        let prism = outline_prism(fp, &[support_rectangle(g)], 0.0, support_layer(o), &format!("Support rectangle {}", k + 1))?;
        if !combine(&prism)? {
            return Ok(Some(prism));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A flat face at z = 0 looking up, `outline` its loop, on a part whose mesh is `mesh`.
    fn face_up(outline: Vec<(f64, f64)>) -> (SupportGeom, FacePlane) {
        let fp = FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        (SupportGeom { fp: Some(fp), lo: [0.0; 2], hi: [40.0; 2], area: 1600.0, outline: vec![outline], flatten: Vec::new() }, fp)
    }

    /// The triangles of a box.
    fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
        let points = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] })).collect();
        let triangles = vec![
            [0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4],
            [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5],
        ];
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn l_outline() -> Vec<(f64, f64)> {
        vec![(0.0, 0.0), (40.0, 0.0), (40.0, 15.0), (15.0, 15.0), (15.0, 40.0), (0.0, 40.0)]
    }

    #[test]
    fn a_rectangle_keeps_its_distance_to_the_outside_of_the_mold() {
        let (g, fp) = face_up(l_outline());
        let (lo, hi) = ([-14.0, -14.0, -34.0], [54.0, 54.0, 14.0]);
        // 6 mm of silicone under a block that ends 14 mm up: 8 mm of wall, on that side.
        let (wall, side) = rectangle_wall(&g, &fp, 6.0, lo, hi, None);
        assert!((wall - 8.0).abs() < 1e-9 && side == (2, 1.0));
        // A block flush with the face's edge leaves none, unless that side is the exposed one.
        let flush = [0.0, -14.0, -34.0];
        assert_eq!(rectangle_wall(&g, &fp, 6.0, flush, hi, None), (0.0, (0, -1.0)));
        assert!((rectangle_wall(&g, &fp, 6.0, flush, hi, Some((0, -1.0))).0 - 8.0).abs() < 1e-9);
        // The face's own plane counts as well as the silicone's.
        assert!((rectangle_wall(&g, &fp, 6.0, [-14.0, -14.0, -2.0], hi, None).0 - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_rectangle_overhangs_only_where_the_part_drops_away_by_more_than_the_layer() {
        let l = [face_up(l_outline()).0];
        let arms = [box_mesh([0.0, 0.0, -20.0], [40.0, 15.0, 0.0]), box_mesh([0.0, 15.0, -20.0], [15.0, 40.0, 0.0])];
        let on = |z: f64| Mesh::merged(&[arms[0].clone(), arms[1].clone(), box_mesh([15.0, 15.0, -20.0], [40.0, 40.0, z])]);
        let look = |mesh: &Mesh| under_rectangle(&l, 0, mesh, 4.0, 6.0);
        let overhangs = UnderRectangle { overhangs: true, ..Default::default() };
        // The L alone, or with a floor 7.5 mm down in its corner: mold under a 4 mm layer's edge.
        assert_eq!(look(&Mesh::merged(&arms)), overhangs);
        assert_eq!(look(&on(-7.5)), overhangs);
        // Less than 3 mm of it is a fin, however thin.
        for (z, thick) in [(-6.5, 2.5), (-4.3, 0.3), (-4.04, 0.04)] {
            assert!((look(&on(z)).thin.unwrap() - thick).abs() < 1e-6, "{z}");
        }
        // A floor 4 mm down: the layer on it reaches the rectangle.
        assert_eq!(look(&on(-4.0)), UnderRectangle::default());
        // A face that is its own rectangle has nothing beside it.
        let whole = [face_up(vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)]).0];
        assert_eq!(under_rectangle(&whole, 0, &box_mesh([0.0, 0.0, -20.0], [40.0, 40.0, 0.0]), 4.0, 6.0), UnderRectangle::default());
    }

    #[test]
    fn the_finished_mold_tells_a_loose_piece() {
        let whole = face_up(vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)]).0;
        let l = [face_up(l_outline()).0];
        let check = LooseCheck { support_geom: &l, support: 6.0, wmin: [-14.0, -14.0, -34.0], wmax: [54.0, 54.0, 16.0], exposed: None, floor: false, whole: true };
        let piece = |lo, hi, shells| BoxAndShells { lo, hi, mm3: 0.0, shells: Some(shells) };
        let half = |shells: u64| piece([-14.0, -14.0, -10.0], [54.0, 54.0, 16.0], shells);
        assert!(check.refuse(&[half(1), half(1)]).is_ok());
        assert!(check.refuse(&[half(1), half(2)]).is_err());
        // Lumps the mold had already are not the rectangle's.
        assert!(LooseCheck { whole: false, ..check }.refuse(&[half(2)]).is_ok());
        // A further piece is loose at a rectangle, unless it is a speck or reaches the outside.
        let plug = |hi: f64, z: f64| [piece([20.0, 20.0, z - 8.0], [hi, 30.0, z], 1)];
        assert!(check.refuse(&plug(30.0, 0.0)).is_err());
        assert!(check.refuse(&plug(30.0, -5.0)).is_ok());
        assert!(check.refuse(&plug(20.001, 0.0)).is_ok());
        assert!(check.refuse(&plug(54.0, 0.0)).is_ok());
        // The exposed side holds nothing without a floor.
        let open = |floor: bool| LooseCheck { exposed: Some((0, 1.0)), floor, ..check };
        assert!(open(false).refuse(&plug(54.0, 0.0)).is_err());
        assert!(open(true).refuse(&plug(54.0, 0.0)).is_err());
        assert!(open(true).refuse(&plug(59.0, 0.0)).is_ok());
        // A face that is its own rectangle adds nothing to cut with.
        assert!(LooseCheck { support_geom: &[whole], ..check }.refuse(&plug(30.0, 0.0)).is_ok());
        // Nor is a piece beside a tilted rectangle at it, though their boxes meet.
        let (mut g, mut fp) = face_up(l_outline());
        let s = std::f64::consts::FRAC_1_SQRT_2;
        (fp.n, fp.e1) = ([-s, 0.0, s], [s, 0.0, s]);
        g.fp = Some(fp);
        let tilted = LooseCheck { support_geom: &[g], wmin: [-50.0; 3], wmax: [80.0; 3], ..check };
        assert!(tilted.refuse(&[piece([18.0, 10.0, 0.0], [26.0, 20.0, 6.0], 1)]).is_ok());
        assert!(tilted.refuse(&[piece([12.0, 10.0, 6.0], [20.0, 20.0, 14.0], 1)]).is_err());
    }

    #[test]
    fn a_rectangle_tells_a_thin_blade_of_mold() {
        // Two 15 mm bars level with the face, a slot between them right across, 20 mm deep.
        let look = |slot: f64| {
            let mut g = face_up(vec![(0.0, 0.0), (15.0, 0.0), (15.0, 60.0), (0.0, 60.0)]).0;
            // One U-shaped face: the bars joined at one end.
            g.outline = vec![vec![(0.0, 0.0), (30.0 + slot, 0.0), (30.0 + slot, 60.0), (15.0 + slot, 60.0), (15.0 + slot, 10.0), (15.0, 10.0), (15.0, 60.0), (0.0, 60.0)]];
            let mesh = Mesh::merged(&[
                box_mesh([0.0, 0.0, -30.0], [15.0, 60.0, 0.0]),
                box_mesh([15.0 + slot, 0.0, -30.0], [30.0 + slot, 60.0, 0.0]),
                box_mesh([15.0, 0.0, -30.0], [15.0 + slot, 10.0, 0.0]),
                box_mesh([15.0, 10.0, -30.0], [15.0 + slot, 60.0, -20.0]),
            ]);
            under_rectangle(&[g], 0, &mesh, 4.0, 6.0)
        };
        assert_eq!(look(10.0).thin, Some(f64::INFINITY));
        assert_eq!(look(12.0), UnderRectangle { overhangs: true, ..Default::default() });
        assert_eq!(look(7.5), UnderRectangle::default());
    }

    #[test]
    fn a_rectangle_looks_under_itself_only() {
        // A bridge over the L's corner, clear of the face: the mold under it is still there.
        let l = [face_up(l_outline()).0];
        let mesh = Mesh::merged(&[box_mesh([0.0, 0.0, -20.0], [40.0, 15.0, 0.0]), box_mesh([0.0, 15.0, -20.0], [15.0, 40.0, 0.0]), box_mesh([15.0, 15.0, 5.0], [40.0, 40.0, 8.0])]);
        assert!(under_rectangle(&l, 0, &mesh, 4.0, 6.0).overhangs);
    }

    #[test]
    fn a_rectangle_knows_the_other_supported_faces_under_it() {
        let arms = [box_mesh([0.0, 0.0, -20.0], [40.0, 15.0, 0.0]), box_mesh([0.0, 15.0, -20.0], [15.0, 40.0, 0.0])];
        let look = |z: f64| {
            let mesh = Mesh::merged(&[arms[0].clone(), arms[1].clone(), box_mesh([15.0, 15.0, -20.0], [40.0, 40.0, z])]);
            let (mut floor, mut fp) = face_up(vec![(15.0, 15.0), (40.0, 15.0), (40.0, 40.0), (15.0, 40.0)]);
            fp.c[2] = z;
            floor.fp = Some(fp);
            under_rectangle(&[face_up(l_outline()).0, floor], 0, &mesh, 4.0, 6.0)
        };
        // A picked floor near enough to be thickened, level with the face, and out of reach: its own
        // 6 mm layer (not 4) then leaves a fin, or enough mold.
        assert_eq!(look(-3.0).covers, Some(1));
        assert_eq!(look(-6.0).covers, Some(1));
        assert_eq!(look(0.0), UnderRectangle::default());
        assert!(look(-6.3).covers.is_none() && (look(-6.3).thin.unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(look(-9.5), UnderRectangle { overhangs: true, ..Default::default() });
    }

    #[test]
    fn rectangular_without_an_insert_refuses_any_thinning() {
        let read = |offset: f64, insert: bool| Options::read(&json!({"support_faces": [0], "support_insert": insert, "support_offset": offset, "support_footprint": "plate"}));
        assert!(read(-0.01, false).is_err());
        assert!(read(0.0, false).is_ok_and(|o| !adds_rectangles(&o)));
        assert!(read(2.0, false).is_ok_and(|o| adds_rectangles(&o)));
        // With an insert, the footprint is the insert's.
        assert!(read(-0.01, true).is_ok());
        assert!(read(2.0, true).is_ok_and(|o| !adds_rectangles(&o)));
    }
}
