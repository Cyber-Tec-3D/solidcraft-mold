//! The support shell: a rigid cradle that holds a cured silicone mold on its own, after the
//! mother mold comes off.
//!
//! The shell is built around the silicone body (and any attached inserts picked with it) in the
//! pour-side frame: `u`, `v` across and `w` toward the pour side. The floor is opposite the pour
//! side, the walls stop open at the pour side, and the pocket follows the silicone's real outer
//! shape (interior holes filled) with a clearance.
//!
//! `fit: auto` tries the steps in order: a one-piece tight pocket when the silicone drops straight
//! into it; a one-piece silhouette cradle (straight walls from the largest outline) when that
//! would lock; and a two-piece split shell when the silhouette would be too loose. The split
//! plane is the most balanced flat plane square to X, Y or Z where every slice of the solid outer
//! hull stays within the pocket clearance as each half slides off (off-centre when that is what
//! lets a tapered or rounded shape release).
//!
//! All geometry is worked out from the combined mesh and the options before the first edit, so an
//! over-budget or impossible request is refused without changing the design.

use crate::casting::{flag, num};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::outline;
use crate::plan::{self, Bounds, Frame};
use crate::ports::Direction;
use crate::silicone_mold::OutlineDensity;
use serde_json::{Value, json};
use std::collections::VecDeque;

const CHECK_SLICES: usize = 24;
const SHELL_COLOUR: &str = "#6fa8dc";
const SHELL_A_COLOUR: &str = "#5b8def";
const SHELL_B_COLOUR: &str = "#e8a33d";
const PART_MM3_PER_ML: f64 = 1000.0;
const PLA_G_CM3: f64 = 1.24;
/// A tight pocket must rise at least this share of the assembly's height to be useful.
const MIN_TIGHT_FRACTION: f64 = 0.25;
/// For `fit: auto`: a silhouette cradle is "too loose" when some slice fills less than this
/// share of the silhouette outline; then the split shell is tried instead. Ninety percent keeps
/// one-piece silhouettes only when they nearly match the form (for example a prism with a small
/// cap rounding); more than a tenth of a slice left empty asks for a form-fit split.
const LOOSE_SHARE: f64 = 0.90;
const NOTCH_DIAMETER: f64 = 8.0;
const RIB_THICKNESS: f64 = 2.5;
const RIB_SPACING: f64 = 35.0;
const HEAVY_VOLUME_MM3: f64 = 150_000.0;
const HEAVY_SPAN_MM: f64 = 120.0;

/// How the pocket is fitted to the silicone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Tight when it drops in; silhouette when that locks; split when silhouette is too loose.
    Auto,
    /// One-piece form-fit pocket; refuses a locked shape.
    Form,
    /// One-piece straight-walled cradle from the largest outline.
    Silhouette,
    /// Two-piece form-fit shell split along a pull axis.
    Split,
}

