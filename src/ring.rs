//! Port ring candidates for a floor-capped exposed pour side.
//!
//! When a floor caps the side the pour comes from, the part's face is exposed there and the
//! silicone touches that side only in a ring beside the part. These helpers find candidate points
//! on that ring from the part mesh and the survey grid, and score/choose them deterministically.
//! Pure Rust, no host calls: tested natively.

use crate::mesh::Columns;
use crate::plan::{Bounds, Grid};
use crate::survey::Survey;
use std::f64::consts::FRAC_1_SQRT_2;

/// The most points one `inspect.classify_points` call is given (the host allows 256).
pub const MAX_PROBES: usize = 250;
/// The most surviving ring points whose hole bottom discs are sampled for open share.
pub const MAX_SCORED: usize = 8;
/// The most ring points scored in the second look, when none of the first passes.
pub const MAX_RESCORED: usize = 10;
/// The least share of a hole's bottom disc that must be open into silicone, in percent.
pub const MIN_OPEN_PERCENT: usize = 25;
/// How close to the exposed plane a column top must be to count as the exposed face.
pub const CROSSING_TOL: f64 = 0.05;
/// Ring points closer than this are duplicates, mm.
pub const DEDUPE_MM: f64 = 0.25;
/// Outward offsets from the silhouette crossing, as fractions of the silicone layer.
pub const RING_OFFSETS: [f64; 3] = [0.35, 0.5, 0.65];
/// Radial fallback offsets round the highest survey column, as fractions of the layer.
pub const RADIAL_OFFSETS: [f64; 2] = [0.35, 0.7];
/// One centre, eight inner-ring and sixteen outer-ring samples per hole bottom disc.
pub const DISC_SAMPLES: usize = 25;
const CROSSING_STEPS: usize = 12;
const INNER_RADIUS: f64 = 0.5;
const OUTER_RADIUS: f64 = 0.9;
const C22: f64 = 0.923_879_532_511_286_7;
const S22: f64 = 0.382_683_432_365_089_8;
const DIRECTIONS: [(f64, f64); 8] = [
    (1.0, 0.0),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.0, 1.0),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-1.0, 0.0),
    (-FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (0.0, -1.0),
    (FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
];
const DIRECTIONS_16: [(f64, f64); 16] = [
    (1.0, 0.0),
    (C22, S22),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (S22, C22),
    (0.0, 1.0),
    (-S22, C22),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-C22, S22),
    (-1.0, 0.0),
    (-C22, -S22),
    (-FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (-S22, -C22),
    (0.0, -1.0),
    (S22, -C22),
    (FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (C22, -S22),
];

fn dist2(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

/// Distance-to-middle comparison key, rounded to 1e-6 mm squared so mirror-symmetric points
/// whose coordinates differ by rounding noise tie and fall through to the lexicographic rule.
fn dist_key(a: (f64, f64), middle: (f64, f64)) -> f64 {
    (dist2(a, middle) * 1_000_000.0).round()
}

/// Candidate points round the part's silhouette at the exposed face, in the pour direction's
/// (u, v) coordinates. `sv` and `tops` are the survey of the part in those coordinates (the
/// `POUR_GRID` grid); `columns` is the same mesh's column finder, built once; `exposed_w` is the
/// part's pour-side plane (max w); `layer` is the silicone thickness.
///
/// Top-face columns are those whose top reaches `exposed_w - CROSSING_TOL`. Each boundary between
/// one of them and a neighbour that is missing, outside the grid, or lower is binary-searched with
/// `columns.runs` for the silhouette crossing, and candidates are placed outward from it at
/// [`RING_OFFSETS`] times the layer. When no grid column reaches the exposed plane (a pointed or
/// rounded top), candidates fall back to a small radial ring round the highest column. The result
/// is deduplicated and ordered deterministically: nearest the part's middle, then by u, then v.
pub fn ring_candidates(sv: &Survey, tops: &[Option<f64>], columns: &Columns, exposed_w: f64, layer: f64) -> Vec<(f64, f64)> {
    let grid: &Grid = &sv.grid;
    let n = grid.n;
    let bounds = grid.bounds;
    let thresh = exposed_w - CROSSING_TOL;
    let is_top = |u: f64, v: f64| columns.runs(u, v).last().is_some_and(|r| r.1 >= thresh);
    let du = bounds.size(0) / n as f64;
    let dv = bounds.size(1) / n as f64;
    let mut raw = Vec::new();
    let mut any_top = false;
    let mut highest: Option<(usize, f64)> = None;
    for c in 0..grid.columns() {
        let Some(top) = tops.get(c).copied().flatten() else { continue };
        if highest.is_none_or(|(_, t)| top > t) {
            highest = Some((c, top));
        }
        if top < thresh {
            continue;
        }
        any_top = true;
        let (i, j) = (c / n, c % n);
        let (u0, v0) = grid.column(c);
        for (di, dj) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
            let ni = i as i64 + di;
            let nj = j as i64 + dj;
            let (u1, v1) = if ni >= 0 && nj >= 0 && ni < n as i64 && nj < n as i64 {
                let nc = ni as usize * n + nj as usize;
                if tops.get(nc).copied().flatten().is_some_and(|t| t >= thresh) {
                    continue;
                }
                grid.column(nc)
            } else {
                // One cell beyond the edge column centre, outside the part's box.
                (u0 + di as f64 * du, v0 + dj as f64 * dv)
            };
            if is_top(u1, v1) {
                continue;
            }
            // Binary search the silhouette crossing from the top-face centre to the outside point.
            let (mut lo, mut hi) = (0.0f64, 1.0f64);
            for _ in 0..CROSSING_STEPS {
                let mid = 0.5 * (lo + hi);
                if is_top(u0 + (u1 - u0) * mid, v0 + (v1 - v0) * mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let t = 0.5 * (lo + hi);
            let (cu, cv) = (u0 + (u1 - u0) * t, v0 + (v1 - v0) * t);
            let len = ((u1 - u0).powi(2) + (v1 - v0).powi(2)).sqrt();
            let (ou, ov) = ((u1 - u0) / len, (v1 - v0) / len);
            for frac in RING_OFFSETS {
                raw.push((cu + ou * frac * layer, cv + ov * frac * layer));
            }
        }
    }
    if !any_top && let Some((c, _)) = highest {
        let (u, v) = grid.column(c);
        for (dx, dy) in DIRECTIONS {
            for frac in RADIAL_OFFSETS {
                raw.push((u + dx * frac * layer, v + dy * frac * layer));
            }
        }
    }
    order_dedupe(raw, (bounds.mid(0), bounds.mid(1)))
}

/// Sorts candidates nearest the part's middle first (then u, then v) and drops any within
/// [`DEDUPE_MM`] of an earlier one, so the result is deterministic.
pub fn order_dedupe(mut points: Vec<(f64, f64)>, middle: (f64, f64)) -> Vec<(f64, f64)> {
    points.sort_by(|a, b| {
        dist_key(*a, middle)
            .total_cmp(&dist_key(*b, middle))
            .then(a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
    });
    let r2 = DEDUPE_MM * DEDUPE_MM;
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        if out.iter().all(|q| dist2(p, *q) >= r2) {
            out.push(p);
        }
    }
    out
}

/// Whether a hole of `radius` at `at` stays inside the block's (u, v) footprint.
pub fn inside_block(at: (f64, f64), radius: f64, block: &Bounds) -> bool {
    at.0 - radius >= block.min[0] && at.0 + radius <= block.max[0] && at.1 - radius >= block.min[1] && at.1 + radius <= block.max[1]
}

/// Filters ordered candidates and keeps at most [`MAX_PROBES`] for one batched probe call.
pub fn take_probes(candidates: &[(f64, f64)], keep: impl Fn((f64, f64)) -> bool) -> Vec<(f64, f64)> {
    candidates.iter().copied().filter(|&p| keep(p)).take(MAX_PROBES).collect()
}

/// Where the silicone should be at one height beside the part, worked out from the part alone: off it
/// and within the layer of what the layer is grown from: the part, its supported faces moved where the
/// silicone over them is thicker or thinner. That is read once, on a lattice of columns, so that asking
/// about many holes stays cheap on a part of thousands of triangles.
pub struct LayerMap<'a> {
    columns: &'a Columns<'a>,
    w: f64,
    layer: f64,
    from: (f64, f64),
    step: (f64, f64),
    n: (usize, usize),
    /// How far below or above `w` what the layer is grown from is in each column, u by u; infinite
    /// where it is not.
    off: Vec<f64>,
}

impl<'a> LayerMap<'a> {
    /// The map at the height `w` beside the part's `columns`, for a layer grown from `grown_from` (the
    /// part's own columns, or those of the part with faces moved) with the given (u, v) `bounds`. The
    /// lattice runs from edge to edge of it, a hair inside, and is a twelfth of the layer or finer
    /// unless it is more than 240 of those across.
    pub fn new(columns: &'a Columns<'a>, grown_from: &Columns, bounds: &Bounds, w: f64, layer: f64) -> Self {
        const HAIR: f64 = 1e-4;
        const MOST: f64 = 240.0;
        let count = |k: usize| (bounds.size(k) * 12.0 / layer).ceil().clamp(1.0, MOST) as usize;
        let n = (count(0) + 1, count(1) + 1);
        let step = |k: usize, n: usize| (bounds.size(k) - 2.0 * HAIR).max(HAIR) / (n - 1) as f64;
        let from = (bounds.min[0] + HAIR, bounds.min[1] + HAIR);
        let step = (step(0, n.0), step(1, n.1));
        let mut off = Vec::with_capacity(n.0 * n.1);
        for i in 0..n.0 {
            for j in 0..n.1 {
                let runs = grown_from.runs(from.0 + i as f64 * step.0, from.1 + j as f64 * step.1);
                off.push(runs.iter().map(|&(lo, hi)| (lo - w).max(w - hi).max(0.0)).fold(f64::INFINITY, f64::min));
            }
        }
        LayerMap { columns, w, layer, from, step, n, off }
    }

    /// Whether the silicone should be at (u, v).
    pub fn open(&self, (u, v): (f64, f64)) -> bool {
        let range = |x: f64, from: f64, step: f64, n: usize| {
            let at = |x: f64| ((x - from) / step).clamp(0.0, n as f64) as usize;
            at(x - self.layer)..(at(x + self.layer) + 1).min(n)
        };
        let near = range(u, self.from.0, self.step.0, self.n.0).any(|i| {
            let du = self.from.0 + i as f64 * self.step.0 - u;
            range(v, self.from.1, self.step.1, self.n.1).any(|j| {
                let dv = self.from.1 + j as f64 * self.step.1 - v;
                let off = self.off[i * self.n.1 + j];
                du * du + dv * dv + off * off <= self.layer * self.layer
            })
        });
        near && !self.columns.runs(u, v).iter().any(|&(lo, hi)| lo <= self.w && self.w <= hi)
    }

    /// How many of a hole's bottom-disc `samples` round `at` should open into silicone.
    pub fn open_count(&self, at: (f64, f64), samples: &[(f64, f64)]) -> usize {
        samples.iter().filter(|s| self.open((at.0 + s.0, at.1 + s.1))).count()
    }
}

/// The offsets (relative to the hole centre) of a bottom-disc sample: the centre, eight points at
/// half the radius and sixteen at 0.9 of it, all within `radius`.
pub fn disc_samples(radius: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(DISC_SAMPLES);
    out.push((0.0, 0.0));
    for (dx, dy) in DIRECTIONS {
        out.push((dx * radius * INNER_RADIUS, dy * radius * INNER_RADIUS));
    }
    for (dx, dy) in DIRECTIONS_16 {
        out.push((dx * radius * OUTER_RADIUS, dy * radius * OUTER_RADIUS));
    }
    out
}

/// Whether an integer open count reaches the minimum share of `total` samples.
pub fn open_enough(count: usize, total: usize) -> bool {
    total > 0 && count * 100 >= MIN_OPEN_PERCENT * total
}

/// Picks the best scored candidate: highest integer open count, then nearest the part's middle,
/// then lexicographically by (u, v).
pub fn pick_best(scored: &[((f64, f64), usize)], middle: (f64, f64)) -> Option<((f64, f64), usize)> {
    scored.iter().copied().min_by(|a, b| {
        b.1.cmp(&a.1)
            .then(dist_key(a.0, middle).total_cmp(&dist_key(b.0, middle)))
            .then(a.0.0.total_cmp(&b.0.0))
            .then(a.0.1.total_cmp(&b.0.1))
    })
}

/// The best `most` of the points not scored yet, by `estimate` (how many of the hole's samples should
/// open into silicone): the highest first, and among equals the order they came in.
pub fn ranked(points: &[(f64, f64)], estimate: impl Fn((f64, f64)) -> usize, most: usize) -> Vec<(f64, f64)> {
    let mut by: Vec<(usize, (f64, f64))> = points.iter().map(|&p| (estimate(p), p)).collect();
    by.sort_by_key(|&(open, _)| std::cmp::Reverse(open));
    by.into_iter().take(most).map(|(_, p)| p).collect()
}

/// Where a capped side's pour hole is looked for.
pub struct PourSearch<'a> {
    /// The ring points asked about first, nearest the part's middle first.
    pub first: &'a [(f64, f64)],
    /// Every ring point the hole fits at: where the second look goes.
    pub fits: &'a [(f64, f64)],
    pub radius: f64,
    pub middle: (f64, f64),
}

/// Looks for the pour hole and gives the best point found with how many of its [`disc_samples`] are
/// open, which may be too few ([`open_enough`]); `None` when no point tried is open at all.
///
/// The first points are probed and the [`MAX_SCORED`] nearest the middle that are open are scored.
/// When none of those `allowed` passes, the [`MAX_RESCORED`] other points that should be the most
/// open by `estimate` are scored too. `open` asks the host which of up to 250 points are in the
/// silicone: it is called twice or three times when a point passes.
pub fn find_pour<E>(
    search: &PourSearch,
    allowed: impl Fn((f64, f64)) -> bool,
    estimate: impl Fn((f64, f64)) -> usize,
    open: impl Fn(&[(f64, f64)]) -> Result<Vec<bool>, E>,
) -> Result<Option<((f64, f64), usize)>, E> {
    let samples = disc_samples(search.radius);
    // The points open at their centre (the first sample), each with its open samples.
    let score = |points: &[(f64, f64)]| -> Result<Vec<((f64, f64), usize)>, E> {
        let probes: Vec<(f64, f64)> = points.iter().flat_map(|p| samples.iter().map(move |s| (p.0 + s.0, p.1 + s.1))).collect();
        let inside = open(&probes)?;
        let scored = points.iter().zip(inside.chunks(samples.len()));
        Ok(scored.filter(|(_, discs)| discs[0]).map(|(&p, discs)| (p, discs.iter().filter(|&&x| x).count())).collect())
    };
    let probes = take_probes(search.first, |_| true);
    let inside = open(&probes)?;
    let (survivors, mut tried): (Vec<_>, Vec<_>) = probes.into_iter().zip(inside).partition(|&(_, ok)| ok);
    let near: Vec<(f64, f64)> = survivors.into_iter().take(MAX_SCORED).map(|(p, _)| p).collect();
    let mut best = None;
    if !near.is_empty() {
        let mut scored = score(&near)?;
        scored.retain(|&(p, _)| allowed(p));
        best = pick_best(&scored, search.middle);
        if best.is_some_and(|(_, count)| open_enough(count, samples.len())) {
            return Ok(best);
        }
    }
    tried.extend(near.into_iter().map(|p| (p, true)));
    let rest: Vec<(f64, f64)> = search.fits.iter().copied().filter(|&p| allowed(p) && !tried.iter().any(|t| t.0 == p)).collect();
    let again = ranked(&rest, estimate, MAX_RESCORED);
    if !again.is_empty() {
        let mut scored = score(&again)?;
        scored.extend(best);
        best = pick_best(&scored, search.middle);
    }
    Ok(best)
}

/// What stands in the way, from what turns each place down (`true` per obstacle, in one order for all
/// the places): the obstacles that alone keep a place from being used, or, when every place is turned
/// down more than once, all that turn any down.
pub fn in_the_way<const N: usize>(places: &[[bool; N]]) -> [bool; N] {
    let any = |of: &dyn Fn(&[bool; N]) -> bool, k: usize| places.iter().any(|p| p[k] && of(p));
    let alone = std::array::from_fn(|k| any(&|p| p.iter().filter(|&&x| x).count() == 1, k));
    if alone.contains(&true) { alone } else { std::array::from_fn(|k| any(&|_| true, k)) }
}

/// Greedily takes up to `most` candidates in order, each at least `spacing` from `anchor` and
/// from every candidate already taken.
pub fn spaced(candidates: &[(f64, f64)], anchor: Option<(f64, f64)>, spacing: f64, most: usize) -> Vec<(f64, f64)> {
    let mut taken: Vec<(f64, f64)> = anchor.into_iter().collect();
    let mut out = Vec::new();
    let min2 = spacing * spacing;
    for &p in candidates {
        if out.len() >= most {
            break;
        }
        if taken.iter().all(|&q| dist2(p, q) >= min2) {
            out.push(p);
            taken.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;
    use crate::mesh::Mesh;

    fn polygon_mesh(radius: f64, height: f64, sides: usize) -> Mesh {
        let mut points = Vec::new();
        let mut triangles = Vec::new();
        for k in 0..sides {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            points.push([radius * a.cos(), radius * a.sin(), 0.0]);
            points.push([radius * a.cos(), radius * a.sin(), height]);
        }
        points.push([0.0, 0.0, 0.0]);
        points.push([0.0, 0.0, height]);
        let (bottom, top) = (2 * sides, 2 * sides + 1);
        for k in 0..sides {
            let n = (k + 1) % sides;
            let (b0, b1, t0, t1) = (2 * k, 2 * n, 2 * k + 1, 2 * n + 1);
            triangles.push([b0, b1, t1]);
            triangles.push([b0, t1, t0]);
            triangles.push([bottom, b1, b0]);
            triangles.push([top, t0, t1]);
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn pyramid_mesh(half: f64, height: f64) -> Mesh {
        let points = vec![
            [-half, -half, 0.0],
            [half, -half, 0.0],
            [half, half, 0.0],
            [-half, half, 0.0],
            [0.0, 0.0, height],
        ];
        let triangles = vec![
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
            [0, 3, 2],
            [0, 2, 1],
        ];
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn inside_polygon(radius: f64, sides: usize, p: (f64, f64)) -> bool {
        for k in 0..sides {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            let b = std::f64::consts::TAU * (k + 1) as f64 / sides as f64;
            let (ax, ay, bx, by) = (radius * a.cos(), radius * a.sin(), radius * b.cos(), radius * b.sin());
            if (bx - ax) * (p.1 - ay) - (by - ay) * (p.0 - ax) < -1e-9 {
                return false;
            }
        }
        true
    }

    #[test]
    fn a_box_ring_sits_outside_the_footprint_within_the_layer_and_is_deterministic() {
        let m = cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 10.0] };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let a = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        let b = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert_eq!(a, b);
        assert!(!a.is_empty());
        for &(u, v) in &a {
            let outside = u < -1e-6 || u > 30.0 + 1e-6 || v < -1e-6 || v > 20.0 + 1e-6;
            assert!(outside, "({u}, {v}) is inside the part footprint");
            let du = (0.0 - u).max(0.0).max(u - 30.0);
            let dv = (0.0 - v).max(0.0).max(v - 20.0);
            assert!(du.hypot(dv) <= 5.0 + 0.05, "({u}, {v}) is beyond the layer");
        }
        assert!(a.iter().any(|&(u, _)| u < 0.0) && a.iter().any(|&(u, _)| u > 30.0));
        assert!(a.iter().any(|&(_, v)| v < 0.0) && a.iter().any(|&(_, v)| v > 20.0));
        // The ring order starts nearest the part's middle and stays within the probe cap.
        let middle = (15.0, 10.0);
        for w in a.windows(2) {
            let da = dist_key(w[0], middle);
            let db = dist_key(w[1], middle);
            assert!(da < db || (da == db && w[0] <= w[1]), "{w:?} is out of order");
        }
        let block = Bounds { min: [-15.0, -15.0, -15.0], max: [45.0, 35.0, 13.0] };
        let probes = take_probes(&a, |p| inside_block(p, 5.0, &block));
        assert!(!probes.is_empty() && probes.len() <= MAX_PROBES);
        let tiny = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 13.0] };
        assert!(take_probes(&a, |p| inside_block(p, 5.0, &tiny)).is_empty());
    }

    #[test]
    fn a_disc_ring_surrounds_the_curved_silhouette() {
        let sides = 32;
        let m = polygon_mesh(15.0, 10.0, sides);
        let bounds = Bounds { min: [-15.0, -15.0, 0.0], max: [15.0, 15.0, 10.0] };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let a = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert!(!a.is_empty());
        for &(u, v) in &a {
            assert!(!inside_polygon(15.0, sides, (u, v)), "({u}, {v}) is inside the disc");
        }
        assert!(a.iter().any(|&(u, v)| u > 15.0 && v.abs() < 10.0));
        assert!(a.iter().any(|&(u, v)| u < -15.0 && v.abs() < 10.0));
        assert!(a.iter().any(|&(u, v)| v > 15.0 && u.abs() < 10.0));
        assert!(a.iter().any(|&(u, v)| v < -15.0 && u.abs() < 10.0));
    }

    #[test]
    fn a_pointed_top_falls_back_to_a_radial_ring_round_the_highest_column() {
        let m = pyramid_mesh(5.0, 10.0);
        let bounds = Bounds { min: [-5.0, -5.0, 0.0], max: [5.0, 5.0, 10.0] };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let a = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert_eq!(a.len(), 16);
        let (cu, cv) = sv.grid.column(189);
        for &(u, v) in &a {
            let d = ((u - cu).powi(2) + (v - cv).powi(2)).sqrt();
            assert!((d - 1.75).abs() < 1e-9 || (d - 3.5).abs() < 1e-9, "{d}");
        }
    }

    #[test]
    fn scoring_picks_the_most_open_then_nearest_middle_then_lexicographic() {
        let samples = disc_samples(5.0);
        assert_eq!(samples.len(), DISC_SAMPLES);
        assert_eq!(samples[0], (0.0, 0.0));
        assert!(samples.iter().all(|&(u, v)| u.hypot(v) <= 5.0 + 1e-9));
        let middle = (15.0, 10.0);
        let scored = [((14.25, -2.5), 12), ((15.0, 22.5), 13), ((15.75, 22.5), 13)];
        assert_eq!(pick_best(&scored, middle), Some(((15.0, 22.5), 13)));
        let tied = [((1.0, 0.0), 10), ((-1.0, 0.0), 10)];
        assert_eq!(pick_best(&tied, (0.0, 0.0)), Some(((-1.0, 0.0), 10)));
        assert!(pick_best(&[], middle).is_none());
        assert!(!open_enough(6, 25));
        assert!(open_enough(7, 25));
        assert!(!open_enough(0, 0));
    }

    #[test]
    fn a_hole_beside_the_part_is_estimated_by_what_is_off_the_part_and_within_the_layer() {
        let bounds = Bounds { min: [0.0; 3], max: [30.0, 20.0, 10.0] };
        let part = cuboid(bounds.min, bounds.max);
        let columns = Columns::new(&part);
        let samples = disc_samples(8.0);
        let map = LayerMap::new(&columns, &columns, &bounds, 9.75, 4.0);
        let share = |at| 100 * map.open_count(at, &samples) / samples.len();
        // Over the part and away from it nothing is open.
        assert_eq!((share((15.0, 10.0)), share((15.0, 40.0))), (0, 0));
        // Beside a long side the strip of silicone takes a fifth of a 16 mm hole, so the points
        // nearest the middle all fail; others round the ring have room for it.
        let sv = Survey::new(&part, bounds, 20);
        let points = ring_candidates(&sv, &sv.tops(), &columns, 10.0, 4.0);
        assert!(points[..MAX_SCORED].iter().all(|&p| share(p) == 20));
        let best = ranked(&points, share, 1)[0];
        assert_eq!((share(best), share((14.25, 21.4))), (28, 20));
    }

    #[test]
    fn the_layer_reaches_round_a_part_that_widens_below() {
        // A pyramid 10 wide and 10 high, looked at 1 mm under its tip, where it is 1 wide: the
        // slope is 2.24 mm from (3, 0), and its own section 2.5 mm.
        let part = pyramid_mesh(5.0, 10.0);
        let columns = Columns::new(&part);
        let bounds = Bounds { min: [-5.0, -5.0, 0.0], max: [5.0, 5.0, 10.0] };
        let open = |layer: f64, at| LayerMap::new(&columns, &columns, &bounds, 9.0, layer).open(at);
        assert!(open(2.4, (3.0, 0.0)) && !open(2.0, (3.0, 0.0)));
        assert!(!open(2.4, (0.0, 0.0)));
    }

    #[test]
    fn the_layer_is_read_on_a_lattice_that_stays_small() {
        // The lattice stays small however large the part is.
        let part = cuboid([0.0; 3], [2000.0, 1000.0, 10.0]);
        let columns = Columns::new(&part);
        let map = LayerMap::new(&columns, &columns, &Bounds { min: [0.0; 3], max: [2000.0, 1000.0, 10.0] }, 9.75, 5.0);
        assert_eq!(map.off.len(), 241 * 241);
        assert!(!map.open((1000.0, 500.0)));
    }

    /// A search along the u axis on a silicone that is open where `inside` says, with the calls made.
    fn searched(first: &[(f64, f64)], fits: &[(f64, f64)], allowed: impl Fn((f64, f64)) -> bool, inside: impl Fn((f64, f64)) -> bool) -> (Option<((f64, f64), usize)>, Vec<usize>) {
        let calls = std::cell::RefCell::new(Vec::new());
        let open = |points: &[(f64, f64)]| -> Result<Vec<bool>, ()> {
            calls.borrow_mut().push(points.len());
            Ok(points.iter().map(|&p| inside(p)).collect())
        };
        let samples = disc_samples(5.0);
        let estimate = |p: (f64, f64)| samples.iter().filter(|s| inside((p.0 + s.0, p.1 + s.1))).count();
        let search = PourSearch { first, fits, radius: 5.0, middle: (0.0, 0.0) };
        (find_pour(&search, allowed, estimate, open).unwrap(), calls.into_inner())
    }

    #[test]
    fn a_pour_hole_the_first_points_have_no_room_for_goes_to_a_later_one() {
        // Twelve points 10 mm apart: only specks are open round the first ten, the last two are open.
        let points: Vec<(f64, f64)> = (0..12).map(|i| (i as f64 * 10.0, 0.0)).collect();
        let speck = |p: (f64, f64)| (p.0 - (p.0 / 10.0).round() * 10.0).hypot(p.1) < 1.0;
        let (found, calls) = searched(&points, &points, |_| true, |p| speck(p) || p.0 > 104.0);
        assert_eq!(found, Some(((110.0, 0.0), 25)));
        assert_eq!(calls, [12, 8 * 25, 4 * 25]);
        // One of the first eight that passes is taken as it was, with no second look.
        let (found, calls) = searched(&points, &points, |_| true, |p| speck(p) || (p.0 - 70.0).abs() < 2.0 || p.0 > 104.0);
        assert_eq!(found.unwrap().0, (70.0, 0.0));
        assert_eq!(calls, [12, 8 * 25]);
        // Nowhere passes: the best found is given with its count, for the refusal.
        let (found, calls) = searched(&points, &points, |_| true, speck);
        assert_eq!(found, Some(((0.0, 0.0), 1)));
        assert_eq!(calls.len(), 3);
        assert_eq!(searched(&points, &points, |_| true, |_| false).0, None);
    }

    #[test]
    fn the_second_look_reaches_points_the_first_probe_never_asked_about() {
        let first: Vec<(f64, f64)> = (0..300).map(|i| (i as f64 * 10.0, 0.0)).collect();
        let (found, calls) = searched(&first, &first, |_| true, |p| p.0 > 2984.0);
        assert_eq!(found, Some(((2990.0, 0.0), 25)));
        assert_eq!(calls, [MAX_PROBES, MAX_RESCORED * 25]);
    }

    #[test]
    fn a_pour_hole_is_only_moved_when_its_point_is_not_allowed() {
        let points: Vec<(f64, f64)> = (0..12).map(|i| (i as f64 * 10.0, 0.0)).collect();
        let everywhere = |_| true;
        assert_eq!(searched(&points, &points, |p| p.0 != 30.0, everywhere).0.unwrap().0, (0.0, 0.0));
        let (found, calls) = searched(&points, &points, |p| p.0 != 0.0, everywhere);
        assert_eq!((found.unwrap().0, calls.len()), ((10.0, 0.0), 2));
        let (found, calls) = searched(&points, &points, |p| p.0 > 75.0, everywhere);
        assert_eq!((found.unwrap().0, calls.len()), ((80.0, 0.0), 3));
    }

    #[test]
    fn what_is_in_the_way_is_what_alone_turns_a_place_down() {
        let (t, f) = (true, false);
        // The second alone keeps one place from being used; the first never does.
        assert_eq!(in_the_way(&[[t, t, f], [f, t, f]]), [f, t, f]);
        assert_eq!(in_the_way(&[[t, f, f], [f, t, f], [f, f, f]]), [t, t, f]);
        // Every place is turned down twice: both are named.
        assert_eq!(in_the_way(&[[t, t, f]]), [t, t, f]);
        assert_eq!(in_the_way::<3>(&[]), [f, f, f]);
    }

    #[test]
    fn spacing_keeps_vents_apart_and_probes_stay_within_the_batch_cap() {
        let candidates = [(0.0, 0.0), (5.0, 0.0), (10.0, 0.0), (0.0, 5.0), (0.0, 10.0)];
        let picked = spaced(&candidates, Some((0.0, 0.0)), 6.0, 2);
        assert_eq!(picked, vec![(10.0, 0.0), (0.0, 10.0)]);
        let many: Vec<(f64, f64)> = (0..300).map(|i| (i as f64, 0.0)).collect();
        let probes = take_probes(&many, |_| true);
        assert_eq!(probes.len(), MAX_PROBES);
        assert_eq!(probes[0], (0.0, 0.0));
        assert_eq!(probes[MAX_PROBES - 1], (MAX_PROBES as f64 - 1.0, 0.0));
    }

    #[test]
    fn a_busy_silhouette_is_trimmed_to_the_probe_cap_in_deterministic_order() {
        // A field of small towers gives many more crossings than one probe call may hold.
        let mut parts = Vec::new();
        for i in 0..10 {
            for j in 0..10 {
                let (u, v) = (i as f64 * 2.0, j as f64 * 2.0);
                parts.push(cuboid([u, v, 0.0], [u + 1.0, v + 1.0, 10.0]));
            }
        }
        let m = Mesh::merged(&parts);
        let (lo, hi) = m.bounds();
        let bounds = Bounds { min: lo, max: hi };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let raw = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert!(raw.len() > MAX_PROBES, "raw {}", raw.len());
        let probes = take_probes(&raw, |_| true);
        assert_eq!(probes.len(), MAX_PROBES);
        assert_eq!(probes, raw[..MAX_PROBES]);
    }
}
