//! The silicone layer without the kernel's offset, for parts the offset refuses (a part made from a
//! mesh, or with curves tighter than the layer).
//!
//! The layer is the part grown by `r` in every direction. It is built from the part's triangles:
//! the part is cut into slabs along w, and for each slab the cells across (u, v) that lie within
//! `r` of the part's material in that slab are found, their outer boundary traced and simplified
//! to a polygon. Each polygon is extruded over its slab, and the slabs, which overlap a little,
//! are joined. The result is a stack of thin steps rather than a smooth skin, but it is never
//! off from `r` by more than a grid cell (about r/8, at least 0.3 mm) and it does not depend on the
//! part's faces being clean.
//!
//! Holes through the part are filled: only the outer boundary of each slab is kept.
//!
//! For a smoother layer, [`smooth_sections`] samples the single star-shaped loop of each slab at
//! equal angles round the part's middle and gives sections for lofts between neighbouring slabs;
//! `silicone_mold::grown_by_outline` joins those two-section lofts into the layer.

use crate::mesh::{Columns, Mesh};
use crate::plan::Bounds;
use std::collections::HashMap;

/// One slab of the grown part: from `w0` to `w1`, its outer outlines (u, v), counter-clockwise.
#[derive(Clone, Debug)]
pub struct Slab {
    pub w0: f64,
    pub w1: f64,
    pub loops: Vec<Vec<(f64, f64)>>,
}

/// The cell size across (u, v) for the outline grid.
pub fn cell(bounds: &Bounds, r: f64) -> f64 {
    let size = bounds.size(0).max(bounds.size(1));
    (size / 100.0).max(r / 8.0).max(0.3)
}

/// The farthest the grown outline reaches across (u, v) beyond the part's bounds: the sampling
/// reach plus the cell edge.
pub fn extent(bounds: &Bounds, r: f64) -> f64 {
    let c = cell(bounds, r);
    r + 1.2 * c + c
}

/// The grown part in `count` slabs from `r` below the part to `r` above it. `mesh` is in the frame's
/// (u, v, w) coordinates.
pub fn slabs(mesh: &Mesh, bounds: &Bounds, r: f64, count: usize) -> Vec<Slab> {
    // The part is sampled at cell centres, up to a cell inside its surface, and a cell's edge is half
    // a cell from its centre: the reach allows for it, so the layer comes out within a cell of `r`.
    let c = cell(bounds, r);
    let reach = r + 1.2 * c;
    let (u0, v0) = (bounds.min[0] - reach - c, bounds.min[1] - reach - c);
    let nx = ((bounds.size(0) + 2.0 * (reach + c)) / c).ceil() as usize + 1;
    let ny = ((bounds.size(1) + 2.0 * (reach + c)) / c).ceil() as usize + 1;
    let columns = Columns::new(mesh);
    let runs: Vec<Vec<(f64, f64)>> = (0..nx * ny).map(|k| columns.runs(u0 + ((k / ny) as f64 + 0.5) * c, v0 + ((k % ny) as f64 + 0.5) * c)).collect();
    let steps = (reach / c).floor() as i64;
    let mut near: Vec<(i64, i64, f64)> = Vec::new();
    for di in -steps..=steps {
        for dj in -steps..=steps {
            let d2 = ((di * di + dj * dj) as f64) * c * c;
            if d2 <= reach * reach {
                near.push((di, dj, (reach * reach - d2).sqrt()));
            }
        }
    }
    let (w_lo, w_hi) = (bounds.min[2] - r, bounds.max[2] + r);
    let dz = (w_hi - w_lo) / count.max(1) as f64;
    let any_material = runs.iter().any(|r| !r.is_empty());
    (0..count)
        .map(|k| {
            let (z0, z1) = (w_lo + k as f64 * dz, w_lo + (k + 1) as f64 * dz);
            let mut occupied = vec![false; nx * ny];
            if any_material {
                for i in 0..nx as i64 {
                    for j in 0..ny as i64 {
                        occupied[i as usize * ny + j as usize] = near.iter().any(|&(di, dj, h)| {
                            let (a, b) = (i + di, j + dj);
                            a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny && runs[a as usize * ny + b as usize].iter().any(|&(lo, hi)| lo <= z1 + h && hi >= z0 - h)
                        });
                    }
                }
            }
            Slab { w0: z0, w1: z1, loops: trace(&occupied, nx, ny, (u0, v0), c) }
        })
        .collect()
}

