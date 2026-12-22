//! Keeps the flat support contact plane off the silicone round what rises from a supported face.
//!
//! The stacked-outline layer over a flat supported face is trimmed and filled to one plane. Part
//! geometry rising above the face (a boss, a wall) and its silicone collar must be left alone, so
//! the face's footprint loses everything within the layer's thickness of that geometry, seen
//! square to the face. All of it is worked out in the face's (u, v), with no host calls.

use crate::mesh::Mesh;
use std::collections::BTreeMap;

type Point = (f64, f64);
type Triangle = [Point; 3];
type Loops = Vec<Vec<Point>>;

/// Added to the protected distance, so simplifying and welding the edge never brings it short.
const MARGIN: f64 = 0.06;
/// Edges shorter than this are welded away, within the margin.
const SHORT: f64 = 0.04;
/// The closest a corner of the masked footprint may come to an edge it is not part of: nearer,
/// and the sketch would have loops that touch. Under `SHORT`, so a short edge is not one.
const CLEAR: f64 = 0.02;
/// How much wider the protected area is made at each try to get clear.
const WIDER: f64 = 0.15;
const TRIES: usize = 8;
/// Outer loops under this area (mm²) are not worth flattening.
const LEAST_AREA: f64 = 1.0;
/// More loops than this (a face studded with pins) would cost more of the run's host calls, two a
/// loop, than the flat face is worth.
const MOST_LOOPS: usize = 8;

/// What of the mesh rises more than `tol` above the plane through `c` with normal `n`, as
/// triangles in the plane's (u, v) from `c`.
pub fn above(mesh: &Mesh, c: [f64; 3], n: [f64; 3], e1: [f64; 3], e2: [f64; 3], tol: f64) -> Vec<Triangle> {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut out = Vec::new();
    for t in &mesh.triangles {
        let ps = t.map(|i| [0, 1, 2].map(|k| mesh.points[i][k] - mesh.shift[k] - c[k]));
        let h = ps.map(|p| dot(p, n));
        // The part of the triangle past the plane at `tol`.
        let mut cut: Vec<Point> = Vec::with_capacity(4);
        for a in 0..3 {
            let b = (a + 1) % 3;
            if h[a] > tol {
                cut.push((dot(ps[a], e1), dot(ps[a], e2)));
            }
            if (h[a] > tol) != (h[b] > tol) {
                let f = (tol - h[a]) / (h[b] - h[a]);
                let q = [0, 1, 2].map(|k| ps[a][k] + f * (ps[b][k] - ps[a][k]));
                cut.push((dot(q, e1), dot(q, e2)));
            }
        }
        for k in 1..cut.len().saturating_sub(1) {
            out.push([cut[0], cut[k], cut[k + 1]]);
        }
    }
    out
}

/// The footprint (outer loops and holes) less everything within `r` of the raised triangles. The
/// footprint comes back exactly as given when nothing raised reaches it, and empty when there is
/// nothing left of it to flatten, or what is left can't be drawn cleanly in `MOST_LOOPS`.
pub fn mask(footprint: &[Vec<Point>], raised: &[Triangle], r: f64) -> Loops {
    if footprint.is_empty() || raised.is_empty() {
        return footprint.to_vec();
    }
    let subject = oriented(footprint);
    let near = bounds(footprint.iter().flatten());
    let span = (near.1.0 - near.0.0).max(near.1.1 - near.0.1);
    // Fine against the layer, coarser on a big face, but never so coarse for a huge one that the
    // grid does not fit in memory.
    let cell = (r / 16.0).max(0.2).max(span / 240.0).min(r / 4.0).max(span / 1000.0);
    // Distances taken straight between samples can cut a rounded corner short by this much.
    let level = r + MARGIN + cell * cell / (8.0 * r);
    for attempt in 0..TRIES {
        let mut keep = oriented(&within(raised, near, level + attempt as f64 * WIDER, cell));
        // A hair off, so a corner lying exactly on a footprint edge (a wall ending flush with the
        // face) falls on one side of it.
        for p in keep.iter_mut().flatten() {
            *p = (p.0 + 7.3e-5, p.1 + 11.9e-5);
        }
        if apart(&subject, &keep) {
            return footprint.to_vec();
        }
        if keep.len() > MOST_LOOPS {
            return Vec::new();
        }
        let Some(left) = subtract(&subject, &keep) else { continue };
        let mut left: Loops = left.iter().map(|l| welded(l)).filter(|l| l.len() >= 3).collect();
        if pinched(&left, &subject) {
            continue;
        }
        left.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        let specks: Loops = left.iter().filter(|l| area(l) > 0.0 && area(l) < LEAST_AREA).cloned().collect();
        left.retain(|l| !specks.iter().any(|s| s == l || inside(std::slice::from_ref(s), l[0])));
        return if left.len() > MOST_LOOPS { Vec::new() } else { left };
    }
    // No clean outline at any width: flatten nothing rather than risk the neighbour.
    Vec::new()
}