/// External stiffening ribs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ribs {
    Auto,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub body: Vec<String>,
    pub inserts: Vec<String>,
    pub pour_from: Direction,
    pub fit: Fit,
    pub outline_density: OutlineDensity,
    pub clearance: f64,
    pub shell_wall: f64,
    pub base_thickness: f64,
    pub foot_margin: f64,
    pub notch: bool,
    pub ribs: Ribs,
    pub split_pull: Option<usize>,
    pub keys: bool,
    pub key_diameter: f64,
    pub key_clearance: f64,
    pub bolts: bool,
    pub bolt_diameter: f64,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let fit = match p.get("fit").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Fit::Auto,
            "form" => Fit::Form,
            "silhouette" => Fit::Silhouette,
            "split" => Fit::Split,
            other => return Err(invalid("fit", format!("`{other}` is not auto, form, silhouette or split"))),
        };
        let outline_density = match p.get("outline_density").and_then(Value::as_str).unwrap_or("standard") {
            "standard" => OutlineDensity::Standard,
            "high" => OutlineDensity::High,
            other => return Err(invalid("outline_density", format!("`{other}` is not standard or high"))),
        };
        let pour_from = match p.get("pour_from").and_then(Value::as_str) {
            None => Direction::TOP,
            Some(s) => Direction::parse(s).ok_or_else(|| invalid("pour_from", format!("`{s}` is not one of -X, +X, -Y, +Y, -Z, +Z")))?,
        };
        let clearance = num(p, "clearance", 0.3);
        if !(clearance.is_finite() && (0.1..=1.0).contains(&clearance)) {
            return Err(invalid("clearance", "must be between 0.1 and 1 mm"));
        }
        let shell_wall = num(p, "shell_wall", 3.0);
        if !(shell_wall.is_finite() && (2.0..=6.0).contains(&shell_wall)) {
            return Err(invalid("shell_wall", "must be between 2 and 6 mm"));
        }
        let base_thickness = num(p, "base_thickness", 3.0);
        if !(base_thickness.is_finite() && (2.0..=6.0).contains(&base_thickness)) {
            return Err(invalid("base_thickness", "must be between 2 and 6 mm"));
        }
        let foot_margin = num(p, "foot_margin", 4.0);
        if !(foot_margin.is_finite() && (0.0..=20.0).contains(&foot_margin)) {
            return Err(invalid("foot_margin", "must be between 0 and 20 mm"));
        }
        let ribs = match p.get("ribs").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Ribs::Auto,
            "on" => Ribs::On,
            "off" => Ribs::Off,
            other => return Err(invalid("ribs", format!("`{other}` is not auto, on or off"))),
        };
        let split_pull = match p.get("split_pull").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => None,
            "X" => Some(0),
            "Y" => Some(1),
            "Z" => Some(2),
            other => return Err(invalid("split_pull", format!("`{other}` is not auto, X, Y or Z"))),
        };
        let key_diameter = num(p, "key_diameter", 5.0);
        if !(key_diameter.is_finite() && (2.0..=10.0).contains(&key_diameter)) {
            return Err(invalid("key_diameter", "must be between 2 and 10 mm"));
        }
        let key_clearance = num(p, "key_clearance", 0.2);
        if !(key_clearance.is_finite() && (0.05..=1.0).contains(&key_clearance)) {
            return Err(invalid("key_clearance", "must be between 0.05 and 1 mm"));
        }
        let bolt_diameter = num(p, "bolt_diameter", 4.5);
        if !(bolt_diameter.is_finite() && (2.0..=10.0).contains(&bolt_diameter)) {
            return Err(invalid("bolt_diameter", "must be between 2 and 10 mm"));
        }
        let body = host::picked_bodies(p, "body")?;
        if body.len() > 1 {
            return Err(invalid("body", "pick one finished silicone body"));
        }
        let inserts = host::picked_bodies(p, "inserts")?;
        if inserts.len() > 8 {
            return Err(invalid("inserts", "at most 8 attached inserts"));
        }
        if inserts.iter().any(|n| body.contains(n)) {
            return Err(invalid("inserts", "pick only the attached inserts, not the silicone body itself"));
        }
        let mut seen = Vec::new();
        for n in &inserts {
            if seen.contains(n) {
                return Err(invalid("inserts", format!("`{n}` is picked more than once")));
            }
            seen.push(n.clone());
        }
        Ok(Options {
            body,
            inserts,
            pour_from,
            fit,
            outline_density,
            clearance,
            shell_wall,
            base_thickness,
            foot_margin,
            notch: flag(p, "finger_notches", true),
            ribs,
            split_pull,
            keys: flag(p, "keys", true),
            key_diameter,
            key_clearance,
            bolts: flag(p, "bolt_ears", true),
            bolt_diameter,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Small grid-shape model: filled horizontal slices of the assembly, the silhouette outline and
// the checks that decide the fit.

#[derive(Clone, Debug)]
struct ShapeGrid {
    bounds: Bounds,
    cell: f64,
    dw: f64,
    counts: Vec<usize>,
    sil_count: usize,
    rmax: f64,
}

fn fill_holes(raw: &[bool], nx: usize, ny: usize) -> Vec<bool> {
    let mut filled = raw.to_vec();
    let mut outside = vec![false; nx * ny];
    let mut queue = VecDeque::new();
    let push = |i: usize, j: usize, outside: &mut Vec<bool>, queue: &mut VecDeque<(usize, usize)>| {
        let k = i * ny + j;
        if !raw[k] && !outside[k] {
            outside[k] = true;
            queue.push_back((i, j));
        }
    };
    for i in 0..nx {
        push(i, 0, &mut outside, &mut queue);
        push(i, ny - 1, &mut outside, &mut queue);
    }
    for j in 0..ny {
        push(0, j, &mut outside, &mut queue);
        push(nx - 1, j, &mut outside, &mut queue);
    }
    while let Some((i, j)) = queue.pop_front() {
        let go = |a: usize, b: usize, outside: &mut Vec<bool>, queue: &mut VecDeque<(usize, usize)>| {
            let k = a * ny + b;
            if !raw[k] && !outside[k] {
                outside[k] = true;
                queue.push_back((a, b));
            }
        };
        if i > 0 {
            go(i - 1, j, &mut outside, &mut queue);
        }
        if i + 1 < nx {
            go(i + 1, j, &mut outside, &mut queue);
        }
        if j > 0 {
            go(i, j - 1, &mut outside, &mut queue);
        }
        if j + 1 < ny {
            go(i, j + 1, &mut outside, &mut queue);
        }
    }
    for k in 0..nx * ny {
        if !raw[k] && !outside[k] {
            filled[k] = true;
        }
    }
    filled
}

impl ShapeGrid {
    fn build(local: &Mesh, bounds: Bounds, nw: usize) -> ShapeGrid {
        let span = bounds.size(0).max(bounds.size(1)).max(1.0);
        let cell = (span / 140.0).clamp(0.22, 1.0);
        let nx = ((bounds.size(0).max(cell)) / cell).ceil() as usize;
        let ny = ((bounds.size(1).max(cell)) / cell).ceil() as usize;
        let (u0, v0) = (bounds.min[0], bounds.min[1]);
        let columns = Columns::new(local);
        let runs: Vec<Vec<(f64, f64)>> = (0..nx * ny)
            .map(|k| {
                let (i, j) = (k / ny, k % ny);
                columns.runs(u0 + (i as f64 + 0.5) * cell, v0 + (j as f64 + 0.5) * cell)
            })
            .collect();
        let nw = nw.max(2);
        let w0 = bounds.min[2];
        let dw = ((bounds.max[2] - bounds.min[2]).max(1e-6)) / nw as f64;
        let mut occ = vec![false; nw * nx * ny];
        let mut sil = vec![false; nx * ny];        let mut counts = vec![0usize; nw];
        for k in 0..nw {
            let lo = w0 + k as f64 * dw;
            let hi = lo + dw;
            let mut raw = vec![false; nx * ny];
            for (c, r) in runs.iter().enumerate() {
                if r.iter().any(|&(a, b)| a <= hi && b >= lo) {
                    raw[c] = true;
                }
            }
            let filled = fill_holes(&raw, nx, ny);
            let base = k * nx * ny;
            for c in 0..nx * ny {
                if filled[c] {
                    occ[base + c] = true;
                    sil[c] = true;
                    counts[k] += 1;
                }
            }
        }
        let sil_count = sil.iter().filter(|&&x| x).count();
        let mut rmax = f64::INFINITY;
        for c in 0..nx * ny {
            let mut k = 0;
            while k < nw && !occ[k * nx * ny + c] {
                k += 1;
            }
            if k == nw {
                continue;
            }
            let mut e = k;
            while e + 1 < nw && occ[(e + 1) * nx * ny + c] {
                e += 1;
            }
            rmax = rmax.min(w0 + (e + 1) as f64 * dw);
        }
        if !rmax.is_finite() {
            rmax = w0;
        }
        ShapeGrid { bounds, cell, dw, counts, sil_count, rmax }
    }

    /// Highest rim a one-piece tight pocket can rise to (None when the tight pocket would be too
    /// shallow to hold the assembly).
    fn tight_rim(&self) -> Option<f64> {
        let h = self.bounds.max[2] - self.bounds.min[2];
        let rim = self.rmax - 0.5 * self.dw;
        let depth = rim - self.bounds.min[2];
        (depth >= (h * MIN_TIGHT_FRACTION).max(1.0) && depth > self.dw).then_some(rim)
    }

    /// Smallest share of the silhouette outline that any horizontal slice fills.
    fn min_fill_share(&self) -> f64 {
        if self.sil_count == 0 {
            return 1.0;
        }
        let least = self.counts.iter().copied().min().unwrap_or(0);
        least as f64 / self.sil_count as f64
    }

}

fn bounds_in_direction(world: Bounds, dir: Direction) -> Bounds {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for k in 0..8 {
        let p = [0, 1, 2].map(|i| if k >> i & 1 == 0 { world.min[i] } else { world.max[i] });
        let q = dir.local(p);
        for i in 0..3 {
            lo[i] = lo[i].min(q[i]);
            hi[i] = hi[i].max(q[i]);
        }
    }
    Bounds { min: lo, max: hi }
}

/// A finer filled-voxel model used to find a flat split plane that lets both shell halves pull
/// away along a world axis with the pocket clearance. Slices perpendicular to the pour axis are
/// filled (holes closed), so a hollow silicone is treated as the solid outer hull the pocket
/// follows; slices along the other two axes are read from that same solid hull.
struct ReleaseGrid {
    bounds: Bounds,
    cell: f64,
    dw: f64,
    nx: usize,
    ny: usize,
    nw: usize,
    occ: Vec<bool>,
}

impl ReleaseGrid {
    fn build(local: &Mesh, bounds: Bounds) -> ReleaseGrid {
        let span = bounds.size(0).max(bounds.size(1)).max(1.0);
        let height = bounds.size(2).max(1e-6);
        let mut cell = (span / 160.0).clamp(0.22, 0.60);
        let (nx, ny, nw);
        loop {
            let x = ((bounds.size(0).max(cell)) / cell).ceil() as usize;
            let y = ((bounds.size(1).max(cell)) / cell).ceil() as usize;
            let w = ((height / cell).ceil() as usize).clamp(24, 96);
            if (x as f64 * y as f64 * w as f64) <= 6_000_000.0 || cell >= 3.0 {
                nx = x;
                ny = y;
                nw = w;
                break;
            }
            cell *= 1.12;
        }
        let dw = height / nw as f64;
        let w0 = bounds.min[2];
        let (u0, v0) = (bounds.min[0], bounds.min[1]);
        let columns = Columns::new(local);
        let runs: Vec<Vec<(f64, f64)>> = (0..nx * ny)
            .map(|k| {
                let (i, j) = (k / ny, k % ny);
                columns.runs(u0 + (i as f64 + 0.5) * cell, v0 + (j as f64 + 0.5) * cell)
            })
            .collect();
        let mut occ = vec![false; nw * nx * ny];
        for k in 0..nw {
            let lo = w0 + k as f64 * dw;
            let hi = lo + dw;
            let mut raw = vec![false; nx * ny];
            for (c, r) in runs.iter().enumerate() {
                if r.iter().any(|&(a, b)| a <= hi && b >= lo) {
                    raw[c] = true;
                }
            }
            let filled = fill_holes(&raw, nx, ny);
            let base = k * nx * ny;
            for c in 0..nx * ny {
                occ[base + c] = filled[c];
            }
        }
        ReleaseGrid { bounds, cell, dw, nx, ny, nw, occ }
    }

    /// The best flat split plane (local coordinate along the axis, balance = distance from the
    /// middle as a fraction of the extent) along local axis 0 (u), 1 (v) or 2 (w). A plane works
    /// when every occupied cell in the solid hull is within the clearance (plus the cell's own
    /// half-diagonal, so grid rounding never rejects a shape that fits) of an occupied cell of
    /// that plane's slice.
    fn axis_plane(&self, local_axis: usize, o: &Options, bottom: f64, rim: f64) -> Option<(f64, f64)> {
        let slice = self.nx * self.ny;
        let (a, b, da, db, n) = match local_axis {
            0 => (self.ny, self.nw, self.cell, self.dw, self.nx),
            1 => (self.nx, self.nw, self.cell, self.dw, self.ny),
            _ => (self.nx, self.ny, self.cell, self.cell, self.nw),
        };
        let cell_at = |p: usize, ia: usize, ib: usize| -> bool {
            match local_axis {
                0 => self.occ[ib * slice + p * self.ny + ia],
                1 => self.occ[ib * slice + ia * self.ny + p],
                _ => self.occ[p * slice + ia * self.ny + ib],
            }
        };
        let mut union = vec![false; a * b];
        for ia in 0..a {
            for ib in 0..b {
                let hit = match local_axis {
                    0 => (0..self.nx).any(|i| self.occ[ib * slice + i * self.ny + ia]),
                    1 => (0..self.ny).any(|j| self.occ[ib * slice + ia * self.ny + j]),
                    _ => (0..self.nw).any(|k| self.occ[k * slice + ia * self.ny + ib]),
                };
                union[ia * b + ib] = hit;
            }
        }
        let tol = o.clearance + 0.5 * (da * da + db * db).sqrt() + 0.03;
        let ra = (tol / da).ceil() as i64;
        let rb = (tol / db).ceil() as i64;
        let mut offsets: Vec<(i64, i64)> = Vec::new();
        for di in -ra..=ra {
            for dj in -rb..=rb {
                let d = ((di as f64 * da).powi(2) + (dj as f64 * db).powi(2)).sqrt();
                if d <= tol {
                    offsets.push((di, dj));
                }
            }
        }
        let p_lo = ((n as f64 * 0.08).ceil() as usize).max(1);
        let p_hi = ((n as f64 * 0.92).floor() as usize).min(n.saturating_sub(2));
        if p_lo > p_hi {
            return None;
        }
        let (_, _, pad_h) = pad_dims(o);
        let needs_pads = o.keys || o.bolts;
        let mut allowed = vec![false; a * b];
        let mut best: Option<(f64, f64)> = None; // (balance, coordinate)
        for p in p_lo..=p_hi {
            let coord = match local_axis {
                0 => self.bounds.min[0] + (p as f64 + 0.5) * self.cell,
                1 => self.bounds.min[1] + (p as f64 + 0.5) * self.cell,
                _ => self.bounds.min[2] + (p as f64 + 0.5) * self.dw,
            };
            if local_axis == 2
                && needs_pads
                && (coord - 0.5 * pad_h < bottom + 0.2 || coord + 0.5 * pad_h > rim - 0.2)
            {
                continue;
            }
            allowed.fill(false);
            let mut any = false;
            for ia in 0..a {
                for ib in 0..b {
                    if !cell_at(p, ia, ib) {
                        continue;
                    }
                    any = true;
                    for &(di, dj) in &offsets {
                        let x = ia as i64 + di;
                        let y = ib as i64 + dj;
                        if x >= 0 && y >= 0 && (x as usize) < a && (y as usize) < b {
                            allowed[x as usize * b + y as usize] = true;
                        }
                    }
                }
            }
            if !any {
                continue;
            }
            let mut ok = true;
            'check: for ia in 0..a {
                for ib in 0..b {
                    if union[ia * b + ib] && !allowed[ia * b + ib] {
                        ok = false;
                        break 'check;
                    }
                }
            }
            if ok {
                let frac = (p as f64 + 0.5) / n as f64;
                let balance = (frac - 0.5).abs();
                if best.is_none_or(|b| balance < b.0 - 1e-9) {
                    best = Some((balance, coord));
                }
            }
        }
        best.map(|(balance, coord)| (coord, balance))
    }
}

#[derive(Clone, Copy, Debug)]
struct SplitChoice {
    local_axis: usize,
    world_axis: usize,
    plane: f64,
    balance: f64,
}

fn pad_dims(o: &Options) -> (f64, f64, f64) {
    let pad_half = (o.key_diameter / 2.0 + o.key_clearance + 1.5)
        .max(o.bolt_diameter / 2.0 + 1.5)
        .max(6.0);
    let pad_depth = (o.key_diameter + 2.0 * o.key_clearance + 3.0)
        .max(o.bolt_diameter + 3.0)
        .max(8.0);
    let pad_h = (o.key_diameter + 2.0 * o.key_clearance + 3.0)
        .max(o.bolt_diameter + 3.0)
        .max(9.0);
    (pad_half, pad_depth, pad_h)
}

fn choose_split(o: &Options, local_mesh: &Mesh, bounds: Bounds, dir: Direction, bottom: f64, rim: f64) -> Result<Option<SplitChoice>, PluginError> {
    let grid = ReleaseGrid::build(local_mesh, bounds);
    let world_axis = |l: usize| if l == 2 { dir.axis } else if l == 0 { dir.u_axis() } else { dir.v_axis() };
    if let Some(ax) = o.split_pull {
        let local_axis = if ax == dir.axis {
            2
        } else if ax == dir.u_axis() {
            0
        } else {
            1
        };
        return match grid.axis_plane(local_axis, o, bottom, rim) {
            Some((plane, balance)) => Ok(Some(SplitChoice { local_axis, world_axis: ax, plane, balance })),
            None => Err(invalid(
                "split_pull",
                format!(
                    "the silicone locks along {}: no flat split plane square to {} lets both halves pull apart within the {} mm clearance (try another split_pull, or set Fit to Silhouette or Form)",
                    axis_name(ax),
                    axis_name(ax),
                    plan::round(o.clearance)
                ),
            )),
        };
    }
    let mut best: Option<SplitChoice> = None;
    for local_axis in 0..3 {
        if let Some((plane, balance)) = grid.axis_plane(local_axis, o, bottom, rim) {
            let cand = SplitChoice { local_axis, world_axis: world_axis(local_axis), plane, balance };
            if best.is_none_or(|b| balance + 0.05 < b.balance) {
                best = Some(cand);
            }
        }
    }
    Ok(best)
}

fn split_fraction(bounds: Bounds, choice: SplitChoice) -> f64 {
    let size = bounds.size(choice.local_axis).max(1e-6);
    ((choice.plane - bounds.min[choice.local_axis]) / size * 100.0).clamp(0.0, 100.0)
}

/// The split plane in world coordinates: a point on it and its outward normal.
fn split_plane_reply(dir: Direction, bounds: Bounds, choice: SplitChoice) -> Value {
    let mut q = [0.0; 3];
    for i in 0..3 {
        q[i] = if i == choice.local_axis { choice.plane } else { bounds.mid(i) };
    }
    let origin = dir.world(q[0], q[1], q[2]);
    let normal = match choice.local_axis {
        0 => unit_axis(dir.u_axis()),
        1 => unit_axis(dir.v_axis()),
        _ => dir.outward(),
    };
    json!({"origin": origin.map(plan::round), "normal": normal})
}

// ---------------------------------------------------------------------------------------------
// 2D helpers

fn signed_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum::<f64>() / 2.0
}

