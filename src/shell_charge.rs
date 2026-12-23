//! How much resin an even wall takes, measured from the part's triangles. No host calls: tested
//! natively.
//!
//! The resin is what lies nearer to the surface than the finished wall; the hollow is the rest.
//!
//! 1. A grid of cells over the part. The cells that the surface passes are marked, and a distance
//!    transform gives every cell's distance to the nearest marked one.
//! 2. That sorts the cells: too near the surface to be hollow, wholly hollow, or on the hollow's
//!    edge. A vertical line through each column of cells tells inside from outside.
//! 3. A cell on the hollow's edge is cut in eight, and again, with exact distances to the triangles
//!    near it, down to [`FINE`] of the wall (more on a big or detailed part: [`WORK`]).
//! 4. The resin is SolidCraft's exact volume of the part less the hollow. So no error is made at the
//!    part's surface, where a grid is at its worst.
//!
//! The triangles cut the corners of a round part, so they lie a little inside it. How far, on the
//! average, is the volume they miss over their area, and the wall is measured from there.
//!
//! Provenance: `transform` is an exact distance transform on a grid, by the lower envelope of
//! parabolas, one axis after the other. The code is written for this plugin, not copied.

use crate::mesh::{Columns, Mesh};
use std::cell::Cell;

/// How far off (%) the charge is said to be, high or low. The unit tests compare it with volumes
/// worked out by hand; the most they see is under this. It is measured, not proved.
pub const TOLERANCE: u32 = 5;
/// The most cells of the coarse grid, which keeps the memory small.
const COARSE: f64 = 200_000.0;
/// The most work to spend on one measure, which keeps the time small: a triangle looked at for a
/// cell is 1, a cell is [`CELL`]. When it is spent, the measure starts again with bigger cells.
const WORK: usize = 20_000_000;
const CELL: usize = 10;
/// About the most of the smallest cells that `WORK` is enough for, on a part of few triangles.
const CELLS: f64 = 900_000.0;
/// About how many of the smallest cells are looked at for each cell's face that the surface covers.
const LAYERS: f64 = 3.5;
/// The smallest cell, as a share of the wall: what is aimed for, and the most that is accepted.
const FINE: f64 = 0.4;
const TOO_COARSE: f64 = 1.0;
/// The furthest the triangles may lie from the part, on the average, as a share of the wall.
const TOO_FAR: f64 = 0.25;
/// Half a cube's diagonal, for a side of 1.
const HALF_DIAGONAL: f64 = 0.8660254037844387;
/// No point of a triangle is further than this from its samples in `mark`, in cells.
const SAMPLED: f64 = 0.56;

/// The thinnest finished wall (mm) the dialog takes: `part_wall`'s minimum in plugin.json.
pub const MIN_WALL: f64 = 0.2;
/// The most walls measured in one go when looking for one that works.
const TRIES: usize = 4;
/// The most work to spend in all when looking for one, with what the wall asked for took. SolidCraft
/// stops a run that takes more than the `fuel` in plugin.json, so the search has to end before: the most
/// a refusal was seen to need is 18 of those 20 billion.
const SEARCH: usize = 5 * WORK;

type P = [f64; 3];

#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// No hollow is left, or less than the measure can tell from none. With a thinner wall that was
    /// measured to leave one, if the search found it: not always the thickest.
    Fills(Option<f64>),
    /// The same, and [`MIN_WALL`] was measured to leave none either: so no wall does.
    TooThin,
    /// The part is too big, or its triangles are too coarse, for so thin a wall to be measured.
    TooCoarse(Thicker),
}

/// What the walls thicker than one too thin to measure were found to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Thicker {
    /// This one can be measured, and leaves a hollow.
    Works(f64),
    /// The first that could be measured leaves no hollow.
    Fills,
    /// None that can be measured was found in a few tries.
    Unknown,
}

/// What one wall was measured to do.
enum Measured {
    /// It leaves a hollow, and takes this much resin.
    Resin(f64),
    Fills,
    /// It is too thin to measure. One this thick may not be.
    TooCoarse(f64),
    /// The search has used up [`SEARCH`].
    Stopped,
}

/// Up to a hundredth of a mm.
fn up(x: f64) -> f64 {
    (x * 100.0).ceil() / 100.0
}

/// Bigger cells than `fine`, which took all the work for the share `done` of the grid. The work goes
/// with the number of the smallest cells on the surface.
fn coarser(fine: f64, done: f64) -> f64 {
    fine * (1.2 / done.max(0.01)).sqrt().max(1.2)
}

/// How much resin (mm³) makes a wall `wall` thick inside `mesh`, whose exact volume is `volume`. A
/// refusal names a wall only when [`Part::measure`] has said that it works, as it will say again when
/// that wall is asked for.
pub fn charge(mesh: &Mesh, volume: f64, wall: f64) -> Result<f64, Refusal> {
    let part = Part::new(mesh, volume);
    match part.measure(wall, usize::MAX) {
        Measured::Resin(resin) => Ok(resin),
        Measured::Stopped => Err(Refusal::Fills(None)),
        Measured::Fills if wall <= MIN_WALL => Err(Refusal::TooThin),
        Measured::Fills => Err(part.thinner(wall)),
        Measured::TooCoarse(next) => Err(Refusal::TooCoarse(part.thicker(next.max(MIN_WALL)))),
    }
}