fn bounds<'a>(points: impl Iterator<Item = &'a Point>) -> (Point, Point) {
    points.fold(((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY)), |(a, b), &p| {
        ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1)))
    })
}

fn edges(l: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    (0..l.len()).map(|k| (l[k], l[(k + 1) % l.len()]))
}

/// Whether p is inside the loops, by the even-odd rule a sketch's profiles use.
fn inside(loops: &[Vec<Point>], p: Point) -> bool {
    let mut odd = false;
    for l in loops {
        for (a, b) in edges(l) {
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                odd = !odd;
            }
        }
    }
    odd
}

/// The loops with outer ones counter-clockwise and holes clockwise, by how deep they are nested.
fn oriented(loops: &[Vec<Point>]) -> Loops {
    loops
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let depth = loops.iter().enumerate().filter(|(j, o)| *j != i && inside(std::slice::from_ref(*o), l[0])).count();
            let mut l = l.clone();
            if (area(&l) > 0.0) != (depth % 2 == 0) {
                l.reverse();
            }
            l
        })
        .collect()
}

fn to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn to_triangle(p: Point, t: &Triangle) -> f64 {
    let side = |a: Point, b: Point| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    // A wall seen edge-on has no inside: only its edges count.
    if area(t).abs() > 1e-9 && (s.iter().all(|&x| x >= 0.0) || s.iter().all(|&x| x <= 0.0)) {
        return 0.0;
    }
    edges(t).map(|(a, b)| to_segment(p, a, b)).fold(f64::INFINITY, f64::min)
}