/// Smooth sections for a lofted layer: the slabs must each have one loop, star-shaped around the
/// part's middle, and every loop is sampled at the same `samples` angles round that middle. Gives
/// (w, loop) from the bottom of the layer to its top: a cap at each end and one section at the
/// middle of each slab. `None` when the slabs cannot be matched point for point (several loops in
/// a slab, or a loop a ray from the middle meets more than once), so the caller keeps the steps.
pub fn smooth_sections(slabs: &[Slab], bounds: &Bounds, samples: usize) -> Option<Vec<(f64, Vec<(f64, f64)>)>> {
    if slabs.len() < 3 || samples < 8 || slabs.iter().any(|s| s.loops.len() != 1) {
        return None;
    }
    let centre = (bounds.mid(0), bounds.mid(1));
    let mut loops: Vec<Vec<(f64, f64)>> = Vec::with_capacity(slabs.len());
    for s in slabs {
        let mut poly = s.loops[0].clone();
        if signed_area(&poly) < 0.0 {
            poly.reverse();
        }
        loops.push(resample_star(&poly, centre, samples)?);
    }
    let mut out: Vec<(f64, Vec<(f64, f64)>)> = Vec::with_capacity(slabs.len() + 2);
    out.push((slabs[0].w0, loops[0].clone()));
    for (k, s) in slabs.iter().enumerate() {
        out.push(((s.w0 + s.w1) / 2.0, loops[k].clone()));
    }
    out.push((slabs[slabs.len() - 1].w1, loops[loops.len() - 1].clone()));
    Some(out)
}

fn signed_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum::<f64>() / 2.0
}

fn cross2(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

/// Samples a simple polygon star-shaped around `centre` at `samples` equal angles, starting from +u.
/// A ray that misses the boundary, or meets it at two different distances, gives `None`.
fn resample_star(poly: &[(f64, f64)], centre: (f64, f64), samples: usize) -> Option<Vec<(f64, f64)>> {
    let n = poly.len();
    if n < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(samples);
    for j in 0..samples {
        let angle = 2.0 * std::f64::consts::PI * j as f64 / samples as f64;
        let dir = (angle.cos(), angle.sin());
        let mut hits: Vec<f64> = Vec::new();
        for k in 0..n {
            let a = (poly[k].0 - centre.0, poly[k].1 - centre.1);
            let b = (poly[(k + 1) % n].0 - centre.0, poly[(k + 1) % n].1 - centre.1);
            let e = (b.0 - a.0, b.1 - a.1);
            let den = cross2(dir, e);
            if den.abs() < 1e-12 {
                continue;
            }
            let t = cross2(a, e) / den;
            let u = cross2(a, dir) / den;
            let edge = -1e-9..=1.0 + 1e-9;
            if t > 1e-9 && edge.contains(&u) {
                hits.push(t);
            }
        }
        hits.sort_by(f64::total_cmp);
        hits.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
        if hits.len() != 1 {
            return None;
        }
        let r = hits[0];
        out.push((centre.0 + r * dir.0, centre.1 + r * dir.1));
    }
    Some(out)
}

type Vertex = (i64, i64);

/// The outer boundaries of the occupied cells, simplified.
pub(crate) fn trace(occupied: &[bool], nx: usize, ny: usize, origin: (f64, f64), c: f64) -> Vec<Vec<(f64, f64)>> {
    let at = |i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < nx && (j as usize) < ny && occupied[i as usize * ny + j as usize];
    // Each occupied cell's edge against an empty cell, directed so the cell is on its left.
    let mut edges: Vec<(Vertex, Vertex)> = Vec::new();
    for i in 0..nx as i64 {
        for j in 0..ny as i64 {
            if !at(i, j) {
                continue;
            }
            if !at(i, j - 1) {
                edges.push(((i, j), (i + 1, j)));
            }
            if !at(i + 1, j) {
                edges.push(((i + 1, j), (i + 1, j + 1)));
            }
            if !at(i, j + 1) {
                edges.push(((i + 1, j + 1), (i, j + 1)));
            }
            if !at(i - 1, j) {
                edges.push(((i, j + 1), (i, j)));
            }
        }
    }
    let mut leaving: HashMap<Vertex, Vec<usize>> = HashMap::new();
    for (k, e) in edges.iter().enumerate() {
        leaving.entry(e.0).or_default().push(k);
    }
    let mut used = vec![false; edges.len()];
    let mut out = Vec::new();
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        let mut ring: Vec<Vertex> = Vec::new();
        let mut k = s;
        let closed = loop {
            used[k] = true;
            ring.push(edges[k].0);
            let end = edges[k].1;
            if end == edges[s].0 {
                break true;
            }
            match leaving.get(&end).and_then(|v| v.iter().copied().find(|&n| !used[n])) {
                Some(n) => k = n,
                None => break false,
            }
        };
        // Counter-clockwise rings are outlines; clockwise ones are holes, which are filled.
        if closed && ring.len() >= 4 && area(&ring) > 0.0 {
            let pts = simplify(&ring, 0.3);
            if pts.len() >= 3 {
                out.push(pts.iter().map(|&(x, y)| (origin.0 + x as f64 * c, origin.1 + y as f64 * c)).collect());
            }
        }
    }
    out
}