/// A triangle, and the ball round it: a far one is passed over by that alone.
struct Triangle {
    corners: [P; 3],
    middle: P,
    reach: f64,
}

struct Part<'a> {
    triangles: Vec<Triangle>,
    columns: Columns<'a>,
    min: P,
    size: P,
    area: f64,
    /// The part's exact volume.
    volume: f64,
    /// How far the part's surface lies outside the triangles, on the average.
    gap: f64,
    /// The work done so far, in all the measures.
    spent: Cell<usize>,
}

/// The grid's cubes, `h` wide, and which triangles pass through each.
struct Grid {
    n: [usize; 3],
    min: P,
    h: f64,
    /// Where each cell's triangles start in `through`.
    start: Vec<u32>,
    through: Vec<u32>,
}

impl Triangle {
    fn new(corners: [P; 3]) -> Self {
        let of = |pick: fn(f64, f64) -> f64| {
            [0, 1, 2].map(|i| pick(corners[0][i], pick(corners[1][i], corners[2][i])))
        };
        let (low, high) = (of(f64::min), of(f64::max));
        let middle = [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0);
        let reach = corners.iter().map(|&p| length(sub(p, middle))).fold(0.0, f64::max);
        Triangle { corners, middle, reach }
    }

    /// False only when no point of it lies within `d` of `p`.
    #[inline(always)]
    fn may_reach(&self, p: P, d: f64) -> bool {
        let way = sub(self.middle, p);
        dot(way, way) <= (d + self.reach) * (d + self.reach)
    }
}

impl<'a> Part<'a> {
    fn new(mesh: &'a Mesh, exact: f64) -> Self {
        let triangles: Vec<Triangle> =
            mesh.triangles.iter().map(|t| Triangle::new(t.map(|i| mesh.points[i]))).collect();
        let (min, max) = mesh.bounds();
        let (mut area, mut volume) = (0.0, 0.0);
        for Triangle { corners: [a, b, c], .. } in &triangles {
            let n = cross(sub(*b, *a), sub(*c, *a));
            area += dot(n, n).sqrt() / 2.0;
            volume += dot(sub(*a, min), n) / 6.0;
        }
        let gap = (exact - volume.abs()) / area;
        Part { columns: Columns::new(mesh), triangles, min, size: sub(max, min), area, volume: exact, gap, spent: Cell::new(0) }
    }

    /// What a wall does, measured with all of [`WORK`]: the same each time, unless that would take the
    /// work done so far over `budget`.
    fn measure(&self, wall: f64, budget: usize) -> Measured {
        let least = self.gap.abs() / TOO_FAR;
        if wall < least {
            return Measured::TooCoarse(up(least));
        }
        let mut fine = self.finest(wall, WORK);
        while fine <= TOO_COARSE * wall {
            if self.spent.get().saturating_add(WORK) > budget {
                return Measured::Stopped;
            }
            match self.hollow(wall - self.gap, fine, WORK) {
                Ok(hollow) => return self.resin(hollow).map_or(Measured::Fills, Measured::Resin),
                Err(done) => fine = coarser(fine, done),
            }
        }
        Measured::TooCoarse(up(fine / TOO_COARSE))
    }

    /// Looks for a wall that can be measured, from `wall` up.
    fn thicker(&self, mut wall: f64) -> Thicker {
        for _ in 0..TRIES {
            match self.measure(wall, SEARCH) {
                Measured::Resin(_) => return Thicker::Works(wall),
                Measured::Fills => return Thicker::Fills,
                Measured::TooCoarse(next) => wall = next.max(up(1.1 * wall)),
                Measured::Stopped => break,
            }
        }
        Thicker::Unknown
    }

    /// Looks for a wall that leaves a hollow, near the thickest, when `wall` leaves none.
    fn thinner(&self, wall: f64) -> Refusal {
        // Halve down to the thickest on a coarser grid, then make sure of it.
        let half = self.size.iter().fold(wall, |a, x| a.min(x / 2.0));
        let (mut low, mut high) = (0.0, half);
        let mut fine = 0.0;
        for _ in 0..8 {
            let t = (low + high) / 2.0;
            let mut used = self.finest(t, WORK / 8).max(fine);
            let hollow = loop {
                match self.hollow(t - self.gap, used, WORK / 8) {
                    Ok(hollow) => break hollow,
                    Err(done) => used = coarser(used, done),
                }
            };
            if self.resin(hollow).is_some() { low = t } else { high = t }
            // What was too fine once is not tried again.
            if used > FINE * t {
                fine = used;
            }
        }
        let down = |x: f64| {
            let to = if x >= 1.0 { 10.0 } else { 100.0 };
            (x * to).floor() / to
        };
        let mut most = down(low);
        // The thinnest wall known to leave none: half the part's least size always does.
        let mut fills = half;
        for _ in 0..TRIES {
            if most < MIN_WALL {
                break;
            }
            match self.measure(most, SEARCH) {
                Measured::Resin(_) => return Refusal::Fills(Some(most)),
                Measured::Fills => fills = most,
                Measured::TooCoarse(_) | Measured::Stopped => break,
            }
            most = down(0.97 * most);
        }
        // The coarser grid can miss a thin hollow altogether: start from the thinnest wall there is, or
        // that can be measured.
        let mut least = MIN_WALL;
        for _ in 0..TRIES {
            if least >= fills && least > MIN_WALL {
                break;
            }
            match self.measure(least, SEARCH) {
                Measured::Resin(_) => return Refusal::Fills(Some(self.thickest(least, fills))),
                Measured::Fills if least <= MIN_WALL => return Refusal::TooThin,
                Measured::Fills | Measured::Stopped => break,
                Measured::TooCoarse(next) => least = next.max(up(1.1 * least)),
            }
        }
        Refusal::Fills(None)
    }