/// The outlines of everything within `level` of the triangles, as far as it matters to a
/// footprint in `near`: the distance is sampled on a grid of `cell` and its contour traced
/// (marching squares), so the loops never cross or share a point.
fn within(raised: &[Triangle], near: (Point, Point), level: f64, cell: f64) -> Loops {
    let (lo, hi) = bounds(raised.iter().flatten());
    let pad = level + 2.0 * cell;
    let x0 = (near.0.0 - 1.0 - cell).max(lo.0 - pad);
    let y0 = (near.0.1 - 1.0 - cell).max(lo.1 - pad);
    let x1 = (near.1.0 + 1.0 + cell).min(hi.0 + pad);
    let y1 = (near.1.1 + 1.0 + cell).min(hi.1 + pad);
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }
    // Off the round numbers parts are drawn to, so no sample falls on the contour.
    let origin = (x0 - 0.317 * cell, y0 - 0.317 * cell);
    let nx = ((x1 - origin.0) / cell).ceil() as usize + 2;
    let ny = ((y1 - origin.1) / cell).ceil() as usize + 2;
    let at = |i: usize, j: usize| (origin.0 + i as f64 * cell, origin.1 + j as f64 * cell);
    let far = level + cell;
    let mut d = vec![far; nx * ny];
    for t in raised {
        let (a, b) = bounds(t.iter());
        let index = |x: f64, o: f64, n: usize| (((x - o) / cell).floor().max(0.0) as usize).min(n - 1);
        for i in index(a.0 - far, origin.0, nx)..=index(b.0 + far, origin.0, nx) {
            for j in index(a.1 - far, origin.1, ny)..=index(b.1 + far, origin.1, ny) {
                let k = i * ny + j;
                // Well inside already: no contour passes here.
                if d[k] >= level - 2.0 * cell {
                    d[k] = d[k].min(to_triangle(at(i, j), t));
                }
            }
        }
    }
    // The grid's border counts as outside, so every contour closes.
    for i in 0..nx {
        for j in 0..ny {
            if i == 0 || j == 0 || i == nx - 1 || j == ny - 1 {
                d[i * ny + j] = d[i * ny + j].max(far);
            }
        }
    }
    // Segments from one grid edge to another, with the inside on their left. A grid edge is its
    // lower node and its direction.
    let mut next: BTreeMap<usize, usize> = BTreeMap::new();
    for i in 0..nx - 1 {
        for j in 0..ny - 1 {
            let k = i * ny + j;
            let corner = [k, k + ny, k + ny + 1, k + 1];
            let edge = [2 * k, 2 * (k + ny) + 1, 2 * (k + 1), 2 * k + 1];
            let is_in = corner.map(|c| d[c] <= level);
            let exits: Vec<usize> = (0..4).filter(|&s| is_in[s] && !is_in[(s + 1) % 4]).collect();
            // Two opposite corners inside: joined when the middle of the cell is inside too.
            let turn = if exits.len() == 2 && corner.iter().map(|&c| d[c]).sum::<f64>() / 4.0 > level { 3 } else { 1 };
            for s in exits {
                let entry = (1..4).map(|step| (s + step * turn) % 4).find(|&e| !is_in[e] && is_in[(e + 1) % 4]);
                if let Some(e) = entry {
                    next.insert(edge[s], edge[e]);
                }
            }
        }
    }
    let crossing = |id: usize| -> Point {
        let (k, up) = (id / 2, id % 2 == 1);
        let other = if up { k + 1 } else { k + ny };
        let (a, b) = (at(k / ny, k % ny), at(other / ny, other % ny));
        let f = (level - d[k]) / (d[other] - d[k]);
        (a.0 + f * (b.0 - a.0), a.1 + f * (b.1 - a.1))
    };
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = Vec::new();
        let mut id = start;
        while let Some(to) = next.remove(&id) {
            ring.push(crossing(id));
            id = to;
        }
        let ring = simplified(&ring, 0.02);
        if ring.len() >= 3 && area(&ring).abs() > 1e-6 {
            loops.push(ring);
        }
    }
    loops
}

/// A closed ring without the points within `tol` of the line between those kept (Douglas-Peucker).
fn simplified(ring: &[Point], tol: f64) -> Vec<Point> {
    fn split(p: &[Point], tol: f64, out: &mut Vec<Point>) {
        let (a, b) = (p[0], p[p.len() - 1]);
        let (mut worst, mut at) = (0.0, 0);
        for (k, &q) in p.iter().enumerate().take(p.len() - 1).skip(1) {
            let off = to_segment(q, a, b);
            if off > worst {
                (worst, at) = (off, k);
            }
        }
        if worst > tol {
            split(&p[..=at], tol, out);
            split(&p[at..], tol, out);
        } else {
            out.push(a);
        }
    }
    if ring.len() < 4 {
        return ring.to_vec();
    }
    let gap = |p: Point| (p.0 - ring[0].0).hypot(p.1 - ring[0].1);
    let far = (1..ring.len()).max_by(|&a, &b| gap(ring[a]).total_cmp(&gap(ring[b]))).unwrap_or(1);
    let mut out = Vec::new();
    split(&ring[..=far], tol, &mut out);
    let back: Vec<Point> = ring[far..].iter().chain(&ring[..1]).copied().collect();
    split(&back, tol, &mut out);
    out
}