/// The area, positive counter-clockwise.
fn area(ring: &[Vertex]) -> f64 {
    let n = ring.len();
    (0..n).map(|k| (ring[k].0 * ring[(k + 1) % n].1 - ring[(k + 1) % n].0 * ring[k].1) as f64).sum::<f64>() / 2.0
}

/// A closed ring with the points on straight runs dropped and then the ones within `tol` cells of
/// the line between their neighbours (Douglas-Peucker), kept as they are on the grid.
fn simplify(ring: &[Vertex], tol: f64) -> Vec<Vertex> {
    let n = ring.len();
    let mut corners: Vec<Vertex> = Vec::new();
    for k in 0..n {
        let (a, b, c) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
        if (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) != 0 {
            corners.push(b);
        }
    }
    let m = corners.len();
    if m <= 4 {
        return corners;
    }
    // Split at the point farthest from the first, so each half is an open chain.
    let far = (1..m).max_by_key(|&k| (corners[k].0 - corners[0].0).pow(2) + (corners[k].1 - corners[0].1).pow(2)).unwrap_or(1);
    let mut keep = vec![false; m];
    keep[0] = true;
    keep[far] = true;
    dp(&corners, 0, far, tol, &mut keep);
    let mut wrapped: Vec<Vertex> = corners[far..].to_vec();
    wrapped.extend_from_slice(&corners[..1]);
    let mut keep2 = vec![false; wrapped.len()];
    keep2[0] = true;
    let last = wrapped.len() - 1;
    keep2[last] = true;
    dp(&wrapped, 0, last, tol, &mut keep2);
    let mut out: Vec<Vertex> = (0..=far).filter(|&k| keep[k]).map(|k| corners[k]).collect();
    out.extend((1..last).filter(|&k| keep2[k]).map(|k| wrapped[k]));
    out
}