fn point_in_poly(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for k in 0..n {
        let a = poly[k];
        let b = poly[(k + 1) % n];
        if (a.1 > p.1) != (b.1 > p.1) {
            let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
            if p.0 < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The first ring of each outer loop the inner loops contained in it (the wall's hole).
fn pair_loops(outer: Vec<Vec<(f64, f64)>>, inner: Vec<Vec<(f64, f64)>>) -> Vec<(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)> {
    let mut used = vec![false; inner.len()];
    let mut out = Vec::new();
    for o in outer {
        let seed = o.first().copied().unwrap_or((0.0, 0.0));
        let (u, v) = o.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let centroid = (u / o.len().max(1) as f64, v / o.len().max(1) as f64);
        let mut best: Option<(usize, f64)> = None;
        for (k, inn) in inner.iter().enumerate() {
            if used[k] {
                continue;
            }
            let probe = inn.first().copied().unwrap_or((0.0, 0.0));
            if point_in_poly(probe, &o) || point_in_poly(seed, inn) || point_in_poly(centroid, inn) {
                let a = signed_area(inn).abs();
                if best.is_none_or(|b| a > b.1) {
                    best = Some((k, a));
                }
            }
        }
        let hole = best.map(|(k, _)| {
            used[k] = true;
            inner[k].clone()
        });
        out.push((o, hole));
    }
    out
}

fn orient(ring: &[(f64, f64)], ccw: bool) -> Vec<(f64, f64)> {
    let mut v = ring.to_vec();
    if (signed_area(&v) > 0.0) != ccw {
        v.reverse();
    }
    v
}

// ---------------------------------------------------------------------------------------------
// Geometry: plane bases, prisms, grown shadow outlines, ring slabs and envelopes.

struct PlaneBasis {
    origin: [f64; 3],
    x_dir: [f64; 3],
    y_dir: [f64; 3],
    flip: f64,
}

/// A sketch plane normal to local +w at height `w`, whose (x, y) are local (u, v) (u mirrored
/// when the pour direction is negative so the plane's normal stays local +w).
fn plane_basis(dir: Direction, w: f64) -> PlaneBasis {
    let origin = dir.world(0.0, 0.0, w);
    let mut x_dir = dir.world(1.0, 0.0, 0.0);
    let y_dir = dir.world(0.0, 1.0, 0.0);
    let flip = if dir.sign > 0.0 {
        1.0
    } else {
        x_dir = x_dir.map(|x| -x);
        -1.0
    };
    PlaneBasis { origin, x_dir, y_dir, flip }
}

fn to_sketch(ring: &[(f64, f64)], flip: f64, ccw: bool) -> Vec<[f64; 2]> {
    let mapped: Vec<(f64, f64)> = ring.iter().map(|&(u, v)| (flip * u, v)).collect();
    orient(&mapped, ccw).into_iter().map(|(x, y)| [x, y]).collect()
}

/// Local-box to world box.
fn local_box_world(dir: Direction, lo: [f64; 3], hi: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let mut a = [f64::INFINITY; 3];
    let mut b = [f64::NEG_INFINITY; 3];
    for k in 0..8 {
        let q = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] });
        let p = dir.world(q[0], q[1], q[2]);
        for i in 0..3 {
            a[i] = a[i].min(p[i]);
            b[i] = b[i].max(p[i]);
        }
    }
    (a, b)
}

fn add_box_local(target: &str, dir: Direction, lo: [f64; 3], hi: [f64; 3]) -> Result<(), PluginError> {
    let (a, b) = local_box_world(dir, lo, hi);
    let center = [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0);
    let size = [0, 1, 2].map(|i| (b[i] - a[i]).max(1e-6));
    run("solid.box", json!({
        "length": size[0], "width": size[1], "height": size[2],
        "center": center, "operation": "join", "targets": [target]
    }))?;
    Ok(())
}

fn grow_grid(mesh: &Mesh, bounds: Bounds, radius: f64, cell: f64) -> (Vec<bool>, f64, f64, usize, usize) {
    let reach = radius + 1.8 * cell;
    let margin = reach + cell;
    let u0 = bounds.min[0] - margin;
    let v0 = bounds.min[1] - margin;
    let nx = ((bounds.size(0) + 2.0 * margin) / cell).ceil() as usize + 1;
    let ny = ((bounds.size(1) + 2.0 * margin) / cell).ceil() as usize + 1;
    let columns = Columns::new(mesh);
    let mut raw = vec![false; nx * ny];
    for i in 0..nx {
        for j in 0..ny {
            if !columns.runs(u0 + (i as f64 + 0.5) * cell, v0 + (j as f64 + 0.5) * cell).is_empty() {
                raw[i * ny + j] = true;
            }
        }
    }
    let steps = (reach / cell).floor() as i64;
    let mut near = Vec::new();
    for di in -steps..=steps {
        for dj in -steps..=steps {
            let d2 = ((di * di + dj * dj) as f64) * cell * cell;
            if d2 <= reach * reach {
                near.push((di, dj));
            }
        }
    }
    let mut grown = vec![false; nx * ny];
    for i in 0..nx as i64 {
        for j in 0..ny as i64 {
            let hit = near.iter().any(|&(di, dj)| {
                let (a, b) = (i + di, j + dj);
                a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny && raw[a as usize * ny + b as usize]
            });
            if hit {
                grown[i as usize * ny + j as usize] = true;
            }
        }
    }
    (grown, u0, v0, nx, ny)
}

/// The outer outline(s) of the assembly grown `radius` horizontally (holes filled).
fn grown_shadow_loops(mesh: &Mesh, bounds: Bounds, radius: f64) -> Vec<Vec<(f64, f64)>> {
    let span = bounds.size(0).max(bounds.size(1)).max(1.0);
    let cell = (span / 120.0).max(radius / 10.0).max(0.22);
    let (grown, u0, v0, nx, ny) = grow_grid(mesh, bounds, radius, cell);
    outline::trace(&grown, nx, ny, (u0, v0), cell)
}

struct RingSlab {
    w0: f64,
    w1: f64,
    rings: Vec<(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)>,
}

/// Stacked ring slabs for the outline shell: per height band, the outer outline grown by
/// `clearance + wall` and the inner pocket outline grown by `clearance`.
fn ring_slabs(mesh: &Mesh, bounds: Bounds, clearance: f64, wall: f64, count: usize, floor_top: f64, rim: f64) -> Vec<RingSlab> {
    let span = bounds.size(0).max(bounds.size(1)).max(1.0);
    // Grid cell similar to the silicone mold's outline layer, so the work stays bounded.
    let cell = (span / 110.0).max((clearance + wall) / 8.0).max(0.35);
    let r_out = clearance + wall + 1.2 * cell;
    let r_in = clearance + 1.8 * cell;
    let margin = r_out + cell;
    let u0 = bounds.min[0] - margin;
    let v0 = bounds.min[1] - margin;
    let nx = ((bounds.size(0) + 2.0 * margin) / cell).ceil() as usize + 1;
    let ny = ((bounds.size(1) + 2.0 * margin) / cell).ceil() as usize + 1;
    let columns = Columns::new(mesh);
    let runs: Vec<Vec<(f64, f64)>> = (0..nx * ny)
        .map(|k| {
            let (i, j) = (k / ny, k % ny);
            columns.runs(u0 + (i as f64 + 0.5) * cell, v0 + (j as f64 + 0.5) * cell)
        })
        .collect();
    let near = |reach: f64| -> Vec<(i64, i64, f64)> {
        let steps = (reach / cell).floor() as i64;
        let mut v = Vec::new();
        for di in -steps..=steps {
            for dj in -steps..=steps {
                let d2 = ((di * di + dj * dj) as f64) * cell * cell;
                if d2 <= reach * reach {
                    v.push((di, dj, (reach * reach - d2).sqrt()));
                }
            }
        }
        v
    };
    let near_out = near(r_out);
    let near_in = near(r_in);
    let occupied = |reach_near: &[(i64, i64, f64)], a: f64, b: f64| -> Vec<bool> {
        let mut out = vec![false; nx * ny];
        for i in 0..nx as i64 {
            for j in 0..ny as i64 {
                let mut hit = false;
                for &(di, dj, h) in reach_near {
                    let (x, y) = (i + di, j + dj);
                    if x < 0 || y < 0 || x >= nx as i64 || y >= ny as i64 {
                        continue;
                    }
                    if runs[x as usize * ny + y as usize].iter().any(|&(lo, hi)| lo <= b + h && hi >= a - h) {
                        hit = true;
                        break;
                    }
                }
                out[i as usize * ny + j as usize] = hit;
            }
        }
        out
    };
    let count = count.max(2);
    let dz = (rim - floor_top) / count as f64;
    let mut slabs = Vec::with_capacity(count);
    for k in 0..count {
        let a = floor_top + k as f64 * dz;
        let b = floor_top + (k + 1) as f64 * dz;
        let outer = occupied(&near_out, a, b);
        let inner = occupied(&near_in, a, b);
        let outer_loops = outline::trace(&outer, nx, ny, (u0, v0), cell);
        let inner_loops = outline::trace(&inner, nx, ny, (u0, v0), cell);
        slabs.push(RingSlab { w0: a, w1: b, rings: pair_loops(outer_loops, inner_loops) });
    }
    slabs
}

fn merge_created(target: &str, reply: &Value) -> Result<(), PluginError> {
    let created: Vec<String> = reply["created_bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if created.is_empty() {
        return Ok(());
    }
    let tools: Vec<&str> = created.iter().map(String::as_str).collect();
    run("solid.combine", json!({"target": target, "tools": tools, "operation": "join", "touching": "one_body"}))?;
    Ok(())
}

fn combine_merge(target: &str, args: Value) -> Result<Value, PluginError> {
    let reply = run("solid.combine", args)?;
    merge_created(target, &reply)?;
    Ok(reply)
}

/// A sketch with several closed loops (outer rings and optional holes) extruded into a body.
fn extrude_profiles(dir: Direction, profiles: &[(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)], z0: f64, height: f64, name: &str) -> Result<String, PluginError> {
    let basis = plane_basis(dir, z0);
    let reply = run("sketch.create", json!({
        "plane": {"origin": basis.origin, "x_dir": basis.x_dir, "y_dir": basis.y_dir},
        "name": format!("{name} sketch")
    }))?;
    let id = reply["sketch"].clone();
    for (outer, inner) in profiles {
        let points = to_sketch(outer, basis.flip, true);
        if points.len() >= 3 {
            run("sketch.line", json!({"points": points, "closed": true}))?;
        }
        if let Some(hole) = inner {
            let points = to_sketch(hole, basis.flip, false);
            if points.len() >= 3 {
                run("sketch.line", json!({"points": points, "closed": true}))?;
            }
        }
    }
    run("sketch.finish", json!({}))?;
    let made = run("solid.extrude", json!({"sketch": id, "distance": height, "operation": "new", "body_name": name}))?;
    Ok(host::created(&made, "solid.extrude")?)
}

fn join_bodies(target: &str, tools: &[String], history: bool) -> Result<(), PluginError> {
    if !tools.is_empty() {
        let refs: Vec<&str> = tools.iter().map(String::as_str).collect();
        combine_merge(target, json!({"target": target, "tools": refs, "operation": "join", "touching": "one_body"}))?;
    }
    if history {
        run("body.remove_history", json!({"body": target}))?;
    }
    Ok(())
}

struct ShellBuild {
    body: String,
    rim: f64,
    floor_top: f64,
    bottom: f64,
}

fn build_outline_shell(dir: Direction, slabs: &[RingSlab], floor_loops: &[Vec<(f64, f64)>], bottom: f64, floor_top: f64, rim: f64) -> Result<ShellBuild, PluginError> {
    let mut bodies: Vec<String> = Vec::new();
    let floor_profiles: Vec<(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)> = floor_loops.iter().cloned().map(|l| (l, None)).collect();
    if floor_profiles.is_empty() {
        return Err(PluginError::Unsupported("the silicone has no outline to build a floor from".into()));
    }
    bodies.push(extrude_profiles(dir, &floor_profiles, bottom, floor_top - bottom, "Shell floor")?);
    for (k, s) in slabs.iter().enumerate() {
        if s.rings.is_empty() {
            continue;
        }
        let z0 = if k == 0 { floor_top - 0.2 } else { s.w0 };
        let extra = if k + 1 < slabs.len() { 0.2 } else { 0.0 };
        let height = s.w1 + extra - z0;
        if height <= 0.01 {
            continue;
        }
        bodies.push(extrude_profiles(dir, &s.rings, z0, height, &format!("Shell ring {}", k + 1))?);
    }
    let first = bodies[0].clone();
    join_bodies(&first, &bodies[1..], true)?;
    Ok(ShellBuild { body: first, rim, floor_top, bottom })
}

fn build_silhouette_shell(dir: Direction, base_loops: &[Vec<(f64, f64)>], pairs: &[(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)], bottom: f64, floor_top: f64, rim: f64) -> Result<ShellBuild, PluginError> {
    if base_loops.is_empty() || pairs.is_empty() {
        return Err(PluginError::Unsupported("the silicone has no outline to build a silhouette cradle from".into()));
    }
    let base_profiles: Vec<(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)> = base_loops.iter().cloned().map(|l| (l, None)).collect();
    let base = extrude_profiles(dir, &base_profiles, bottom, floor_top - bottom, "Shell base")?;
    let wall = extrude_profiles(dir, pairs, floor_top - 0.2, rim - floor_top + 0.2, "Shell wall")?;
    join_bodies(&base, &[wall], true)?;
    Ok(ShellBuild { body: base, rim, floor_top, bottom })
}

/// The local (u, v) box grown around the assembly by the clearance, wall and a grid cell of
/// safety; where ribs, notches and split pads are measured from.
fn outer_ref(bounds: Bounds, o: &Options, safety: f64) -> ([f64; 2], [f64; 2]) {
    let m = o.clearance + o.shell_wall + safety;
    ([bounds.min[0] - m, bounds.min[1] - m], [bounds.max[0] + m, bounds.max[1] + m])
}

fn rib_centers(lo: f64, hi: f64) -> Vec<f64> {
    let span = hi - lo;
    if span < 16.0 {
        return Vec::new();
    }
    let k = ((span / RIB_SPACING).ceil() as usize).clamp(1, 6);
    (0..k)
        .map(|i| lo + span * (i as f64 + 0.5) / k as f64)
        .filter(|c| *c - lo > 4.5 && hi - *c > 4.5)
        .collect()
}

fn ribs_on(mode: Ribs, volume: f64, bounds: Bounds) -> bool {
    let heavy = volume >= HEAVY_VOLUME_MM3 || bounds.size(0) >= HEAVY_SPAN_MM || bounds.size(1) >= HEAVY_SPAN_MM;
    match mode {
        Ribs::On => true,
        Ribs::Off => false,
        Ribs::Auto => heavy,
    }
}

fn rib_count(bounds: Bounds, enabled: bool) -> usize {
    if !enabled {
        return 0;
    }
    (rib_centers(bounds.min[0], bounds.max[0]).len() + rib_centers(bounds.min[1], bounds.max[1]).len()) * 2
}

fn add_ribs(dir: Direction, shell: &str, bounds: Bounds, o: &Options, safety: f64, bottom: f64, rim: f64) -> Result<usize, PluginError> {
    let (ref_lo, ref_hi) = outer_ref(bounds, o, safety);
    let zb = bottom + 0.3;
    let zt = (rim - 0.2).max(zb + 0.5);
    let half = RIB_THICKNESS / 2.0;
    let inward = 1.0_f64.min(o.shell_wall - 0.5).max(0.2);
    let out = o.shell_wall + 0.4;
    let mut n = 0usize;
    for c in rib_centers(bounds.min[1], bounds.max[1]) {
        add_box_local(shell, dir, [ref_lo[0] - out, c - half, zb], [ref_lo[0] + inward, c + half, zt])?;
        add_box_local(shell, dir, [ref_hi[0] - inward, c - half, zb], [ref_hi[0] + out, c + half, zt])?;
        n += 2;
    }
    for c in rib_centers(bounds.min[0], bounds.max[0]) {
        add_box_local(shell, dir, [c - half, ref_lo[1] - out, zb], [c + half, ref_lo[1] + inward, zt])?;
        add_box_local(shell, dir, [c - half, ref_hi[1] - inward, zb], [c + half, ref_hi[1] + out, zt])?;
        n += 2;
    }
    Ok(n)
}

/// Cuts two opposing finger notches in the rim. `notch_axis` is the local horizontal axis of the
/// wall normal (0 = end walls normal u, 1 = side walls normal v).
fn cut_notches(dir: Direction, shell: &str, bounds: Bounds, o: &Options, safety: f64, floor_top: f64, rim: f64, notch_axis: usize) -> Result<usize, PluginError> {
    let tangent_span = bounds.size(1 - notch_axis);
    let r = (NOTCH_DIAMETER / 2.0).min((rim - floor_top).max(1.0) * 0.45).min(((tangent_span - 2.0) / 2.0).max(0.0));
    if r < 1.0 {
        return Ok(0);
    }
    let margin = o.clearance + o.shell_wall + safety + 2.0;
    let t_center = bounds.mid(1 - notch_axis);
    let world_axis = if notch_axis == 0 { dir.u_axis() } else { dir.v_axis() };
    let axis_name = ["X", "Y", "Z"][world_axis];
    let mut n = 0usize;
    for sign in [-1.0_f64, 1.0_f64] {
        let base_n = bounds.min[notch_axis] - o.clearance - margin;
        let inner_n = bounds.min[notch_axis] - o.clearance + 0.5;
        let high_n = bounds.max[notch_axis] + o.clearance + margin;
        let inner_hi = bounds.max[notch_axis] + o.clearance - 0.5;
        let points = [(base_n, inner_n), (inner_hi, high_n)];
        let (start, end) = if sign < 0.0 { points[0] } else { points[1] };
        if end <= start {
            continue;
        }
        let q = if notch_axis == 0 { [start, t_center, rim] } else { [t_center, start, rim] };
        let base = dir.world(q[0], q[1], q[2]);
        run("solid.cylinder", json!({
            "diameter": 2.0 * r, "height": end - start, "base": base, "axis": axis_name,
            "operation": "cut", "targets": [shell]
        }))?;
        n += 1;
    }
    Ok(n)
}

enum BuildPlan {
    Outline { slabs: Vec<RingSlab>, floor_loops: Vec<Vec<(f64, f64)>>, bottom: f64, floor_top: f64, rim: f64 },
    Silhouette { base: Vec<Vec<(f64, f64)>>, pairs: Vec<(Vec<(f64, f64)>, Option<Vec<(f64, f64)>>)>, bottom: f64, floor_top: f64, rim: f64 },
}

struct Pad {
    lo: [f64; 3],
    hi: [f64; 3],
}

struct SplitPlan {
    s_local: usize,
    s_mid: f64,
    reach: f64,
    pads: Vec<Pad>,
    key_centers: Vec<[f64; 3]>,
    bolt_centers: Vec<[f64; 3]>,
}

fn local_point(axis: usize, _other_axis: usize, a: f64, b: f64, w: f64) -> [f64; 3] {
    if axis == 0 { [a, b, w] } else { [b, a, w] }
}

/// Pads, keys and bolt ears for a two-piece split. Pure: nothing is built here.
fn plan_split(bounds: Bounds, o: &Options, dir: Direction, split_axis: usize, plane: f64, bottom: f64, rim: f64, safety: f64) -> Result<SplitPlan, PluginError> {
    let s_local = if split_axis == dir.axis {
        2
    } else if split_axis == dir.u_axis() {
        0
    } else {
        1
    };
    let s_mid = plane;
    let (pad_half, pad_depth, pad_h) = pad_dims(o);
    let height = rim - bottom;
    let mut pads = Vec::new();
    let mut key_centers = Vec::new();
    let mut bolt_centers = Vec::new();
    let reach;
    if s_local < 2 {
        if height < 2.0 * pad_h + 2.0 {
            return Err(invalid("fit", format!("the shell is only {} mm tall, too short for the split keys and bolt ears (need at least {} mm): thicken the base or use fit: silhouette", plan::round(height), plan::round(2.0 * pad_h + 2.0))));
        }
        let t = 1 - s_local;
        let margin = o.clearance + o.shell_wall + safety;
        let outer_lo = bounds.min[t] - margin;
        let outer_hi = bounds.max[t] + margin;
        let key_w = [rim - 0.5 - pad_h, rim - 0.5];
        let bolt_w = [bottom, bottom + pad_h];
        reach = pad_half;
        for sign in [-1.0_f64, 1.0_f64] {
            let (t0, t1) = if sign < 0.0 { (outer_lo - pad_depth, outer_lo + 1.0) } else { (outer_hi - 1.0, outer_hi + pad_depth) };
            let t_center = (t0 + t1) / 2.0;
            if o.keys {
                let lo = local_point(s_local, t, s_mid - pad_half, t0, key_w[0]);
                let hi = local_point(s_local, t, s_mid + pad_half, t1, key_w[1]);
                pads.push(Pad { lo, hi });
                key_centers.push(local_point(s_local, t, s_mid, t_center, (key_w[0] + key_w[1]) / 2.0));
            }
            if o.bolts {
                let lo = local_point(s_local, t, s_mid - pad_half, t0, bolt_w[0]);
                let hi = local_point(s_local, t, s_mid + pad_half, t1, bolt_w[1]);
                pads.push(Pad { lo, hi });
                bolt_centers.push(local_point(s_local, t, s_mid, t_center, (bolt_w[0] + bolt_w[1]) / 2.0));
            }
        }
    } else {
        reach = pad_h / 2.0;
        if height < pad_h + 2.0 {
            return Err(invalid("fit", format!("the shell is only {} mm tall, too short for the split pads (need at least {} mm): use fit: silhouette or a thicker base", plan::round(height), plan::round(pad_h + 2.0))));
        }
        let half_w = pad_h / 2.0;
        let w0 = s_mid - half_w;
        let w1 = s_mid + half_w;
        if (o.keys || o.bolts) && (w0 < bottom + 0.2 || w1 > rim - 0.2) {
            return Err(invalid(
                "fit",
                format!(
                    "the split plane is too close to an end for the key and bolt pads (they need {} mm on each side of the plane): choose another split_pull or fit, or thicken the base",
                    plan::round(half_w)
                ),
            ));
        }
        // Keys on the walls normal to local v (1); bolts on the walls normal to local u (0).
        for (t, want_keys) in [(1usize, true), (0usize, false)] {
            if want_keys && !o.keys || !want_keys && !o.bolts {
                continue;
            }
            let r_axis = 1 - t;
            let margin = o.clearance + o.shell_wall + safety;
            let outer_lo = bounds.min[t] - margin;
            let outer_hi = bounds.max[t] + margin;
            let r_mid = bounds.mid(r_axis);
            for sign in [-1.0_f64, 1.0_f64] {
                let (t0, t1) = if sign < 0.0 { (outer_lo - pad_depth, outer_lo + 1.0) } else { (outer_hi - 1.0, outer_hi + pad_depth) };
                let t_center = (t0 + t1) / 2.0;
                let lo = if t == 0 {
                    [t0, r_mid - pad_half, w0]
                } else {
                    [r_mid - pad_half, t0, w0]
                };
                let hi = if t == 0 {
                    [t1, r_mid + pad_half, w1]
                } else {
                    [r_mid + pad_half, t1, w1]
                };
                pads.push(Pad { lo, hi });
                let center = if t == 0 { [t_center, r_mid, s_mid] } else { [r_mid, t_center, s_mid] };
                if want_keys {
                    key_centers.push(center);
                } else {
                    bolt_centers.push(center);
                }
            }
        }
    }
    if !o.keys {
        key_centers.clear();
    }
    if !o.bolts {
        bolt_centers.clear();
    }
    // Silence an unused assignment warning if neither keys nor bolts are on.
    Ok(SplitPlan { s_local, s_mid, reach, pads, key_centers, bolt_centers })
}

fn axis_name(axis: usize) -> &'static str {
    ["X", "Y", "Z"][axis]
}