/// A loop without its edges shorter than `SHORT`.
fn welded(l: &[Point]) -> Vec<Point> {
    let short = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1) < SHORT;
    let mut out: Vec<Point> = Vec::with_capacity(l.len());
    for &p in l {
        if out.last().is_none_or(|&q| !short(p, q)) {
            out.push(p);
        }
    }
    while out.len() > 1 && short(out[0], out[out.len() - 1]) {
        out.pop();
    }
    out
}

/// Whether a corner comes within `CLEAR` of an edge it is not an end of. What the footprint
/// already had that close is its own.
fn pinched(loops: &[Vec<Point>], subject: &[Vec<Point>]) -> bool {
    let own = |p: Point| subject.iter().flatten().any(|&q| q == p);
    loops.iter().flatten().any(|&p| {
        loops.iter().flat_map(|l| edges(l)).any(|(a, b)| p != a && p != b && to_segment(p, a, b) < CLEAR && !(own(p) && own(a) && own(b)))
    })
}

/// Where segments ab and cd cross, as the share of the way along each.
fn crossing(a: Point, b: Point, c: Point, d: Point) -> Option<(f64, f64)> {
    let (r, s) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-12 {
        return None;
    }
    let q = (c.0 - a.0, c.1 - a.1);
    let (t, u) = ((q.0 * s.1 - q.1 * s.0) / den, (q.0 * r.1 - q.1 * r.0) / den);
    (t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0).then_some((t, u))
}

/// Whether the two sets of loops neither cross nor hold one another.
fn apart(a: &[Vec<Point>], b: &[Vec<Point>]) -> bool {
    a.iter().all(|x| !inside(b, x[0]) && b.iter().all(|y| !inside(a, y[0]) && edges(x).all(|(p, q)| edges(y).all(|(r, s)| crossing(p, q, r, s).is_none()))))
}