fn dp(p: &[Vertex], a: usize, b: usize, tol: f64, keep: &mut [bool]) {
    if b <= a + 1 {
        return;
    }
    let (ax, ay, bx, by) = (p[a].0 as f64, p[a].1 as f64, p[b].0 as f64, p[b].1 as f64);
    let len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt().max(1e-9);
    let (mut worst, mut at) = (0.0f64, a);
    for (k, q) in p.iter().enumerate().take(b).skip(a + 1) {
        let d = ((bx - ax) * (ay - q.1 as f64) - (ax - q.0 as f64) * (by - ay)).abs() / len;
        if d > worst {
            (worst, at) = (d, k);
        }
    }
    if worst > tol {
        keep[at] = true;
        dp(p, a, at, tol, keep);
        dp(p, at, b, tol, keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    fn polygon_area(l: &[(f64, f64)]) -> f64 {
        let n = l.len();
        (0..n).map(|k| l[k].0 * l[(k + 1) % n].1 - l[(k + 1) % n].0 * l[k].1).sum::<f64>() / 2.0
    }

    #[test]
    fn a_box_grows_to_a_rounded_box_within_a_cell_of_the_layer() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 10.0, 6.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 10.0, 6.0] };
        let r = 3.0;
        let s = slabs(&mesh, &bounds, r, 6);
        assert_eq!(s.len(), 6);
        assert!((s[0].w0 + 3.0).abs() < 1e-9 && (s[5].w1 - 9.0).abs() < 1e-9);
        // A slab level with the middle of the box: the box's footprint grown by r, corners rounded
        // (26 x 16 less 4 corners of (1 - pi/4) r^2 = 7.7), and on the safe side by under a cell.
        let mid = &s[2];
        assert_eq!(mid.loops.len(), 1);
        let a = polygon_area(&mid.loops[0]);
        assert!(a > 26.0 * 16.0 - 7.7 - 25.0 && a < 26.0 * 16.0 + 50.0, "area {a}");
        let (lo, hi) = mid.loops[0].iter().fold((f64::INFINITY, f64::NEG_INFINITY), |acc, p| (acc.0.min(p.0), acc.1.max(p.0)));
        // Within about a cell (0.375 mm here) of the layer, on either side.
        assert!((-3.0 - 1.2..=-3.0 + 0.4).contains(&lo) && (23.0 - 0.4..23.0 + 1.2).contains(&hi), "u from {lo} to {hi}");
        // The declared extent contains the traced outline.
        let e = extent(&bounds, r);
        assert!(lo >= -e - 1e-9 && hi <= 20.0 + e + 1e-9, "u from {lo} to {hi} outside extent {e}");
        // The slab below the box (inside the layer's reach) is smaller than the middle ones, and
        // the one at the very bottom still exists.
        let bottom = polygon_area(&s[0].loops[0]);
        assert!(bottom < a && bottom > 0.0);
    }

    #[test]
    fn a_hole_through_the_part_is_filled() {
        // A frame: four boxes round a 4 x 4 hole.
        let m = Mesh::merged(&[
            cuboid([0.0, 0.0, 0.0], [12.0, 4.0, 4.0]),
            cuboid([0.0, 8.0, 0.0], [12.0, 12.0, 4.0]),
            cuboid([0.0, 4.0, 0.0], [4.0, 8.0, 4.0]),
            cuboid([8.0, 4.0, 0.0], [12.0, 8.0, 4.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [12.0, 12.0, 4.0] };
        let s = slabs(&m, &bounds, 3.0, 3);
        assert_eq!(s[1].loops.len(), 1);
    }

    #[test]
    fn two_parts_apart_make_two_outlines() {
        let m = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [5.0, 5.0, 5.0]), cuboid([40.0, 0.0, 0.0], [45.0, 5.0, 5.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [45.0, 5.0, 5.0] };
        let s = slabs(&m, &bounds, 3.0, 3);
        assert_eq!(s[1].loops.len(), 2);
        // Two loops in a slab cannot be lofted point for point: no smooth sections.
        assert!(smooth_sections(&s, &bounds, 32).is_none());
    }

    #[test]
    fn a_box_gives_smooth_sections_from_bottom_to_top_at_equal_angles() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 10.0, 6.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 10.0, 6.0] };
        let s = slabs(&mesh, &bounds, 3.0, 6);
        let sec = smooth_sections(&s, &bounds, 32).unwrap();
        assert_eq!(sec.len(), s.len() + 2);
        assert!((sec[0].0 - s[0].w0).abs() < 1e-12 && (sec[sec.len() - 1].0 - s[5].w1).abs() < 1e-12);
        for (_, loop_) in &sec {
            assert_eq!(loop_.len(), 32);
            // Counter-clockwise around the middle, every point outside the part's footprint.
            assert!(signed_area(loop_) > 0.0);
            let c = (bounds.mid(0), bounds.mid(1));
            for &(x, y) in loop_ {
                assert!((x - c.0).hypot(y - c.1) > 2.5);
            }
        }
    }

    #[test]
    fn a_loop_not_star_shaped_around_the_middle_has_no_smooth_sections() {
        // A C-shaped loop: a ray from the middle through the opening meets it twice.
        let loop_ = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 2.0), (2.0, 2.0), (2.0, 8.0), (10.0, 8.0), (10.0, 10.0), (0.0, 10.0)];
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 9.0] };
        let s: Vec<Slab> = (0..5).map(|k| Slab { w0: k as f64, w1: k as f64 + 1.0, loops: vec![loop_.clone()] }).collect();
        assert!(smooth_sections(&s, &bounds, 24).is_none());
    }
}