    /// The thickest of a few walls measured between `works`, which leaves a hollow, and `fills`.
    fn thickest(&self, mut works: f64, mut fills: f64) -> f64 {
        for _ in 0..TRIES {
            let t = ((works + fills) * 50.0).floor() / 100.0;
            if t <= works {
                break;
            }
            match self.measure(t, SEARCH) {
                Measured::Resin(_) => works = t,
                Measured::Stopped => break,
                _ => fills = t,
            }
        }
        works
    }

    /// The smallest cells to start with, for a measure that takes about `work` at the most.
    fn finest(&self, wall: f64, work: usize) -> f64 {
        let cells = CELLS * work as f64 / WORK as f64;
        (FINE * wall).max((self.area * LAYERS / cells).sqrt())
    }

    /// The resin, or None when the hollow is less than [`TOLERANCE`] of it, or none.
    fn resin(&self, hollow: f64) -> Option<f64> {
        let resin = self.volume - hollow;
        (hollow > f64::from(TOLERANCE) / 100.0 * resin).then_some(resin)
    }

    /// The volume further than `wall` inside the triangles, with the smallest cells `fine` wide. When
    /// that takes more than `work`, the share of the grid that was done.
    fn hollow(&self, wall: f64, fine: f64, work: usize) -> Result<f64, f64> {
        let mut levels = 2;
        let grid = loop {
            let h = fine * f64::from(1 << levels);
            // Off the part's corner by an odd share of a cell, another on each axis, so that lines
            // through the cells' middles do not run along its faces and edges.
            let n = self.size.map(|s| (s / h).ceil() as usize + 1);
            if n.iter().map(|&n| n as f64).product::<f64>() <= COARSE {
                let min = [0, 1, 2].map(|i| self.min[i] - h * [0.3137, 0.3671, 0.4159][i]);
                break self.mark(n, min, h);
            }
            levels += 1;
        };
        let h = grid.h;
        let far = transform(&grid);
        let mut edge = Edge { part: self, wall, fine, found: Vec::new(), work: 0, hollow: 0.0 };
        let mut seen = vec![0u32; self.triangles.len()];
        let half = HALF_DIAGONAL * h;
        let reach = wall + fine / 2.0;
        for i in 0..grid.n[0] {
            for j in 0..grid.n[1] {
                let at = |k: usize| [0, 1, 2].map(|a| grid.min[a] + ([i, j, k][a] as f64 + 0.5) * h);
                let runs = self.columns.runs(at(0)[0], at(0)[1]);
                if runs.is_empty() && self.beside(&grid, i, j) {
                    continue;
                }
                for k in 0..grid.n[2] {
                    let c = at(k);
                    let inside = runs.iter().any(|r| r.0 <= c[2] && c[2] <= r.1);
                    // A marked cell's middle is within half a diagonal of the surface, and the
                    // surface within that and `SAMPLED` of a marked cell's middle.
                    let d = f64::from(far[grid.index([i, j, k])]).sqrt() * h;
                    let (most, least) = (d + half, d - half - SAMPLED * h);
                    if most + half <= wall - fine / 2.0 {
                        continue;
                    }
                    if least >= reach + half {
                        if inside {
                            edge.hollow += h * h * h;
                        }
                        continue;
                    }
                    edge.found.clear();
                    let within = (most + 2.0 * half).min(reach + half);
                    edge.work += grid.near([i, j, k], within, &mut seen, &mut edge.found);
                    let all = 0..edge.found.len();
                    edge.cell(c, h, inside, all);
                    if edge.work > work {
                        self.spent.set(self.spent.get() + edge.work);
                        return Err((i as f64 + j as f64 / grid.n[1] as f64) / grid.n[0] as f64);
                    }
                }
            }
        }
        self.spent.set(self.spent.get() + edge.work);
        Ok(edge.hollow)
    }

    /// Whether a column that misses the part is so far from it that none of its cells reaches in.
    fn beside(&self, grid: &Grid, i: usize, j: usize) -> bool {
        let n = grid.n;
        let near = |x: usize, most: usize| x.saturating_sub(1)..(x + 2).min(most);
        !near(i, n[0]).any(|i| {
            near(j, n[1]).any(|j| {
                let c = grid.index([i, j, 0]);
                grid.start[c] != grid.start[c + n[2]]
            })
        })
    }