/// `subject` less `keep`, both oriented: every edge is split where they cross, the subject's pieces outside `keep` and `keep`'s pieces inside the subject (reversed) are
/// kept, and joined end to end. `None` if they do not close up.
fn subtract(subject: &[Vec<Point>], keep: &[Vec<Point>]) -> Option<Loops> {
    let mut points: Vec<Point> = Vec::new();
    let mut ids = |loops: &[Vec<Point>]| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for l in loops {
            let base = points.len();
            points.extend_from_slice(l);
            out.extend((0..l.len()).map(|k| (base + k, base + (k + 1) % l.len())));
        }
        out
    };
    let (se, ke) = (ids(subject), ids(keep));
    let mut s_cuts: Vec<Vec<(f64, usize)>> = vec![Vec::new(); se.len()];
    let mut k_cuts: Vec<Vec<(f64, usize)>> = vec![Vec::new(); ke.len()];
    for (i, &(a, b)) in se.iter().enumerate() {
        for (j, &(c, d)) in ke.iter().enumerate() {
            if let Some((t, u)) = crossing(points[a], points[b], points[c], points[d]) {
                let (p, q) = (points[a], points[b]);
                points.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
                s_cuts[i].push((t, points.len() - 1));
                k_cuts[j].push((u, points.len() - 1));
            }
        }
    }
    let mut next: BTreeMap<usize, usize> = BTreeMap::new();
    for (set, cuts, other, of_keep) in [(&se, &mut s_cuts, keep, false), (&ke, &mut k_cuts, subject, true)] {
        for (&(a, b), cut) in set.iter().zip(cuts.iter_mut()) {
            cut.sort_by(|x, y| x.0.total_cmp(&y.0));
            let chain: Vec<usize> = std::iter::once(a).chain(cut.iter().map(|c| c.1)).chain(std::iter::once(b)).collect();
            for w in chain.windows(2) {
                let (p, q) = (points[w[0]], points[w[1]]);
                if inside(other, ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0)) == of_keep {
                    let (from, to) = if of_keep { (w[1], w[0]) } else { (w[0], w[1]) };
                    if next.insert(from, to).is_some() {
                        return None;
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = Vec::new();
        let mut id = start;
        loop {
            ring.push(points[id]);
            id = next.remove(&id)?;
            if id == start {
                break;
            }
        }
        out.push(ring);
    }
    Some(out)
}

/// A loop's area, positive counter-clockwise.
pub fn area(l: &[Point]) -> f64 {
    let n = l.len();
    (0..n).map(|k| l[k].0 * l[(k + 1) % n].1 - l[(k + 1) % n].0 * l[k].1).sum::<f64>() / 2.0
}

/// How many separate regions the loops make: one per counter-clockwise (outer) loop.
pub fn regions(loops: &[Vec<Point>]) -> usize {
    loops.iter().filter(|l| area(l) > 0.0).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    const C: [f64; 3] = [0.0, 0.0, 10.0];
    const N: [f64; 3] = [0.0, 0.0, 1.0];
    const E1: [f64; 3] = [1.0, 0.0, 0.0];
    const E2: [f64; 3] = [0.0, 1.0, 0.0];

    fn rect(u0: f64, v0: f64, u1: f64, v1: f64) -> Vec<Point> {
        vec![(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
    }

    /// A 60 x 40 face at z = 10 on a block, and the boxes standing on it as (u0, v0, u1, v1, height).
    fn raised(bosses: &[(f64, f64, f64, f64, f64)]) -> Vec<Triangle> {
        let mut meshes = vec![cuboid([-30.0, -20.0, 0.0], [30.0, 20.0, 10.0])];
        for &(u0, v0, u1, v1, h) in bosses {
            meshes.push(cuboid([u0, v0, 10.0], [u1, v1, 10.0 + h]));
        }
        above(&Mesh::merged(&meshes), C, N, E1, E2, 0.02)
    }

    fn face() -> Loops {
        vec![rect(-30.0, -20.0, 30.0, 20.0)]
    }

    fn to_segment(p: Point, a: Point, b: Point) -> f64 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
        (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
    }

    /// The distance from p to a rectangle (0 inside it).
    fn to_box(p: Point, u0: f64, v0: f64, u1: f64, v1: f64) -> f64 {
        (u0 - p.0).max(p.0 - u1).max(0.0).hypot((v0 - p.1).max(p.1 - v1).max(0.0))
    }

    /// Loops a sketch can take: three points or more each, and no edge crossing or touching another
    /// except the next one at their shared point.
    fn valid(loops: &[Vec<Point>]) {
        let edges: Vec<(usize, usize, Point, Point)> =
            loops.iter().enumerate().flat_map(|(l, ring)| (0..ring.len()).map(move |k| (l, k, ring[k], ring[(k + 1) % ring.len()]))).collect();
        for ring in loops {
            assert!(ring.len() >= 3 && area(ring).abs() > 0.5, "{ring:?}");
        }
        for &(l, k, a, b) in &edges {
            for &(m, j, c, d) in &edges {
                let n = loops[l].len();
                if l == m && (j == k || j == (k + 1) % n || (j + 1) % n == k) {
                    continue;
                }
                assert!(to_segment(a, c, d) > 0.01, "vertex {a:?} touches {c:?}-{d:?}");
                let side = |p: Point, q: Point, s: Point| (q.0 - p.0) * (s.1 - p.1) - (q.1 - p.1) * (s.0 - p.0);
                assert!(!(side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0), "{a:?}-{b:?} crosses {c:?}-{d:?}");
            }
        }
    }

    fn total(loops: &[Vec<Point>]) -> f64 {
        loops.iter().map(|l| area(l)).sum()
    }

    #[test]
    fn only_what_rises_above_the_face_is_raised() {
        assert!(raised(&[]).is_empty());
        let r = raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]);
        assert!(!r.is_empty());
        assert!(r.iter().flatten().all(|&p| to_box(p, -5.0, -5.0, 5.0, 5.0) < 1e-9), "{r:?}");
        // A mesh shifted onto the body's exact box is taken where it really is.
        let mut shifted = cuboid([-30.0, -20.0, 0.0], [30.0, 20.0, 10.0]);
        shifted.translate([0.0, 0.0, 0.3]);
        assert!(above(&shifted, C, N, E1, E2, 0.02).is_empty());
    }

    #[test]
    fn a_plain_face_keeps_its_footprint_exactly() {
        let footprint = vec![rect(-30.0, -20.0, 30.0, 20.0), vec![(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)]];
        assert_eq!(mask(&footprint, &raised(&[]), 4.0), footprint);
        // Raised geometry farther from the footprint than the layer changes nothing either.
        assert_eq!(mask(&footprint, &raised(&[(40.0, 0.0, 45.0, 5.0, 6.0)]), 4.0), footprint);
    }

    #[test]
    fn a_boss_keeps_its_footprint_grown_by_the_layer_out_of_the_flat_area() {
        let got = mask(&face(), &raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]), 4.0);
        valid(&got);
        assert_eq!((got.len(), regions(&got)), (2, 1));
        assert_eq!(got[0], face()[0]);
        for &p in &got[1] {
            let d = to_box(p, -5.0, -5.0, 5.0, 5.0);
            assert!((4.0..4.2).contains(&d), "{p:?} is {d} from the boss");
        }
        for k in 0..got[1].len() {
            let (a, b) = (got[1][k], got[1][(k + 1) % got[1].len()]);
            let d = to_box(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), -5.0, -5.0, 5.0, 5.0);
            assert!(d >= 4.0, "edge {a:?}-{b:?} comes {d} from the boss");
        }
        // 100 + 40 r + pi r^2 is kept back.
        let kept = 100.0 + 40.0 * 4.05 + std::f64::consts::PI * 4.05 * 4.05;
        assert!((total(&got) - (2400.0 - kept)).abs() < 4.0, "{}", total(&got));
    }

    #[test]
    fn the_face_outlines_own_hole_round_a_boss_gives_way_to_the_wider_one() {
        let footprint = vec![rect(-30.0, -20.0, 30.0, 20.0), vec![(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)]];
        let got = mask(&footprint, &raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]), 4.0);
        valid(&got);
        assert_eq!(got.len(), 2);
        assert!(area(&got[1]) < -250.0);
    }

    #[test]
    fn a_thin_layer_on_a_big_face_is_still_kept_whole() {
        let face = vec![rect(-200.0, -150.0, 200.0, 150.0)];
        let got = mask(&face, &raised(&[(-5.0, -0.1, 5.0, 0.1, 6.0)]), 1.0);
        valid(&got);
        assert_eq!(got.len(), 2);
        for k in 0..got[1].len() {
            let (a, b) = (got[1][k], got[1][(k + 1) % got[1].len()]);
            for p in [a, ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)] {
                let d = to_box(p, -5.0, -0.1, 5.0, 0.1);
                assert!((1.0..1.3).contains(&d), "{p:?} is {d} from the wall");
            }
        }
    }

    #[test]
    fn a_face_studded_with_pins_is_left_alone() {
        let pins: Vec<_> = (0..12)
            .map(|k| (-22.0 + 14.0 * (k % 4) as f64, -12.0 + 12.0 * (k / 4) as f64))
            .map(|(u, v)| (u, v, u + 1.0, v + 1.0, 3.0))
            .collect();
        assert!(mask(&face(), &raised(&pins), 4.0).is_empty());
        let few = mask(&face(), &raised(&pins[..3]), 4.0);
        valid(&few);
        assert_eq!(few.len(), 4);
    }

    #[test]
    fn a_boss_lower_than_the_support_plane_is_protected_too() {
        for height in [1.0, 4.0] {
            let got = mask(&face(), &raised(&[(-5.0, -5.0, 5.0, 5.0, height)]), 4.0);
            assert_eq!(got.len(), 2, "height {height}");
        }
    }

    #[test]
    fn nothing_is_left_of_a_footprint_that_is_all_protected() {
        assert!(mask(&[rect(-8.0, -8.0, 8.0, 8.0)], &raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]), 4.0).is_empty());
    }

    #[test]
    fn each_boss_has_its_own_hole_and_close_ones_share_one() {
        let apart = mask(&face(), &raised(&[(-20.0, -4.0, -12.0, 4.0, 6.0), (12.0, -4.0, 20.0, 4.0, 3.0)]), 4.0);
        valid(&apart);
        assert_eq!((apart.len(), regions(&apart)), (3, 1));
        let close = mask(&face(), &raised(&[(-10.0, -4.0, -2.0, 4.0, 6.0), (2.0, -4.0, 10.0, 4.0, 3.0)]), 4.0);
        valid(&close);
        assert_eq!((close.len(), regions(&close)), (2, 1));
    }

    #[test]
    fn a_wall_beside_the_face_leaves_a_protected_band_along_that_edge() {
        let got = mask(&face(), &raised(&[(30.0, -20.0, 33.0, 20.0, 6.0)]), 4.0);
        valid(&got);
        assert_eq!(got.len(), 1);
        let max_u = got[0].iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!((25.8..=26.0).contains(&max_u), "{max_u}");
        assert!((total(&got) - 56.0 * 40.0).abs() < 10.0, "{}", total(&got));
    }

    #[test]
    fn a_boss_near_the_edge_notches_the_boundary_and_a_wall_across_splits_it() {
        let notched = mask(&face(), &raised(&[(20.0, 10.0, 28.0, 18.0, 6.0)]), 4.0);
        valid(&notched);
        assert_eq!((notched.len(), regions(&notched)), (1, 1));
        assert!(total(&notched) < 2400.0 - 150.0 && total(&notched) > 2400.0 - 260.0, "{}", total(&notched));
        let split = mask(&face(), &raised(&[(-1.0, -25.0, 1.0, 25.0, 6.0)]), 4.0);
        valid(&split);
        assert_eq!((split.len(), regions(&split)), (2, 2));
        assert!(split.iter().flatten().all(|p| p.0.abs() >= 5.0));
    }

    #[test]
    fn a_ring_wall_leaves_the_floor_inside_it_as_its_own_region() {
        let ring = [(-15.0, -12.0, 15.0, -10.0, 5.0), (-15.0, 10.0, 15.0, 12.0, 5.0), (-15.0, -10.0, -13.0, 10.0, 5.0), (13.0, -10.0, 15.0, 10.0, 5.0)];
        let got = mask(&face(), &raised(&ring), 4.0);
        valid(&got);
        assert_eq!((got.len(), regions(&got)), (3, 2));
        assert!(total(&got) > 0.0);
    }

    #[test]
    fn a_boss_anywhere_about_the_edges_and_corners_gives_loops_a_sketch_can_take() {
        // In steps that put it flush with, just the layer from, and past the face's edges.
        for i in 0..40 {
            let (u, v) = (14.0 + 0.5 * i as f64, -2.0 + 0.55 * i as f64);
            let got = mask(&face(), &raised(&[(u, v, u + 8.0, v + 8.0, 6.0)]), 4.0);
            assert!(!got.is_empty(), "boss at ({u}, {v})");
            valid(&got);
            // Nothing kept comes nearer the boss than the layer, and no more than that is lost.
            let kept_back = 2400.0 - total(&got);
            assert!((0.0..=64.0 + 32.0 * 4.3 + 3.15 * 4.3 * 4.3).contains(&kept_back), "boss at ({u}, {v}): {kept_back}");
            assert!(got.iter().flatten().all(|&p| to_box(p, u, v, u + 8.0, v + 8.0) >= 4.0 - 1e-6), "boss at ({u}, {v})");
        }
        for gap in [0.0, 4.0, 4.05, 4.1, 4.2] {
            let got = mask(&face(), &raised(&[(30.0 - gap - 8.0, -4.0, 30.0 - gap, 4.0, 6.0)]), 4.0);
            assert!(!got.is_empty(), "gap {gap}");
            valid(&got);
        }
    }
}