fn unit_axis(axis: usize) -> [f64; 3] {
    let mut v = [0.0; 3];
    v[axis] = 1.0;
    v
}

fn world_label(v: [f64; 3]) -> String {
    let a = (0..3).max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs())).unwrap_or(2);
    format!("{}{}", if v[a] < 0.0 { "-" } else { "+" }, axis_name(a))
}

fn execute_split(dir: Direction, body: &str, o: &Options, sp: &SplitPlan, split_axis: usize) -> Result<(Vec<String>, String, String), PluginError> {
    for pad in &sp.pads {
        add_box_local(body, dir, pad.lo, pad.hi)?;
    }
    let origin_local = if sp.s_local == 0 {
        [sp.s_mid, 0.0, 0.0]
    } else if sp.s_local == 1 {
        [0.0, sp.s_mid, 0.0]
    } else {
        [0.0, 0.0, sp.s_mid]
    };
    let origin = dir.world(origin_local[0], origin_local[1], origin_local[2]);
    let normal = if sp.s_local == 0 {
        unit_axis(dir.u_axis())
    } else if sp.s_local == 1 {
        unit_axis(dir.v_axis())
    } else {
        dir.outward()
    };
    let reply = run("solid.split_body", json!({"body": body, "plane": {"origin": origin, "normal": normal}}))?;
    let created: Vec<String> = reply["created_bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    let mut pieces = vec![body.to_string()];
    pieces.extend(created);
    let refs: Vec<&str> = pieces.iter().map(String::as_str).collect();
    let boxes = host::boxes(&refs)?;
    let mut neg: Vec<(String, f64)> = Vec::new();
    let mut pos: Vec<(String, f64)> = Vec::new();
    for (name, (lo, hi)) in pieces.into_iter().zip(boxes.into_iter()) {
        let mid = dir.local([0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0));
        let size: f64 = (0..3).map(|i| (hi[i] - lo[i]).max(0.0)).product();
        if mid[sp.s_local] >= sp.s_mid {
            pos.push((name, size));
        } else {
            neg.push((name, size));
        }
    }
    let pick = |mut v: Vec<(String, f64)>| -> Option<String> {
        let best = v.iter().enumerate().max_by(|a, b| a.1.1.total_cmp(&b.1.1)).map(|(i, _)| i)?;
        Some(v.swap_remove(best).0)
    };
    let a = pick(neg).ok_or_else(|| PluginError::Trap("solid.split_body left nothing on the negative side".into()))?;
    let b = pick(pos).ok_or_else(|| PluginError::Trap("solid.split_body left nothing on the positive side".into()))?;
    let a = host::rename(&a, "Support shell A")?;
    let b = host::rename(&b, "Support shell B")?;
    if o.keys && sp.key_centers.len() >= 1 {
        let frame = Frame::new(split_axis);
        let mut at: Vec<(f64, f64)> = Vec::new();
        let mut plane_coord = 0.0;
        for (k, c) in sp.key_centers.iter().enumerate() {
            let world = dir.world(c[0], c[1], c[2]);
            let local = frame.local(world);
            at.push((local[0], local[1]));
            if k == 0 {
                plane_coord = local[2];
            }
        }
        let at: Vec<(f64, f64)> = at;
        features::keys(&a, &b, frame, &at, |_, _| plane_coord, o.key_diameter, o.key_clearance)?;
    }
    if o.bolts {
        for c in &sp.bolt_centers {
            let reach = sp.reach + 1.0;
            let mut c1 = *c;
            let mut c2 = *c;
            c1[sp.s_local] -= reach;
            c2[sp.s_local] += reach;
            let p1 = dir.world(c1[0], c1[1], c1[2]);
            let p2 = dir.world(c2[0], c2[1], c2[2]);
            let (lo, hi) = if p1[split_axis] <= p2[split_axis] { (p1, p2) } else { (p2, p1) };
            let height = hi[split_axis] - lo[split_axis] + 1.0;
            let mut base_low = lo;
            base_low[split_axis] = lo[split_axis] - 0.5;
            run("solid.cylinder", json!({
                "diameter": o.bolt_diameter, "height": height, "base": base_low,
                "axis": axis_name(split_axis), "operation": "cut", "targets": [a, b]
            }))?;
        }
    }
    host::colour(&a, SHELL_A_COLOUR)?;
    host::colour(&b, SHELL_B_COLOUR)?;
    let pos_dir = if sp.s_local == 0 {
        unit_axis(dir.u_axis())
    } else if sp.s_local == 1 {
        unit_axis(dir.v_axis())
    } else {
        dir.outward()
    };
    Ok((vec![a, b], world_label(pos_dir.map(|x| -x)), world_label(pos_dir)))
}

struct Measured {
    name: String,
    min: [f64; 3],
    max: [f64; 3],
    volume: f64,
}

fn measure_bodies(names: &[String]) -> Result<Vec<Measured>, PluginError> {
    let m = run("inspect.measure", json!({"bodies": names}))?;
    let list = m["bodies"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let b = list
            .iter()
            .find(|b| b["name"].as_str() == Some(name.as_str()))
            .ok_or_else(|| invalid("body", format!("there is no body `{name}` in the design")))?;
        let volume = b["volume_mm3"].as_f64().unwrap_or(0.0);
        if b["closed"] != true || volume <= 0.0 {
            return Err(PluginError::Unsupported(format!(
                "`{name}` is not a closed solid, so it cannot be fitted with a support shell: close it up first"
            )));
        }
        let min = host::triple(&b["bbox"]["min"]).ok_or_else(|| PluginError::Trap(format!("`{name}` has no size")))?;
        let max = host::triple(&b["bbox"]["max"]).ok_or_else(|| PluginError::Trap(format!("`{name}` has no size")))?;
        out.push(Measured { name: name.clone(), min, max, volume });
    }
    Ok(out)
}

fn resolve_body(picked: &[String]) -> Result<String, PluginError> {
    if let Some(b) = picked.first() {
        return Ok(b.clone());
    }
    let names = host::names()?;
    match names.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(PluginError::Unsupported("the design has no body to build a support shell round".into())),
        _ => {
            let shown: Vec<String> = names.iter().take(6).map(|n| format!("`{n}`")).collect();
            let more = if names.len() > 6 { format!(" and {} more", names.len() - 6) } else { String::new() };
            Err(invalid("body", format!("the design has several bodies ({}{more}): pick the finished silicone body", shown.join(", "))))
        }
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let dir = o.pour_from;
    let body = resolve_body(&o.body)?;
    let mut names = vec![body.clone()];
    names.extend(o.inserts.iter().cloned());
    let measured = measure_bodies(&names)?;
    let silicone = &measured[0];
    let total_volume: f64 = measured.iter().map(|m| m.volume).sum();
    let world_bounds = Bounds {
        min: [0, 1, 2].map(|i| measured.iter().map(|m| m.min[i]).fold(f64::INFINITY, f64::min)),
        max: [0, 1, 2].map(|i| measured.iter().map(|m| m.max[i]).fold(f64::NEG_INFINITY, f64::max)),
    };
    let mut world_meshes = Vec::with_capacity(measured.len());
    for m in &measured {
        world_meshes.push(host::part_mesh(&m.name, m.min, m.max)?);
    }
    let world_mesh = Mesh::merged(&world_meshes);
    let local_mesh = dir.local_mesh(&world_mesh);
    let local_bounds = bounds_in_direction(world_bounds, dir);
    let grid = ShapeGrid::build(&local_mesh, local_bounds, CHECK_SLICES);
    let bottom = local_bounds.min[2] - o.clearance - o.base_thickness;
    let floor_top = local_bounds.min[2] - o.clearance;
    let mut notes: Vec<String> = Vec::new();
    let tight_rim = grid.tight_rim();
    let share = grid.min_fill_share();
    let mut chosen_split: Option<(SplitChoice, SplitPlan)> = None;
    let (chosen, fit_used, rim): (&'static str, &'static str, f64) = match o.fit {
        Fit::Form => match tight_rim {
            Some(rim) => ("tight", "form", rim),
            None => {
                return Err(PluginError::Unsupported(
                    "the silicone locks in a one-piece tight pocket along the pour side: set Fit to Silhouette for a one-piece cradle, or Fit to Split for a two-piece form-fit shell".into(),
                ));
            }
        },
        Fit::Silhouette => {
            notes.push(format!(
                "the silhouette cradle has straight walls from the largest outline; its narrowest slice fills {}% of its outline, so the silicone sits loosely there",
                plan::round(share * 100.0)
            ));
            ("silhouette", "silhouette", local_bounds.max[2])
        }
        Fit::Split => match choose_split(o, &local_mesh, local_bounds, dir, bottom, local_bounds.max[2])? {
            Some(choice) => {
                let plan = plan_split(local_bounds, o, dir, choice.world_axis, choice.plane, bottom, local_bounds.max[2], grid.cell)?;
                let pct = split_fraction(local_bounds, choice);
                notes.push(format!(
                    "split into two form-fit halves that pull apart along {}, with the split plane {}% along {} (fit: split)",
                    axis_name(choice.world_axis),
                    plan::round(pct),
                    axis_name(choice.world_axis)
                ));
                chosen_split = Some((choice, plan));
                ("split", "split", local_bounds.max[2])
            }
            None => {
                return Err(PluginError::Unsupported(
                    "the silicone locks along all three pull axes, so two halves cannot free it: a cradle with more pieces or side doors is needed, or set Fit to Silhouette".into(),
                ));
            }
        },
        Fit::Auto => {
            if let Some(rim) = tight_rim {
                ("tight", "form", rim)
            } else if share >= LOOSE_SHARE {
                notes.push(format!(
                    "the silicone locks a one-piece tight pocket, so the straight-walled silhouette cradle is used (its narrowest slice fills {}% of its outline; set Fit to Split for two form-fit halves)",
                    plan::round(share * 100.0)
                ));
                ("silhouette", "silhouette", local_bounds.max[2])
            } else {
                match choose_split(o, &local_mesh, local_bounds, dir, bottom, local_bounds.max[2])? {
                    Some(choice) => match plan_split(local_bounds, o, dir, choice.world_axis, choice.plane, bottom, local_bounds.max[2], grid.cell) {
                        Ok(plan) => {
                            let pct = split_fraction(local_bounds, choice);
                            notes.push(format!(
                                "the silhouette cradle would be too loose (its narrowest slice fills only {}% of its outline), so the shell is split into two form-fit halves that pull apart along {}, with the split plane {}% along {}",
                                plan::round(share * 100.0),
                                axis_name(choice.world_axis),
                                plan::round(pct),
                                axis_name(choice.world_axis)
                            ));
                            chosen_split = Some((choice, plan));
                            ("split", "split", local_bounds.max[2])
                        }
                        Err(_) => {
                            notes.push(format!(
                                "the silhouette cradle would be loose (its narrowest slice fills {}% of its outline), but the shell is too short for split keys and bolt ears: the straight-walled silhouette cradle is used",
                                plan::round(share * 100.0)
                            ));
                            ("silhouette", "silhouette", local_bounds.max[2])
                        }
                    },
                    None => {
                        notes.push(format!(
                            "the silicone locks along all three pull axes, so no two-piece split is possible: the straight-walled silhouette cradle is used (its narrowest slice fills {}% of its outline)",
                            plan::round(share * 100.0)
                        ));
                        ("silhouette", "silhouette", local_bounds.max[2])
                    }
                }
            }
        }
    };
    if chosen == "tight" && local_bounds.max[2] - rim > 0.1 {
        notes.push(format!(
            "the tight pocket's rim stops {} mm below the pour side, where the silicone rounds inward above its widest section: the top stays open there",
            plan::round(local_bounds.max[2] - rim)
        ));
    }
    if dir.axis != 2 || dir.sign < 0.0 {
        let base_axis = ["X", "Y", "Z"][dir.axis];
        let base_sign = if (0..3).any(|i| dir.outward()[i] < 0.0) { "+" } else { "-" };
        let plane = if dir.axis == 2 { "XY" } else { "a vertical world plane" };
        notes.push(format!(
            "the pour side is {}: the cradle's base is on the {base_sign}{base_axis} side ({plane}), with the silicone left in its place; rotate the shell and silicone together to stand it on that base, or use pour_from: +Z",
            dir.label()
        ));
    }
    let method_label = "outline";
    let mut plan = if chosen == "silhouette" {
        let base = grown_shadow_loops(&local_mesh, local_bounds, o.clearance + o.shell_wall + o.foot_margin);
        let outer = grown_shadow_loops(&local_mesh, local_bounds, o.clearance + o.shell_wall);
        let inner = grown_shadow_loops(&local_mesh, local_bounds, o.clearance);
        let pairs = pair_loops(outer, inner);
        BuildPlan::Silhouette { base, pairs, bottom, floor_top, rim }
    } else {
        let slabs = ring_slabs(&local_mesh, local_bounds, o.clearance, o.shell_wall, o.outline_density.slabs(), floor_top, rim);
        let floor_loops = grown_shadow_loops(&local_mesh, local_bounds, o.clearance + o.shell_wall + o.foot_margin);
        BuildPlan::Outline { slabs, floor_loops, bottom, floor_top, rim }
    };
    let ribs_on = ribs_on(o.ribs, total_volume, local_bounds);
    let mut est = 14usize; // progress, rename, colour, final measure, reveal and headroom
    match &plan {
        BuildPlan::Outline { slabs, floor_loops, .. } => {
            est += 3 + floor_loops.len() + slabs.iter().map(|s| 3 + 2 * s.rings.len()).sum::<usize>() + 2;
        }
        BuildPlan::Silhouette { base, pairs, .. } => {
            est += 3 + base.len() + 3 + 2 * pairs.len() + 3;
        }
    }
    est += rib_count(local_bounds, ribs_on);
    if o.notch {
        est += 2;
    }
    if let Some((_, sp)) = &chosen_split {
        est += sp.pads.len() + 2 + 2 * sp.key_centers.len() + sp.bolt_centers.len() + 4;
    }
    est += 10;
    if host::calls() + est > 256 {
        return Err(invalid(
            "outline_density",
            format!(
                "this support shell needs about {} host calls in all, more than the 256 one run may make: use standard outline density, fewer ribs, or no split/notches",
                host::calls() + est
            ),
        ));
    }
    let notch_axis = if chosen == "split" {
        match chosen_split.as_ref().map(|(choice, _)| choice.local_axis) {
            Some(0) => 0,
            _ => 1,
        }
    } else if local_bounds.size(0) >= local_bounds.size(1) {
        1
    } else {
        0
    };
    step(0.15, "Building the support shell")?;
    let built = match &mut plan {
        BuildPlan::Outline { slabs, floor_loops, bottom, floor_top, rim } => build_outline_shell(dir, slabs, floor_loops, *bottom, *floor_top, *rim)?,
        BuildPlan::Silhouette { base, pairs, bottom, floor_top, rim } => build_silhouette_shell(dir, base, pairs, *bottom, *floor_top, *rim)?,
    };
    let shell = built.body.clone();
    let mut ribs_added = 0usize;
    if ribs_on {
        ribs_added = add_ribs(dir, &shell, local_bounds, o, grid.cell, built.bottom, built.rim)?;
    }
    let notches_added = if o.notch {
        cut_notches(dir, &shell, local_bounds, o, grid.cell, built.floor_top, built.rim, notch_axis)?
    } else {
        0
    };
    step(0.8, "Finishing the support shell")?;
    let (final_names, piece_pulls): (Vec<String>, Vec<Option<String>>) = if let Some((choice, sp)) = &chosen_split {
        let (names, pull_a, pull_b) = execute_split(dir, &shell, o, sp, choice.world_axis)?;
        (names, vec![Some(pull_a), Some(pull_b)])
    } else {
        let name = host::rename(&shell, "Support shell")?;
        host::colour(&name, SHELL_COLOUR)?;
        (vec![name], vec![None])
    };
    let refs: Vec<&str> = final_names.iter().map(String::as_str).collect();
    host::reveal(&refs)?;
    let final_measured = measure_bodies(&final_names)?;
    let total_shell: f64 = final_measured.iter().map(|m| m.volume).sum();
    let pieces: Vec<Value> = final_measured
        .iter()
        .zip(piece_pulls.iter())
        .map(|(m, pull)| {
            let bbox_mm = [0, 1, 2].map(|i| plan::round(m.max[i] - m.min[i]));
            let mut v = json!({
                "name": m.name,
                "volume_mm3": plan::round(m.volume),
                "bbox_mm": bbox_mm,
                "bbox": {"min": m.min.map(plan::round), "max": m.max.map(plan::round)}
            });
            if let Some(p) = pull {
                v["pull"] = json!(p);
            }
            v
        })
        .collect();
    let r = plan::round;
    let name_list = final_names.join(" and ");
    let extra = if o.inserts.is_empty() { String::new() } else { format!(" and {} attached insert{}", o.inserts.len(), if o.inserts.len() == 1 { "" } else { "s" }) };
    let summary = match chosen {
        "split" => format!(
            "Made {name_list} round {body}{extra}: two form-fit halves split along {}, with {} mm clearance and a {} mm wall.",
            axis_name(chosen_split.as_ref().map(|(choice, _)| choice.world_axis).unwrap_or(2)),
            r(o.clearance), r(o.shell_wall)
        ),
        "tight" => format!(
            "Made {name_list} round {body}{extra}: a tight one-piece cradle, with {} mm clearance and a {} mm wall.",
            r(o.clearance), r(o.shell_wall)
        ),
        _ => format!(
            "Made {name_list} round {body}{extra}: a one-piece silhouette cradle, with {} mm clearance and a {} mm wall.",
            r(o.clearance), r(o.shell_wall)
        ),
    };
    let ml = total_shell / PART_MM3_PER_ML;
    Ok(json!({
        "summary": summary,
        "body": body,
        "inserts": o.inserts,
        "fit": fit_used,
        "shell_method": method_label,
        "pour_from": dir.label(),
        "base_side": world_label(dir.outward().map(|x| -x)),
        "clearance": r(o.clearance),
        "shell_wall": r(o.shell_wall),
        "base_thickness": r(o.base_thickness),
        "foot_margin": r(o.foot_margin),
        "ribs": {"mode": match o.ribs { Ribs::Auto => "auto", Ribs::On => "on", Ribs::Off => "off" }, "count": ribs_added},
        "finger_notches": notches_added,
        "split_pull": chosen_split.as_ref().map(|(choice, _)| axis_name(choice.world_axis)),
        "split_plane": chosen_split.as_ref().map(|(choice, _)| split_plane_reply(dir, local_bounds, *choice)),
        "pieces": pieces,
        "filament": {
            "ml": r(ml),
            "g": r(ml * PLA_G_CM3),
            "note": "solid volume; a printed infill uses less"
        },
        "silicone_volume_mm3": r(silicone.volume),
        "notes": notes,
        "host_calls": host::calls()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_grid(lo: [f64; 3], hi: [f64; 3]) -> (Mesh, Bounds, ShapeGrid) {
        let mesh = crate::mesh::tests::cuboid(lo, hi);
        let bounds = Bounds { min: lo, max: hi };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        (mesh, bounds, grid)
    }

    #[test]
    fn a_box_drops_in_and_has_a_full_height_tight_rim() {
        let (_, bounds, grid) = box_grid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let rim = grid.tight_rim().unwrap();
        assert!((rim - bounds.max[2]).abs() <= grid.dw, "rim {rim}");
        assert!(grid.min_fill_share() > 0.95);
    }

    #[test]
    fn a_wide_base_with_a_narrow_top_locks_a_tight_pocket() {
        // A stepped shape: wide base 10 mm high, then a narrow post to 30 mm.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 30.0, 10.0]),
            crate::mesh::tests::cuboid([10.0, 10.0, 10.0], [20.0, 20.0, 30.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 30.0, 30.0] };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        let rim = grid.tight_rim().unwrap();
        assert!(rim <= 11.0 && rim >= 9.0, "rim {rim}");
        assert!(grid.min_fill_share() < LOOSE_SHARE);
    }

    #[test]
    fn a_closed_hollow_cup_keeps_its_interior_filled_for_the_checks() {
        // A closed hollow shell: outer 20 mm box with an 8 mm cavity, built from non-overlapping
        // walls so columns through the cavity see the two separate runs (bottom and top).
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [6.0, 20.0, 20.0]),
            c([14.0, 0.0, 0.0], [20.0, 20.0, 20.0]),
            c([6.0, 0.0, 0.0], [14.0, 6.0, 20.0]),
            c([6.0, 14.0, 0.0], [14.0, 20.0, 20.0]),
            c([6.0, 6.0, 0.0], [14.0, 14.0, 6.0]),
            c([6.0, 6.0, 14.0], [14.0, 14.0, 20.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 20.0] };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        assert!(grid.min_fill_share() > 0.95);
        assert!(grid.tight_rim().unwrap() > 19.0);
    }

    #[test]
    fn ring_slabs_follow_a_box_and_leave_a_pocket() {
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 10.0] };
        let slabs = ring_slabs(&mesh, bounds, 0.3, 3.0, 6, -0.3, 10.0);
        assert_eq!(slabs.len(), 6);
        for s in &slabs {
            assert!(!s.rings.is_empty());
            for (outer, inner) in &s.rings {
                assert!(signed_area(outer) > 0.0);
                let inner = inner.as_ref().expect("a ring slab has an inner loop");
                assert!(signed_area(inner) > 0.0);
                assert!(signed_area(outer) > signed_area(inner));
            }
        }
        // The outer loop reaches out by about clearance + wall, the inner by about clearance.
        let mid = &slabs[3].rings[0];
        let outer_lo = mid.0.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let inner_lo = mid.1.as_ref().unwrap().iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        assert!(outer_lo < -2.5 && outer_lo > -5.0, "outer {outer_lo}");
        assert!(inner_lo <= 0.05 && inner_lo > -1.2, "inner {inner_lo}");
    }

    #[test]
    fn automatic_ribs_follow_volume_and_span_and_can_be_forced() {
        let small = Bounds { min: [0.0, 0.0, 0.0], max: [50.0, 40.0, 30.0] };
        let long = Bounds { min: [0.0, 0.0, 0.0], max: [130.0, 40.0, 30.0] };
        assert!(!ribs_on(Ribs::Auto, 40_000.0, small));
        assert!(ribs_on(Ribs::Auto, HEAVY_VOLUME_MM3, small));
        assert!(ribs_on(Ribs::Auto, 40_000.0, long));
        assert!(ribs_on(Ribs::On, 40_000.0, small));
        assert!(!ribs_on(Ribs::Off, HEAVY_VOLUME_MM3, long));
        assert_eq!(rib_count(small, true), 8);
        assert_eq!(rib_count(small, false), 0);
    }

    #[test]
    fn a_box_splits_along_the_first_clear_axis_near_its_middle() {
        let o = Options::read(&json!({})).unwrap();
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [20.0, 16.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 16.0, 10.0] };
        let choice = choose_split(&o, &mesh, bounds, Direction::TOP, -3.3, 10.0).unwrap().expect("box splits");
        assert_eq!(choice.world_axis, 0);
        assert_eq!(choice.local_axis, 0);
        assert!((choice.plane - 10.0).abs() < 0.5, "plane {}", choice.plane);
        assert!(choice.balance < 0.03, "balance {}", choice.balance);
    }

    #[test]
    fn split_pads_follow_an_off_center_plane_and_refuse_a_plane_at_the_end() {
        let o = Options::read(&json!({})).unwrap();
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [40.0, 30.0, 20.0] };
        let sp = plan_split(bounds, &o, Direction::TOP, 0, 30.0, -3.3, 20.0, 0.3).unwrap();
        assert_eq!(sp.s_local, 0);
        assert!((sp.s_mid - 30.0).abs() < 1e-9);
        assert!(sp.key_centers.iter().all(|c| (c[0] - 30.0).abs() < 1e-9));
        assert!(sp.bolt_centers.iter().all(|c| (c[0] - 30.0).abs() < 1e-9));
        assert!(sp.pads.iter().all(|p| p.lo[0] <= 30.0 && p.hi[0] >= 30.0));
        // Horizontal plane near an end: the pads would not fit on one side, so it is refused.
        let err = plan_split(bounds, &o, Direction::TOP, 2, -1.0, -3.3, 20.0, 0.3);
        assert!(err.is_err());
        let sp2 = plan_split(bounds, &o, Direction::TOP, 2, 8.0, -3.3, 20.0, 0.3).unwrap();
        assert_eq!(sp2.s_local, 2);
        assert!(sp2.key_centers.iter().all(|c| (c[2] - 8.0).abs() < 1e-9));
    }
}