    /// The grid, with each triangle written down in the cells it passes: found from points on it at
    /// most half a cell apart, so a cell it only clips can be missed, by [`SAMPLED`] at most.
    fn mark(&self, n: [usize; 3], min: P, h: f64) -> Grid {
        let mut grid = Grid { n, min, h, start: Vec::new(), through: Vec::new() };
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for (t, Triangle { corners, .. }) in self.triangles.iter().enumerate() {
            // Rows along the longest edge, up to the corner over it.
            let long = |k: usize| {
                let e = sub(corners[(k + 1) % 3], corners[k]);
                dot(e, e).sqrt()
            };
            let k = (0..3).max_by(|&a, &b| long(a).total_cmp(&long(b))).unwrap_or(0);
            let [a, b, c] = [0, 1, 2].map(|i| corners[(k + i) % 3]);
            let length = long(k);
            if length == 0.0 {
                continue;
            }
            let up = cross(sub(b, a), sub(c, a));
            let rows = (dot(up, up).sqrt() / length / (0.5 * h)).ceil().max(1.0);
            for row in 0..=rows as usize {
                let f = row as f64 / rows;
                let steps = (length * (1.0 - f) / (0.5 * h)).ceil().max(1.0);
                for step in 0..=steps as usize {
                    let g = step as f64 / steps * (1.0 - f);
                    let cell = [0, 1, 2].map(|i| {
                        let x = a[i] + g * (b[i] - a[i]) + f * (c[i] - a[i]);
                        (((x - min[i]) / h).max(0.0) as usize).min(n[i] - 1)
                    });
                    let pair = (grid.index(cell) as u32, t as u32);
                    if pairs.last() != Some(&pair) {
                        pairs.push(pair);
                    }
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        grid.start = vec![0; n[0] * n[1] * n[2] + 1];
        for p in &pairs {
            grid.start[p.0 as usize + 1] += 1;
        }
        for i in 1..grid.start.len() {
            grid.start[i] += grid.start[i - 1];
        }
        grid.through = pairs.into_iter().map(|p| p.1).collect();
        grid
    }
}

impl Grid {
    fn index(&self, c: [usize; 3]) -> usize {
        (c[0] * self.n[1] + c[1]) * self.n[2] + c[2]
    }

    /// The triangles that may come within `r` of a cell's middle, each once: `seen` has the last cell
    /// that each was found for. Returns how many were looked at.
    fn near(&self, c: [usize; 3], r: f64, seen: &mut [u32], found: &mut Vec<u32>) -> usize {
        let mut looked = 0;
        let this = self.index(c) as u32 + 1;
        let r = r / self.h + HALF_DIAGONAL + SAMPLED;
        let range = |i: usize| c[i].saturating_sub(r as usize)..(c[i] + r as usize + 1).min(self.n[i]);
        for i in range(0) {
            for j in range(1) {
                let across = (i as f64 - c[0] as f64).powi(2) + (j as f64 - c[1] as f64).powi(2);
                if across > r * r {
                    continue;
                }
                let along = (r * r - across).sqrt() as usize;
                // The cells of a column lie side by side, so their triangles do too.
                let from = self.index([i, j, c[2].saturating_sub(along)]);
                let to = self.index([i, j, (c[2] + along).min(self.n[2] - 1)]) + 1;
                let (from, to) = (self.start[from] as usize, self.start[to] as usize);
                looked += 1 + to - from;
                for &t in &self.through[from..to] {
                    if seen[t as usize] != this {
                        seen[t as usize] = this;
                        found.push(t);
                    }
                }
            }
        }
        looked
    }
}

/// The squared distance, in cells, from each cell's middle to the nearest one the surface passes.
fn transform(grid: &Grid) -> Vec<f32> {
    let n = grid.n;
    let mut d: Vec<f32> =
        grid.start.windows(2).map(|w| if w[0] < w[1] { 0.0 } else { f32::INFINITY }).collect();
    let longest = n.into_iter().max().unwrap_or(0);
    let mut line = vec![0.0f64; longest];
    let mut lowest: Vec<(usize, f64)> = Vec::with_capacity(longest);
    let step = [n[1] * n[2], n[2], 1];
    for axis in [2, 1, 0] {
        let (p, q) = ((axis + 1) % 3, (axis + 2) % 3);
        for a in 0..n[p] {
            for b in 0..n[q] {
                let first = a * step[p] + b * step[q];
                for i in 0..n[axis] {
                    line[i] = f64::from(d[first + i * step[axis]]);
                }
                // The parabolas x -> (x - i)² + line[i] that are lowest somewhere, and from where on.
                lowest.clear();
                for i in 0..n[axis] {
                    if line[i].is_infinite() {
                        continue;
                    }
                    let mut from = f64::NEG_INFINITY;
                    while let Some(&(j, since)) = lowest.last() {
                        let (x, y) = (i as f64, j as f64);
                        from = (line[i] + x * x - line[j] - y * y) / (2.0 * (x - y));
                        if from > since {
                            break;
                        }
                        lowest.pop();
                        from = f64::NEG_INFINITY;
                    }
                    lowest.push((i, from));
                }
                let mut k = 0;
                for i in 0..n[axis] {
                    while k + 1 < lowest.len() && lowest[k + 1].1 <= i as f64 {
                        k += 1;
                    }
                    if let Some(&(j, _)) = lowest.get(k) {
                        d[first + i * step[axis]] = ((i as f64 - j as f64).powi(2) + line[j]) as f32;
                    }
                }
            }
        }
    }
    d
}

/// Adds up the hollow in the cells its edge passes through.
struct Edge<'a> {
    part: &'a Part<'a>,
    wall: f64,
    fine: f64,
    /// The triangles that can be the nearest one, for the cell and the bigger ones it is cut from.
    found: Vec<u32>,
    /// See [`WORK`].
    work: usize,
    hollow: f64,
}

impl Edge<'_> {
    /// The share of a smallest cell past the wall, as if the hollow's edge crossed it squarely. In a
    /// thin hollow a second edge can cross it from the other side, and takes its own share.
    fn share(&self, c: P, d: f64, h: f64, from: std::ops::Range<usize>) -> f64 {
        let past = |d: f64| ((d - self.wall) / h + 0.5).clamp(0.0, 1.0);
        if past(d) == 0.0 || past(d) == 1.0 {
            return past(d);
        }
        // The ways to those near enough to take a share.
        let mut ways = Vec::new();
        for &t in &self.found[from] {
            let triangle = &self.part.triangles[t as usize];
            if triangle.may_reach(c, self.wall + h / 2.0) {
                let way = nearest(&triangle.corners, c);
                ways.push((way, length(way)));
            }
        }
        let first = ways.iter().find(|w| w.1 == d).map_or([0.0; 3], |w| w.0);
        // The nearest of those more than 120 degrees round from the first.
        let across = ways
            .iter()
            .filter(|w| dot(w.0, first) < -0.5 * d * w.1)
            .map(|w| w.1)
            .fold(f64::INFINITY, f64::min);
        (past(d) + past(across) - 1.0).max(0.0)
    }

    /// The hollow in the cell `h` wide round `c`, to whose points the nearest triangle is among
    /// `from` in `found` (or is too far to matter).
    fn cell(&mut self, c: P, h: f64, inside: bool, from: std::ops::Range<usize>) {
        let half = HALF_DIAGONAL * h;
        let first = self.found.len();
        self.work += from.len() + CELL;
        let mut d = f64::INFINITY;
        for i in from.clone() {
            let triangle = &self.part.triangles[self.found[i] as usize];
            if triangle.may_reach(c, d) {
                d = d.min(length(nearest(&triangle.corners, c)));
            }
        }
        if d + half <= self.wall - self.fine / 2.0 {
            return;
        }
        if h < 1.5 * self.fine {
            if inside {
                self.hollow += self.share(c, d, h, from) * h * h * h;
            }
            return;
        }
        // The surface does not come into the cell: it is all inside or all outside.
        if d > half {
            if !inside {
                return;
            }
            if d - half >= self.wall + self.fine / 2.0 {
                self.hollow += h * h * h;
                return;
            }
        }
        let keep = (d + 2.0 * half).min(self.wall + self.fine / 2.0 + half);
        for i in from {
            let t = self.found[i];
            let triangle = &self.part.triangles[t as usize];
            // For a small one its ball says enough.
            if triangle.may_reach(c, keep)
                && (triangle.reach < half || length(nearest(&triangle.corners, c)) <= keep)
            {
                self.found.push(t);
            }
        }
        let last = self.found.len();
        for k in 0..8 {
            let to = [0, 1, 2].map(|i| c[i] + if k >> i & 1 == 0 { -h / 4.0 } else { h / 4.0 });
            // On the way to the smaller cell's middle, each triangle crossed changes sides.
            let crossed = if d > half / 2.0 {
                0
            } else {
                (first..last)
                    .filter(|&i| crosses(&self.part.triangles[self.found[i] as usize].corners, c, to))
                    .count()
            };
            self.cell(to, h / 2.0, inside ^ (crossed % 2 == 1), first..last);
        }
        self.found.truncate(first);
    }
}

/// The way from `p` to the nearest point of a triangle.
fn nearest(&[a, b, c]: &[P; 3], p: P) -> P {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d11, d12, d22) = (dot(ab, ab), dot(ab, ac), dot(ac, ac));
    let (e1, e2) = (dot(ap, ab), dot(ap, ac));
    // Where the point's foot on the plane lies, in shares of the two edges (times `det`). A sliver
    // has no plane worth the name: its edges are near enough.
    let det = d11 * d22 - d12 * d12;
    let (u, v) = (e1 * d22 - e2 * d12, e2 * d11 - e1 * d12);
    if det > 1e-12 * d11 * d22 && u >= 0.0 && v >= 0.0 && u + v <= det {
        let n = cross(ab, ac);
        let off = -dot(ap, n) / det;
        return [off * n[0], off * n[1], off * n[2]];
    }
    let (bc, bp) = (sub(c, b), sub(p, b));
    let mut best = to_edge(ap, ab, e1, d11);
    for way in [to_edge(ap, ac, e2, d22), to_edge(bp, bc, dot(bp, bc), dot(bc, bc))] {
        if dot(way, way) < dot(best, best) {
            best = way;
        }
    }
    best
}

/// The way to the nearest point of an edge from a point `x` off its start. The edge goes `way`,
/// `long` is its length squared, and `along` is `x` times `way`.
#[inline(always)]
fn to_edge(x: P, way: P, along: f64, long: f64) -> P {
    let t = if along <= 0.0 {
        0.0
    } else if along >= long {
        1.0
    } else {
        along / long
    };
    [t * way[0] - x[0], t * way[1] - x[1], t * way[2] - x[2]]
}

/// Whether the way from `p` to `q` goes through a triangle.
fn crosses(&[a, b, c]: &[P; 3], p: P, q: P) -> bool {
    let n = cross(sub(b, a), sub(c, a));
    let (s, e) = (dot(n, sub(p, a)), dot(n, sub(q, a)));
    if (s < 0.0) == (e < 0.0) {
        return false;
    }
    let way = sub(q, p);
    let side = |from: P, to: P| dot(way, cross(sub(from, p), sub(to, p))) >= 0.0;
    let first = side(a, b);
    side(b, c) == first && side(c, a) == first
}

#[inline(always)]
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline(always)]
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline(always)]
fn length(a: P) -> f64 {
    dot(a, a).sqrt()
}
#[inline(always)]
fn cross(a: P, b: P) -> P {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;
    use std::f64::consts::{PI, TAU};

    fn cube(x: f64) -> f64 {
        x * x * x
    }

    /// A closed solid of revolution about Z from its outline's (radius, height) points, bottom to
    /// top, with flat sides that stay within `sag` of the round.
    fn turned(outline: &[(f64, f64)], sag: f64) -> Mesh {
        let r = outline.iter().map(|p| p.0).fold(0.0, f64::max);
        let n = ((PI / (1.0 - sag / r).acos()).ceil() as usize).max(8);
        let ring = |&(r, z): &(f64, f64)| {
            (0..n).map(move |i| {
                let a = TAU * i as f64 / n as f64;
                [r * a.cos(), r * a.sin(), z]
            })
        };
        let mut points: Vec<P> = outline.iter().flat_map(ring).collect();
        let (first, last) = (outline[0], outline[outline.len() - 1]);
        points.extend([[0.0, 0.0, first.1], [0.0, 0.0, last.1]]);
        let (foot, head) = (points.len() - 2, points.len() - 1);
        let top = (outline.len() - 1) * n;
        let mut triangles = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            triangles.extend([[foot, j, i], [head, top + i, top + j]]);
            for k in 0..outline.len() - 1 {
                let (a, b) = (k * n, (k + 1) * n);
                triangles.extend([[a + i, a + j, b + j], [a + i, b + j, b + i]]);
            }
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn ball(r: f64, sag: f64) -> Mesh {
        let n = (PI / 2.0 / (1.0 - sag / r).acos()).ceil() as usize * 2;
        let outline: Vec<_> = (0..=n)
            .map(|i| PI * i as f64 / n as f64)
            .map(|a| (r * a.sin(), -r * a.cos()))
            .collect();
        turned(&outline, sag)
    }

    /// A block standing in the middle of a square plate, both from Z 0, as one closed surface.
    fn block_on_plate(plate: f64, thick: f64, block: f64, height: f64) -> Mesh {
        let (a, b) = ((plate - block) / 2.0, (plate + block) / 2.0);
        let square = |lo: f64, hi: f64, z: f64| [[lo, lo, z], [hi, lo, z], [hi, hi, z], [lo, hi, z]];
        let points = [
            square(0.0, plate, 0.0),
            square(0.0, plate, thick),
            square(a, b, thick),
            square(a, b, height),
        ]
        .concat();
        let mut triangles = vec![[0, 2, 1], [0, 3, 2], [12, 13, 14], [12, 14, 15]];
        for ring in 0..3 {
            for i in 0..4 {
                let (p, q) = (4 * ring + i, 4 * ring + (i + 1) % 4);
                triangles.extend([[p, q, q + 4], [p, q + 4, p + 4]]);
            }
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    /// A 30 mm cube with six round pins of radius `r`, `long` mm, on its top, 10 mm apart.
    fn cube_with_pins(r: f64, long: f64) -> Mesh {
        let mut m = cuboid([0.0; 3], [30.0; 3]);
        // The cube's top (its 3rd and 4th triangles) is made again round the pins.
        m.triangles.drain(2..4);
        let mut add = |corners: &[P]| {
            let k = m.points.len();
            m.points.extend_from_slice(corners);
            for i in 1..corners.len() - 1 {
                m.triangles.push([k, k + i, k + i + 1]);
            }
        };
        let n = 32;
        for x in 0..3 {
            for y in 0..2 {
                let c = [5.0 + 10.0 * x as f64, 5.0 + 10.0 * y as f64];
                for i in 0..n {
                    let at = |i: usize, r: f64, z: f64| {
                        let a = TAU * i as f64 / n as f64;
                        [c[0] + r * a.cos(), c[1] + r * a.sin(), z]
                    };
                    // The same way out as far as the 10 mm square round the pin.
                    let out = |i: usize| {
                        let a = TAU * i as f64 / n as f64;
                        at(i, 5.0 / a.cos().abs().max(a.sin().abs()), 30.0)
                    };
                    let (p, q, up) = (at(i, r, 30.0), at(i + 1, r, 30.0), 30.0 + long);
                    add(&[p, out(i), out(i + 1), q]);
                    add(&[p, q, at(i + 1, r, up), at(i, r, up)]);
                    add(&[at(i, r, up), at(i + 1, r, up), [c[0], c[1], up]]);
                }
            }
        }
        add(&[[0.0, 20.0, 30.0], [30.0, 20.0, 30.0], [30.0, 30.0, 30.0], [0.0, 30.0, 30.0]]);
        m
    }

    /// An L, 40 x 40 mm less its 20 x 20 corner, 30 mm deep.
    fn l_block() -> Mesh {
        let outline =
            [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [20.0, 20.0], [20.0, 40.0], [0.0, 40.0]];
        let points =
            [0.0, 30.0].iter().flat_map(|&z| outline.iter().map(move |p| [p[0], p[1], z])).collect();
        let mut triangles = Vec::new();
        for [a, b, c] in [[3, 0, 1], [3, 1, 2], [3, 4, 5], [3, 5, 0]] {
            triangles.extend([[a, c, b], [a + 6, b + 6, c + 6]]);
        }
        for i in 0..6 {
            let j = (i + 1) % 6;
            triangles.extend([[i, j, j + 6], [i, j + 6, i + 6]]);
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    /// The mesh turned about X by `a` and then about Z by `b` degrees.
    fn aslant(mesh: &Mesh, a: f64, b: f64) -> Mesh {
        let ((sa, ca), (sb, cb)) = (a.to_radians().sin_cos(), b.to_radians().sin_cos());
        let mut m = mesh.clone();
        m.place(&[[cb, -sb * ca, sb * sa, 0.0], [sb, cb * ca, -cb * sa, 0.0], [0.0, sa, ca, 0.0]]);
        m
    }

    /// A shape, its volume, and its hollow for a wall, by hand (0 when the wall fills it).
    type Shape = (&'static str, Mesh, f64, Box<dyn Fn(f64) -> f64 + Send>);

    fn shapes() -> Vec<Shape> {
        let block = |a: f64, b: f64, c: f64| {
            move |t: f64| [a, b, c].iter().map(|x| (x - 2.0 * t).max(0.0)).product::<f64>()
        };
        // A cube on a square plate, both from Z 0.
        let on_plate = |plate: f64, thick: f64, a: f64| {
            move |t: f64| {
                let inside = (thick - 2.0 * t).max(0.0);
                (plate - 2.0 * t).powi(2) * inside + (a - 2.0 * t).powi(2) * (a - 2.0 * t - inside)
            }
        };
        let cylinder = |r: f64, l: f64| {
            move |t: f64| PI * (r - t).max(0.0).powi(2) * (l - 2.0 * t).max(0.0)
        };
        let round = |r: f64| 4.0 / 3.0 * PI * cube(r);
        // A cone's hollow is the same cone, smaller: it is gone when the wall is the radius of the
        // ball that fits in, r h / (r + slant).
        let cone = |r: f64, h: f64| {
            let fits = r * h / (r + r.hypot(h));
            move |t: f64| PI * r * r * h / 3.0 * cube((1.0 - t / fits).max(0.0))
        };
        let frustum = |a: f64, b: f64, h: f64| PI * h / 3.0 * (a * a + a * b + b * b);
        // A taper's hollow has the same slope, `t` in from the side and from both ends.
        let taper = move |a: f64, b: f64, h: f64| {
            move |t: f64| {
                let slope = (b - a) / h;
                let side = t * 1f64.hypot(slope);
                frustum(a + slope * t - side, b - slope * t - side, h - 2.0 * t)
            }
        };
        vec![
            ("plain block", cuboid([0.0; 3], [30.0, 20.0, 10.0]), 6000.0, Box::new(block(30.0, 20.0, 10.0))),
            ("box 20 x 30 x 40", cuboid([0.0; 3], [20.0, 30.0, 40.0]), 24000.0, Box::new(block(20.0, 30.0, 40.0))),
            ("ball 30", ball(15.0, 0.05), round(15.0), Box::new(move |t| round((15.0 - t).max(0.0)))),
            ("ball 80", ball(40.0, 0.08), round(40.0), Box::new(move |t| round((40.0 - t).max(0.0)))),
            // A plate or a pin fills when it is under two walls thick. The hollow is a little wider where
            // the block meets the plate (some 10 mm³ in all with a 2 mm wall), left out here.
            ("block on a 3 mm plate", block_on_plate(80.0, 3.0, 30.0, 30.0), 43500.0, Box::new(on_plate(80.0, 3.0, 30.0))),
            ("cube on a 2 mm plate", block_on_plate(100.0, 2.0, 40.0, 40.0), 80800.0, Box::new(on_plate(100.0, 2.0, 40.0))),
            // The hollow bulges a few mm³ under the pins, left out here.
            ("cube with six pins", cube_with_pins(1.0, 100.0), 27000.0 + 600.0 * PI, Box::new(|t| cube(30.0 - 2.0 * t) + 600.0 * PI * (1.0 - t).max(0.0).powi(2))),
            ("cylinder 40 x 60", turned(&[(20.0, 0.0), (20.0, 60.0)], 0.06), PI * 24000.0, Box::new(cylinder(20.0, 60.0))),
            ("rod 20 x 100", turned(&[(10.0, 0.0), (10.0, 100.0)], 0.1), PI * 10000.0, Box::new(cylinder(10.0, 100.0))),
            ("rod 4 x 100", turned(&[(2.0, 0.0), (2.0, 100.0)], 0.1), PI * 400.0, Box::new(cylinder(2.0, 100.0))),
            ("disc 60 x 8", turned(&[(30.0, 0.0), (30.0, 8.0)], 0.06), PI * 7200.0, Box::new(cylinder(30.0, 8.0))),
            ("cone 40 x 40", turned(&[(20.0, 0.0), (0.0, 40.0)], 0.05), PI * 16000.0 / 3.0, Box::new(cone(20.0, 40.0))),
            ("thin cone 100 x 2", turned(&[(50.0, 0.0), (0.0, 2.0)], 0.1), PI * 5000.0 / 3.0, Box::new(cone(50.0, 2.0))),
            ("taper 40 to 24 x 50", turned(&[(20.0, 0.0), (12.0, 50.0)], 0.05), frustum(20.0, 12.0, 50.0), Box::new(taper(20.0, 12.0, 50.0))),
            // The hollow keeps `t` from the inside corner, so it goes round it.
            ("L block", l_block(), 36000.0, Box::new(|t| {
                ((40.0 - 2.0 * t).powi(2) - 400.0 + (1.0 - PI / 4.0) * t * t) * (30.0 - 2.0 * t)
            })),
            ("cube 300", cuboid([0.0; 3], [300.0; 3]), cube(300.0), Box::new(block(300.0, 300.0, 300.0))),
            ("ball 300", ball(150.0, 0.2), round(150.0), Box::new(move |t| round((150.0 - t).max(0.0)))),
            ("slab 300 x 300 x 6", cuboid([0.0; 3], [300.0, 300.0, 6.0]), 540000.0, Box::new(block(300.0, 300.0, 6.0))),
        ]
    }

    /// The most the charge is off (%), high or low, and how many were measured, for one shape.
    fn most_off((name, mesh, volume, hollow): Shape) -> (f64, usize) {
        let (mut most, mut count, mut refused) = ((0.0f64, String::new()), 0, String::new());
        for wall in [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0] {
            let ways = [(0.0, 0.0), (35.0, 45.0), (90.0, 0.0), (17.0, 71.0)];
            // The big ones take the longest: two ways are enough.
            for &(a, b) in &ways[..if volume > 5e5 { 2 } else { 4 }] {
                let left = hollow(wall);
                let by_hand = volume - left;
                let what = format!("{name}, {wall} mm wall, turned {a} and {b}");
                match charge(&aslant(&mesh, a, b), volume, wall) {
                    Ok(resin) => {
                        assert!(left > 0.0, "{what}: {resin} of a part that fills");
                        let off = 100.0 * (resin / by_hand - 1.0);
                        count += 1;
                        if off.abs() > most.0.abs() {
                            most = (off, what);
                        }
                    }
                    // Refused with no hollow, or one near the 5 % where it is called none.
                    Err(Refusal::Fills(best)) => {
                        assert!(left < 0.08 * by_hand, "{what}: refused with {left} left");
                        let best = best.unwrap_or_else(|| panic!("{what}: no wall given"));
                        assert!(best < wall && hollow(best) > 0.0, "{what}: {best}");
                        refused = format!(", {best} mm given instead");
                    }
                    Err(Refusal::TooCoarse(Thicker::Works(works))) => {
                        assert!(works > wall && works < 2.0, "{what}: {works}");
                        refused = format!(", too thin to measure under {works} mm");
                    }
                    Err(other) => panic!("{what}: {other:?}"),
                }
            }
        }
        println!("{:+.2} % at most in {count}{refused} ({})", most.0, most.1);
        (most.0.abs(), count)
    }

    /// Prints what the README's tolerance is taken from: `cargo test measured -- --nocapture`.
    #[test]
    fn the_measured_charge_is_within_the_tolerance_of_the_volumes_by_hand() {
        let runs: Vec<_> =
            shapes().into_iter().map(|s| std::thread::spawn(move || most_off(s))).collect();
        let (mut most, mut count) = (0.0f64, 0);
        for run in runs {
            let (off, n) = run.join().unwrap();
            (most, count) = (most.max(off), count + n);
        }
        println!("the most in {count}: {most:.2} %");
        assert!(count > 300 && most < f64::from(TOLERANCE), "{most} %");
    }

    /// The wall a refusal names, after asking for that wall too: it has to work.
    fn named(mesh: &Mesh, volume: f64, wall: f64) -> f64 {
        let works = match charge(mesh, volume, wall) {
            Err(Refusal::Fills(Some(works))) if works < wall => works,
            Err(Refusal::TooCoarse(Thicker::Works(works))) if works > wall => works,
            other => panic!("{wall} mm: {other:?}"),
        };
        assert!(works >= MIN_WALL && (works * 100.0).round() / 100.0 == works, "{works}");
        assert!(charge(mesh, volume, works).is_ok(), "{wall} mm: {works} mm was named, and does not work");
        works
    }

    #[test]
    fn a_wall_that_a_refusal_names_works() {
        // Walls from 0.85 to 0.9 mm can be measured and leave a hollow; the coarser grid sees none.
        let sheet = cuboid([0.0; 3], [300.0, 300.0, 1.9]);
        let works = named(&sheet, 171_000.0, 2.0);
        assert!((0.85..=0.9).contains(&works), "{works}");
        named(&sheet, 171_000.0, 0.2);
        named(&cuboid([0.0; 3], [300.0; 3]), 2.7e7, 0.2);
        named(&ball(15.0, 0.2), 4500.0 * PI, 0.2);
        for thick in [0.8, 1.5, 3.0, 10.0] {
            named(&cuboid([0.0; 3], [40.0, 30.0, thick]), 1200.0 * thick, 20.0);
        }
    }

    #[test]
    fn a_part_is_called_too_thin_only_when_the_thinnest_wall_was_measured() {
        // 10 x 10 x 0.4 mm: 0.2 mm fills it.
        let small = cuboid([0.0; 3], [10.0, 10.0, 0.4]);
        for wall in [2.0, 0.2] {
            assert_eq!(charge(&small, 40.0, wall), Err(Refusal::TooThin));
        }
        // 300 x 300 x 0.6 mm: 0.2 mm would leave a hollow, and can't be measured.
        let wide = cuboid([0.0; 3], [300.0, 300.0, 0.6]);
        assert_eq!(charge(&wide, 54_000.0, 2.0), Err(Refusal::Fills(None)));
        assert_eq!(charge(&wide, 54_000.0, 0.2), Err(Refusal::TooCoarse(Thicker::Fills)));
    }
}
