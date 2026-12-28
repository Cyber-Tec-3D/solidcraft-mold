//! Bolts and bases for a finished mold in two halves (a silicone mold's mother mold, a casting mold):
//! lugs across the parting to bolt the halves together, a base plate the mold sits in and bolts to,
//! with a sealing ridge where the silicone comes out at that side, and holes for rods in line with the
//! part's round holes. `docs/bolts-base-plan.md` says why it is a tool of its own.
//!
//! The base with its rim, ridge and lugs, and the rods, follow ideas of Mould Maker by Mot
//! (<https://github.com/Mechmoth/solidcraft-mould-maker>); none of its code is used.
//!
//! The mold's outside is square to the axes, so everything here is worked out in the design's own
//! coordinates, axis by axis. What is above [`make`] makes no host calls: tested natively.

use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::plan::{Frame, round};
use crate::round_mold::{bolt_length, clearance};
use serde_json::{Value, json};

const NAMES: [&str; 3] = ["X", "Y", "Z"];

type Box3 = ([f64; 3], [f64; 3]);

/// Between two lugs, and between a lug and the base, each side, mm: the bolts pull the mold's own faces
/// together, not the lugs.
const SHY: f64 = 0.1;
/// How far a lug goes into the wall it stands on, mm.
const ROOT: f64 = 1.0;
/// Round the mold in the base's rim, mm.
const PLAY: f64 = 0.3;
/// The base's rim, mm thick.
const RIM: f64 = 3.0;
/// The sealing ridge on the base (wide, high) and its groove in the mold (wide, deep), mm.
const RIDGE: (f64, f64) = (1.2, 1.0);
const GROOVE: (f64, f64) = (1.8, 1.4);
/// The most rods a run makes room for.
const MOST_RODS: usize = 8;

/// How far the mold's faces may be apart at an opening and still be only a joint between two pieces, mm.
const JOINT: f64 = 0.8;

const BASE_COLOUR: &str = "#8fb3d1";

/// One axis and the way along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub axis: usize,
    pub sign: f64,
}

impl Way {
    /// `d` along it from `from`.
    fn at(self, from: f64, d: f64) -> f64 {
        from + self.sign * d
    }
    fn end(self, b: &Box3) -> f64 {
        if self.sign > 0.0 { b.1[self.axis] } else { b.0[self.axis] }
    }
    fn back(self) -> Way {
        Way { sign: -self.sign, ..self }
    }
    fn name(self) -> String {
        format!("{}{}", if self.sign > 0.0 { "+" } else { "-" }, NAMES[self.axis])
    }
}

/// A box from what it spans along each axis, either end first.
fn spans(list: [(usize, f64, f64); 3]) -> Box3 {
    let mut b = ([0.0; 3], [0.0; 3]);
    for (axis, p, q) in list {
        (b.0[axis], b.1[axis]) = (p.min(q), p.max(q));
    }
    b
}

fn around(a: &Box3, b: &Box3) -> Box3 {
    ([0, 1, 2].map(|i| a.0[i].min(b.0[i])), [0, 1, 2].map(|i| a.1[i].max(b.1[i])))
}

/// Area of the triangles lying flat at `level` along an axis.
fn flat_at(m: &Mesh, axis: usize, level: f64) -> f64 {
    let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
    m.triangles
        .iter()
        .map(|t| t.map(|k| m.points[k]))
        .filter(|t| t.iter().all(|p| (p[axis] - level).abs() < 0.01))
        .map(|[p, q, r]| ((q[i] - p[i]) * (r[j] - p[j]) - (q[j] - p[j]) * (r[i] - p[i])).abs() / 2.0)
        .sum()
}

/// Where two halves meet: the axis they part along, the parting's place on it, and whether the first is on
/// its low side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seam {
    pub axis: usize,
    pub at: f64,
    pub first_low: bool,
}

/// The parting between two halves in their places. Keys stand proud of one of them, so of the two ends
/// that meet the parting is the one with the flat face.
pub fn seam(a: &Mesh, b: &Mesh) -> Option<Seam> {
    let (ba, bb) = (a.bounds(), b.bounds());
    let mut best: Option<(f64, Seam)> = None;
    for axis in 0..3 {
        for first_low in [true, false] {
            let ((low, lb), (high, hb)) = if first_low { ((a, &ba), (b, &bb)) } else { ((b, &bb), (a, &ba)) };
            // One begins about where the other ends, and each has a side of its own.
            let (end, start) = (lb.1[axis], hb.0[axis]);
            let depth = (end - lb.0[axis]).min(hb.1[axis] - start);
            if start > end + 0.05 || end - start > 0.5 * depth || lb.0[axis] >= start || hb.1[axis] <= end {
                continue;
            }
            for at in [start, end] {
                let area = flat_at(low, axis, at).min(flat_at(high, axis, at));
                if area > 1.0 && best.is_none_or(|x| area > x.0) {
                    best = Some((area, Seam { axis, at, first_low }));
                }
            }
        }
    }
    best.map(|x| x.1)
}

/// A half's material seen along an axis, to tell where its side is whole.
pub struct Side<'a> {
    columns: Columns<'a>,
    frame: Frame,
}

impl<'a> Side<'a> {
    /// `seen` is the half's mesh in `frame`.
    pub fn new(seen: &'a Mesh, frame: Frame) -> Side<'a> {
        Side { columns: Columns::new(seen), frame }
    }
    /// Whether the half has 2 mm of wall behind `face` all over a rectangle of its side.
    pub fn whole(&self, way: Way, face: f64, over: &Box3) -> bool {
        let (lo, hi) = (self.frame.local(over.0), self.frame.local(over.1));
        let steps = |k: usize| ((hi[k] - lo[k]) / 2.0).ceil().max(1.0) as usize;
        let place = |k: usize, i: usize, n: usize| lo[k] + 0.05 + (hi[k] - lo[k] - 0.1) * i as f64 / n as f64;
        let (n, m) = (steps(0), steps(1));
        (0..=n).all(|i| {
            (0..=m).all(|j| {
                let runs = self.columns.runs(place(0, i, n), place(1, j, m));
                let run = if way.sign > 0.0 { runs.last() } else { runs.first() };
                run.is_some_and(|r| (if way.sign > 0.0 { r.1 } else { r.0 } - face).abs() < 0.05 && r.1 - r.0 >= 2.0)
            })
        })
    }
}

/// Whether a rod's hole would come out across the edge of another opening in the mold's side (a pour
/// hole, a vent, a door): there is wall round part of it and none round the rest. No wall at all is the mold's
/// own open side.
fn breaks_in(halves: &[Side; 2], way: Way, face: f64, rod: &Rod) -> bool {
    let wall = |k: usize| {
        let (s, c) = (k as f64 * std::f64::consts::TAU / 24.0 + 0.01).sin_cos();
        halves.iter().any(|h| {
            let p = h.frame.local(rod.at);
            let reach = rod.d / 2.0 + 0.8;
            let runs = h.columns.runs(p[0] + reach * c, p[1] + reach * s);
            let run = if way.sign > 0.0 { runs.last() } else { runs.first() };
            run.is_some_and(|r| (if way.sign > 0.0 { r.1 } else { r.0 } - face).abs() < 0.05)
        })
    };
    let round = (0..24).filter(|&k| wall(k)).count();
    round > 0 && round < 24
}

/// Whether the mold has an opening at a side, such as a pour hole or a vent: a place on it with no wall there and
/// no other piece, wider than the joint between two pieces. `halves` are those that reach the side, each with its
/// box, and `others` the boxes of the pieces and the silicone.
fn opening(halves: &[(&Side, &Box3)], way: Way, face: f64, others: &[Box3]) -> bool {
    let (i, j) = ((way.axis + 1) % 3, (way.axis + 2) % 3);
    let flush: Vec<&Box3> = others.iter().filter(|b| (way.end(b) - face).abs() < 0.05).collect();
    let within = |b: &Box3, p: [f64; 3], by: f64| [i, j].iter().all(|&k| p[k] > b.0[k] + by && p[k] < b.1[k] - by);
    let bare = |p: [f64; 3]| {
        !flush.iter().any(|b| within(b, p, 0.0))
            && !halves.iter().any(|(h, _)| {
                let q = h.frame.local(p);
                let runs = h.columns.runs(q[0], q[1]);
                let run = if way.sign > 0.0 { runs.last() } else { runs.first() };
                run.is_some_and(|r| (if way.sign > 0.0 { r.1 } else { r.0 } - face).abs() < 0.05)
            })
    };
    halves.iter().any(|(_, b)| {
        let steps = |k: usize| ((b.1[k] - b.0[k]).ceil() as usize).clamp(1, 150);
        let at = |k: usize, n: usize| b.0[k] + (b.1[k] - b.0[k]) * (n as f64 + 0.5) / steps(k) as f64;
        (0..steps(i)).any(|m| {
            (0..steps(j)).any(|n| {
                let mut p = [face; 3];
                (p[i], p[j]) = (at(i, m), at(j, n));
                // Off the mold's own edges, and open all round.
                within(b, p, JOINT + 0.2)
                    && bare(p)
                    && [(JOINT, 0.0), (-JOINT, 0.0), (0.0, JOINT), (0.0, -JOINT)].iter().all(|d| {
                        let mut q = p;
                        q[i] += d.0;
                        q[j] += d.1;
                        bare(q)
                    })
            })
        })
    })
}

/// Up to `count` places for something `wide` between `lo` and `hi`, evenly spread, each moved within its own
/// share to where `free` lets it stand.
pub fn places(lo: f64, hi: f64, wide: f64, count: usize, free: &dyn Fn(f64) -> bool) -> Vec<f64> {
    if hi - lo < wide || count == 0 {
        return Vec::new();
    }
    let n = count.min(((hi - lo) / wide) as usize);
    let share = (hi - lo) / n as f64;
    (0..n)
        .filter_map(|k| {
            // The end ones out at the ends: that is where a parting opens.
            let (from, to) = (lo + k as f64 * share + wide / 2.0, lo + (k + 1) as f64 * share - wide / 2.0);
            let want = if n == 1 { (from + to) / 2.0 } else { lo + wide / 2.0 + (hi - lo - wide) * k as f64 / (n - 1) as f64 };
            let steps = (to - from).ceil() as usize;
            let mut at: Vec<f64> = (0..=steps).map(|i| from + (to - from) * i as f64 / steps.max(1) as f64).collect();
            at.push(want);
            at.sort_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()));
            at.into_iter().find(|&x| free(x))
        })
        .collect()
}

/// A lug's sizes from its bolt, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lug {
    pub hole: f64,
    /// The room for a washer and a socket.
    pub seat: f64,
    /// What the bolt holds, how far it stands out, and how wide it is.
    pub thick: f64,
    pub out: f64,
    pub wide: f64,
}

impl Lug {
    pub fn new(bolt: f64) -> Lug {
        let seat = 2.2 * bolt + 2.0;
        Lug { hole: clearance(bolt), seat, thick: (1.5 * bolt).max(5.0), out: seat + 2.0, wide: seat + 4.0 }
    }
}

/// Why a half with `room` left beside the parting is too thin for a lug, and what to do: `deep` is all of it, and
/// `rim` the height of the base's rim when that is what takes the rest.
fn too_thin(half: &str, deep: f64, room: f64, rim: Option<f64>, bolt: f64) -> String {
    let thick = Lug::new(bolt).thick;
    let mut ways = Vec::new();
    // A lower rim that still holds the mold in its place.
    let lower = ((deep - 1.0 - thick) * 10.0 + 1e-6).floor() / 10.0;
    if rim.is_some() && lower >= 2.0 {
        ways.push(format!("make the rim {lower} mm high or lower"));
    }
    if let Some(b) = [5.0, 4.0, 3.0].into_iter().find(|&b| b < bolt && Lug::new(b).thick <= room) {
        ways.push(format!("choose M{b} bolts"));
    }
    if rim.is_some() && deep >= thick {
        ways.push("put the base on another side".into());
    }
    ways.push("choose no bolts and clamp the halves".into());
    format!(
        "`{half}` is {} mm thick from the parting{}, and a lug for M{bolt} takes {} mm: {}",
        round(deep),
        rim.map_or(String::new(), |r| format!(", {} mm of it beside the base's rim", round(r + 1.0))),
        round(thick),
        ways.join(", or ")
    )
}

/// Why there is no room for a lug on the side `out`: it needs `deep` mm of whole wall, and `smaller` is a bolt whose
/// lug has room.
fn no_room(out: Way, lug: &Lug, deep: f64, smaller: Option<f64>) -> String {
    format!(
        "there is no room for a lug on the mold's {} side: it takes {} mm along the parting and {} mm of whole wall from the parting in each half. Choose {}",
        out.name(),
        round(lug.wide),
        round(deep),
        smaller.map_or("no bolts and clamp the halves".into(), |b| format!("M{b} bolts, or none"))
    )
}

/// How many bolts along a side.
fn per_side(length: f64, lug: &Lug, asked: usize) -> usize {
    match asked {
        0 if length < 2.0 * lug.wide + 10.0 => 1,
        0 => ((length / 80.0).ceil() as usize + 1).min(5),
        n => n,
    }
}

/// The room a bolt's head takes with its washer under it, mm: an M6 washer is 1.8 at the most.
fn head(bolt: f64) -> f64 {
    bolt + 2.0
}

/// Whether two halves have lugs from an earlier run: only those stand [`SHY`] back from the parting, on both.
fn has_lugs(meshes: &[Mesh; 2], seam: &Seam, into: &[Way; 2]) -> bool {
    (0..2).all(|h| flat_at(&meshes[h], seam.axis, into[h].at(seam.at, SHY)) > 20.0)
}

/// A sealing ridge's middle line round the silicone, halfway to the mold's outside; None where the mold is
/// too narrow beside it, or the silicone doesn't come out at that side.
pub fn ridge(mold: &Box3, silicone: &Box3, side: Way) -> Option<Box3> {
    if (side.end(mold) - side.end(silicone)).abs() > 0.05 {
        return None;
    }
    let mut line = *mold;
    for i in (0..3).filter(|i| *i != side.axis) {
        let (low, high) = (silicone.0[i] - mold.0[i], mold.1[i] - silicone.1[i]);
        if low.min(high) < GROOVE.0 + 3.0 {
            return None;
        }
        line.0[i] += low / 2.0;
        line.1[i] -= high / 2.0;
    }
    Some(line)
}

/// A straight round hole through the part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rod {
    pub axis: usize,
    pub at: [f64; 3],
    pub d: f64,
}

impl Rod {
    /// How far apart the middles of two rods along the same axis are.
    fn apart(&self, other: &Rod) -> f64 {
        let (i, j) = ((self.axis + 1) % 3, (self.axis + 2) % 3);
        (self.at[i] - other.at[i]).hypot(self.at[j] - other.at[j])
    }
    /// Whether one rod goes through both: the holes are in line and as wide.
    fn same(&self, other: &Rod) -> bool {
        self.axis == other.axis && self.apart(other) < 0.05 && (self.d - other.d).abs() < 0.05
    }
    /// Whether the rods would run into each other: they go through the whole mold, so rods along different
    /// axes always pass, and only how far apart they pass counts.
    fn clashes(&self, other: &Rod) -> bool {
        let apart = if self.axis == other.axis {
            self.apart(other)
        } else {
            let i = 3 - self.axis - other.axis;
            (self.at[i] - other.at[i]).abs()
        };
        !self.same(other) && apart < (self.d + other.d) / 2.0 + 0.3
    }
}

/// The rods for the part's holes from `inspect.holes`, one for holes as wide in one line, and how many
/// holes get none: blind, slanted, stepped, threaded, under 2 mm, or in the way of another's rod.
pub fn rods(reply: &Value) -> (Vec<Rod>, usize) {
    let holes: Vec<Option<Rod>> = reply["holes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| {
            let (at, a, d) = (host::triple(&h["center"])?, host::triple(&h["axis"])?, h["diameter"].as_f64()?);
            let axis = (0..3).find(|&i| a[i].abs() > 0.99999)?;
            let plain = ["counterbore", "countersink", "thread"].iter().all(|k| h[k].is_null());
            (h["through"] == true && plain && d >= 2.0).then_some(Rod { axis, at, d })
        })
        .collect();
    let (mut out, mut left) = (Vec::<Rod>::new(), 0);
    for h in &holes {
        match h {
            Some(r) if holes.iter().flatten().any(|x| r.clashes(x)) => left += 1,
            Some(r) if out.iter().any(|x| r.same(x)) => {}
            Some(r) if out.len() < MOST_RODS => out.push(*r),
            _ => left += 1,
        }
    }
    (out, left)
}

#[derive(Clone, Debug)]
pub struct Options {
    pub bodies: Vec<String>,
    pub silicone: Vec<String>,
    pub part: Vec<String>,
    /// The bolt's size, 0 for none.
    pub bolt: f64,
    /// Bolts along each side of the parting; 0 to choose.
    pub per_side: usize,
    /// The sides that get a base.
    pub bases: Vec<Way>,
    pub thick: f64,
    pub rim: f64,
    pub seal: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let bolt = match p.get("bolt").and_then(Value::as_str).unwrap_or("M4") {
            "none" => 0.0,
            "M3" => 3.0,
            "M4" => 4.0,
            "M5" => 5.0,
            "M6" => 6.0,
            other => return Err(invalid("bolt", format!("`{other}` is not M3, M4, M5, M6 or none"))),
        };
        let side = match p.get("base_side").and_then(Value::as_str).unwrap_or("-Z") {
            "-Z" => Way { axis: 2, sign: -1.0 },
            "+Z" => Way { axis: 2, sign: 1.0 },
            "-X" => Way { axis: 0, sign: -1.0 },
            "+X" => Way { axis: 0, sign: 1.0 },
            "-Y" => Way { axis: 1, sign: -1.0 },
            "+Y" => Way { axis: 1, sign: 1.0 },
            other => return Err(invalid("base_side", format!("`{other}` is not a side"))),
        };
        let bases = match p.get("bases").and_then(Value::as_str).unwrap_or("one") {
            "none" => vec![],
            "one" => vec![side],
            "both" => vec![side, side.back()],
            other => return Err(invalid("bases", format!("`{other}` is not none, one or both"))),
        };
        let count = num(p, "bolts_per_side", 0.0);
        if !(0.0..=8.0).contains(&count) || count.fract() != 0.0 {
            return Err(invalid("bolts_per_side", "give 1 to 8, or 0 to let the tool choose"));
        }
        let o = Options {
            bodies: host::picked_bodies(p, "bodies")?,
            silicone: host::picked_bodies(p, "silicone")?,
            part: host::picked_bodies(p, "part")?,
            bolt,
            per_side: count as usize,
            bases,
            thick: positive(p, "base_thickness", 12.0)?,
            rim: positive(p, "rim_height", 6.0)?,
            seal: flag(p, "seal", true),
        };
        if o.bolt == 0.0 && o.bases.is_empty() && o.part.is_empty() {
            return Err(invalid("bolt", "nothing to make: choose bolts, a base, or a part with holes for rods"));
        }
        let least = if o.bolt > 0.0 { head(o.bolt) + 3.0 } else { 2.0 };
        if !o.bases.is_empty() && o.thick < least {
            return Err(invalid("base_thickness", format!("make the base {} mm or thicker, so the bolt heads sink into it", round(least))));
        }
        Ok(o)
    }
}

/// A lug standing on a side of a half.
#[derive(Clone, Copy, Debug)]
struct Stand {
    /// From the parting into the half, and how deep the half is that way.
    into: Way,
    from: f64,
    depth: f64,
    /// Out of the side it stands on.
    out: Way,
    face: f64,
    /// Along the side: from, to.
    along: (usize, f64, f64),
}

/// Makes a lug `flat` long from the parting, its far end sloped back to the wall at 45 degrees so that the
/// half still prints with its parting face up.
fn lug_body(s: &Stand, flat: f64, out: f64) -> Result<String, PluginError> {
    let long = (flat + out).min(s.depth);
    let (axis, r0, r1) = s.along;
    let b = spans([
        (s.into.axis, s.into.at(s.from, SHY), s.into.at(s.from, long)),
        (s.out.axis, s.out.at(s.face, -ROOT), s.out.at(s.face, out)),
        (axis, r0, r1),
    ]);
    let body = host::block(b.0, b.1, "Mold lug")?;
    if long > flat {
        let far = 3.0 * (flat + out);
        let c = spans([
            (s.into.axis, s.into.at(s.from, flat), s.into.at(s.from, flat + far)),
            (s.out.axis, s.out.at(s.face, out - far), s.out.at(s.face, out + far)),
            (axis, r0.min(r1) - 1.0, r0.max(r1) + 1.0),
        ]);
        let slope = host::block(c.0, c.1, "Mold lug slope")?;
        // Turned about the edge where the flat ends, from into the half toward out of its side.
        let hand = if s.into.axis == (axis + 1) % 3 { 1.0 } else { -1.0 };
        let mut origin = [0.0; 3];
        origin[s.into.axis] = s.into.at(s.from, flat);
        origin[s.out.axis] = s.out.at(s.face, out);
        run("solid.move", json!({
            "bodies": [slope], "axis": Frame::new(axis).normal(), "angle": format!("{} deg", 45.0 * hand * s.into.sign * s.out.sign), "origin": origin
        }))?;
        host::cut(&body, &[&slope])?;
    }
    Ok(body)
}

/// A drill from `from` to `to` along an axis, through `at` across it.
fn drill(axis: usize, at: [f64; 3], from: f64, to: f64, d: f64) -> Result<String, PluginError> {
    let mut base = at;
    base[axis] = from.min(to);
    let made = run("solid.cylinder", json!({"diameter": d, "height": (to - from).abs(), "base": base, "axis": (NAMES[axis]), "body_name": "Mold drill"}))?;
    host::created(&made, "solid.cylinder")
}

fn join(target: &str, tools: &[String]) -> Result<(), PluginError> {
    if tools.is_empty() {
        return Ok(());
    }
    run("solid.combine", json!({"target": target, "tools": tools, "operation": "join"})).map(|_| ())
}

fn cut(target: &str, tools: &[String]) -> Result<(), PluginError> {
    if tools.is_empty() {
        return Ok(());
    }
    run("solid.combine", json!({"target": target, "tools": tools, "operation": "cut"})).map(|_| ())
}

/// Whether a piece meets the ridge round `line` on a base at `floor`: it comes down to the ridge's height, and
/// is not all inside or all outside it.
fn on_ridge(piece: &Box3, line: &Box3, side: Way, floor: f64) -> bool {
    let across: Vec<usize> = (0..3).filter(|i| *i != side.axis).collect();
    let half = GROOVE.0 / 2.0;
    side.sign * (floor - side.end(piece)) < GROOVE.1
        && across.iter().all(|&i| piece.1[i] > line.0[i] - half && piece.0[i] < line.1[i] + half)
        && !across.iter().all(|&i| piece.0[i] > line.0[i] + half && piece.1[i] < line.1[i] - half)
}

/// A frame of ridge or groove round `line`: a box less a box, from `from` to `to` along the base's side.
fn band(line: &Box3, side: Way, wide: f64, from: f64, to: f64) -> Result<String, PluginError> {
    let grown = |by: f64, more: f64| {
        let mut b = *line;
        for i in 0..3 {
            b.0[i] -= by;
            b.1[i] += by;
        }
        (b.0[side.axis], b.1[side.axis]) = (from.min(to) - more, from.max(to) + more);
        b
    };
    let (outer, inner) = (grown(wide / 2.0, 0.0), grown(-wide / 2.0, 1.0));
    let body = host::block(outer.0, outer.1, "Mold seal")?;
    let hole = host::block(inner.0, inner.1, "Mold seal inside")?;
    host::cut(&body, &[&hole])?;
    Ok(body)
}

/// A way through a base's rim, on a mold with its foot in `foot`, for what is `wide` about `at` along `along` on
/// the side `out`, up to `past` out: from `low` above the base's floor to over the rim.
#[allow(clippy::too_many_arguments)]
fn gap(foot: &Box3, side: Way, out: Way, rim: f64, low: f64, past: f64, along: usize, at: f64, wide: f64) -> Box3 {
    let (floor, face) = (side.end(foot), out.end(foot));
    spans([
        (side.axis, side.at(floor, -low), side.at(floor, -rim - 1.0)),
        (out.axis, out.at(face, PLAY / 2.0), out.at(face, past + 1.0)),
        (along, at - wide / 2.0, at + wide / 2.0),
    ])
}

/// How low above a base's floor the rim has to go for a bolt's head, nut and washer on a lug whose seat is `seat`
/// above the floor; None where they clear the rim. Below 0 it goes into the plate's edge.
fn head_gap(seat: f64, rim: f64, bolt: f64) -> Option<f64> {
    let low = seat - head(bolt);
    (low < rim + 0.5).then_some(low)
}

/// Whether a base holds a door in: it comes out at the base's own side, or at another lower than the rim.
fn behind_rim(piece: &Box3, foot: &Box3, side: Way, rim: f64) -> bool {
    let short = side.sign * (side.end(foot) - side.end(piece));
    short.abs() < 0.05
        || short < rim
            && (0..3).filter(|i| *i != side.axis).any(|i| (piece.0[i] - foot.0[i]).abs() < 0.05 || (piece.1[i] - foot.1[i]).abs() < 0.05)
}

/// What a half gains: lugs to join, then holes to cut.
#[derive(Default)]
struct Work {
    add: Vec<String>,
    take: Vec<String>,
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let have = host::names()?;
    let named = |n: &str| have.iter().any(|h| h == n);
    // Left empty, the pieces go by the names the molds give them.
    let mut picked: Vec<String> = if o.bodies.is_empty() {
        have.iter().filter(|n| *n == "Mold top" || *n == "Mold bottom" || n.starts_with("Door ") || n.starts_with("Insert ")).cloned().collect()
    } else {
        o.bodies.clone()
    };
    // Picked twice, or the silicone among the pieces too.
    let silicone = o.silicone.first().cloned().or_else(|| {
        let known = if o.bodies.is_empty() { named("Silicone") } else { o.bodies.iter().any(|n| n == "Silicone") };
        known.then(|| "Silicone".to_string())
    });
    let mut seen = std::collections::HashSet::new();
    picked.retain(|n| !o.silicone.contains(n) && silicone.as_ref() != Some(n) && seen.insert(n.clone()));
    if picked.len() < 2 {
        return Err(invalid("bodies", "pick the mold's two halves (and its doors and inserts)"));
    }
    if have.iter().any(|n| n.starts_with("Mold base plate")) {
        return Err(invalid("bodies", "this design has a mold base plate already: undo that run, or delete the plate and make the mold again"));
    }

    step(0.0, "Reading the mold")?;
    let mut all: Vec<&str> = picked.iter().map(String::as_str).collect();
    all.extend(silicone.as_deref());
    let measured = run("inspect.measure", json!({"bodies": all}))?;
    for name in &all {
        if let Some(body) = measured["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == **name) {
            host::refuse_mesh(name, body)?;
            host::solid_box_of(name, body)?;
        }
    }
    let boxes = host::boxes_in(&measured, &all)?;
    let volume = |n: &str| measured["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *n).and_then(|b| b["volume_mm3"].as_f64()).unwrap_or(0.0);
    // The halves are the two biggest pieces.
    let mut order: Vec<usize> = (0..picked.len()).collect();
    order.sort_by(|&a, &b| volume(&picked[b]).total_cmp(&volume(&picked[a])));
    let halves = [order[0], order[1]];
    let meshes = [
        host::part_mesh(&picked[halves[0]], boxes[halves[0]].0, boxes[halves[0]].1)?,
        host::part_mesh(&picked[halves[1]], boxes[halves[1]].0, boxes[halves[1]].1)?,
    ];
    let seam = seam(&meshes[0], &meshes[1]).ok_or_else(|| {
        PluginError::Unsupported(format!(
            "`{}` and `{}` don't meet on a flat parting square to X, Y or Z: pick the two halves of a closed mold (not laid out for printing)",
            picked[halves[0]], picked[halves[1]]
        ))
    })?;
    let bx = [boxes[halves[0]], boxes[halves[1]]];
    let whole = around(&bx[0], &bx[1]);
    let into = [seam.first_low, !seam.first_low].map(|low| Way { axis: seam.axis, sign: if low { -1.0 } else { 1.0 } });
    if has_lugs(&meshes, &seam, &into) {
        return Err(invalid("bodies", "these halves have lugs from this tool already, which it would take for the mold's own outside: undo that run, then ask for the bolts, the bases and the rods all in one"));
    }
    let depth = [0, 1].map(|h| (into[h].end(&bx[h]) - seam.at).abs());

    // The bases' sides, and the halves that reach them.
    let feet: Vec<(Way, Vec<usize>)> =
        o.bases.iter().map(|side| (*side, (0..2).filter(|&h| (side.end(&bx[h]) - side.end(&whole)).abs() < 0.05).collect())).collect();
    let lug = Lug::new(o.bolt.max(3.0));
    // A lug beside a level parting stops above the base's rim.
    let deep = depth;
    let mut depth = depth;
    for (_, on) in feet.iter().filter(|f| f.0.axis == seam.axis) {
        on.iter().for_each(|&h| depth[h] -= o.rim + 1.0);
    }
    if o.bolt > 0.0 && let Some(h) = (0..2).find(|&h| depth[h] < lug.thick) {
        let rim = (depth[h] < deep[h]).then_some(o.rim);
        return Err(invalid("bolt", too_thin(&picked[halves[h]], deep[h], depth[h], rim, o.bolt)));
    }
    let views: Vec<[Mesh; 2]> = (0..3).map(|a| [0, 1].map(|h| meshes[h].local(Frame::new(a)))).collect();
    let sides: Vec<[Side; 2]> = (0..3).map(|a| [0, 1].map(|h| Side::new(&views[a][h], Frame::new(a)))).collect();
    let both_ways = |axis: usize| [-1.0, 1.0].map(|sign| Way { axis, sign });
    let level = |out: Way| (out.end(&bx[0]) - out.end(&bx[1])).abs() < 0.05;

    step(0.2, "Finding room for the lugs")?;
    let up = o.bases.first().map_or(if seam.axis == 2 { 0 } else { 2 }, |s| s.axis);
    let flat_parting = seam.axis == up;
    // The bolts to the base stand beside the parting where that runs up the mold, else on the two sides the
    // parting's own bolts don't use.
    let (across, foot_axis, line) = if flat_parting {
        // Along the longer sides.
        let (a, b) = ((up + 1) % 3, (up + 2) % 3);
        let size = |i: usize| whole.1[i] - whole.0[i];
        if size(a) <= size(b) { (a, b, b) } else { (b, a, a) }
    } else {
        let other = 3 - seam.axis - up;
        (other, other, up)
    };
    let rod_list = match o.part.first() {
        Some(part) => {
            let reply = run("inspect.holes", json!({"body": part}))?;
            if let Some(u) = reply["unchecked"].as_array().and_then(|u| u.first()) {
                let why = u["reason"].as_str().map_or(String::new(), |why| format!(" ({why})"));
                return Err(invalid("part", format!("the holes of `{part}` can't be read{why}: use a solid body, not a mesh")));
            }
            rods(&reply)
        }
        None => (Vec::new(), 0),
    };
    let (rod_list, crossed): ((Vec<Rod>, usize), usize) = {
        let (keep, drop): (Vec<Rod>, Vec<Rod>) =
            rod_list.0.iter().partition(|r| both_ways(r.axis).iter().all(|w| !breaks_in(&sides[r.axis], *w, w.end(&whole), r)));
        ((keep, rod_list.1), drop.len())
    };
    // No lug where a rod comes out.
    let clear_of_rods = |out: Way, over: &Box3| {
        rod_list.0.iter().filter(|r| r.axis == out.axis).all(|r| (0..3).filter(|i| *i != out.axis).any(|i| r.at[i] + r.d / 2.0 + 1.0 < over.0[i] || r.at[i] - r.d / 2.0 - 1.0 > over.1[i]))
    };
    let stand = |lug: &Lug, h: usize, out: Way, x: f64| Stand {
        into: into[h],
        from: seam.at,
        depth: depth[h],
        out,
        face: out.end(&bx[h]),
        along: (line, x - lug.wide / 2.0, x + lug.wide / 2.0),
    };
    // How deep from the parting a lug needs whole wall: its foot, and the slope of its back.
    let reach = |lug: &Lug, h: usize| (lug.thick + lug.out).min(depth[h]);
    let fits = |lug: &Lug, h: usize, out: Way, x: f64| {
        let s = stand(lug, h, out, x);
        let over = spans([
            (s.into.axis, s.into.at(s.from, 0.0), s.into.at(s.from, reach(lug, h))),
            (s.out.axis, s.face, s.face),
            s.along,
        ]);
        sides[s.out.axis][h].whole(s.out, s.face, &over) && clear_of_rods(s.out, &over)
    };

    // The base's bolts: (base, half, out, middle along its side).
    let nut = o.bolt + 6.0;
    let height = whole.1[up] - whole.0[up];
    let feet_take = o.rim.max(lug.thick) + nut;
    let bolted = o.bolt > 0.0 && !feet.is_empty() && (flat_parting || height - feet_take * feet.len() as f64 - 1.0 >= lug.wide);
    let mut foot_lugs: Vec<(usize, usize, Way, Box3, [f64; 3])> = Vec::new();
    let mut unbolted = false;
    if bolted {
        for (b, (side, on)) in feet.iter().enumerate() {
            let floor = side.end(&whole);
            let inward = side.back();
            let r = (inward.at(floor, SHY), inward.at(floor, lug.thick));
            for out in both_ways(foot_axis) {
                for &h in on {
                    let face = out.end(&bx[h]);
                    let (b3, at) = if flat_parting {
                        let mid = (bx[h].0[across] + bx[h].1[across]) / 2.0;
                        let b3 = spans([(across, mid - lug.wide / 2.0, mid + lug.wide / 2.0), (out.axis, out.at(face, -ROOT), out.at(face, lug.out)), (up, r.0, r.1)]);
                        (b3, mid)
                    } else {
                        let to = into[h].at(seam.at, (lug.wide + lug.out).min(depth[h]));
                        let b3 = spans([(seam.axis, seam.at, to), (out.axis, out.at(face, -ROOT), out.at(face, lug.out)), (up, r.0, r.1)]);
                        (b3, into[h].at(seam.at, lug.wide / 2.0))
                    };
                    let mut middle = [0.0; 3];
                    middle[if flat_parting { across } else { seam.axis }] = at;
                    middle[out.axis] = out.at(face, lug.out / 2.0);
                    if depth[h] < lug.wide && !flat_parting || !sides[out.axis][h].whole(out, face, &b3) || !clear_of_rods(out, &b3) {
                        unbolted = true;
                        continue;
                    }
                    foot_lugs.push((b, h, out, b3, middle));
                }
            }
        }
    }

    // The parting's bolts: clear of the bases' rims and of their bolts' nuts.
    let mut seam_lugs: Vec<(Way, f64)> = Vec::new();
    if o.bolt > 0.0 {
        let keep = |b: usize| if feet.get(b).is_none() { 1.0 } else if foot_lugs.iter().any(|f| f.0 == b) { feet_take } else { o.rim + 1.0 };
        let (mut lo, mut hi) = (whole.0[line] + 1.0, whole.1[line] - 1.0);
        if !flat_parting {
            for (b, (side, _)) in feet.iter().enumerate() {
                if side.sign < 0.0 { lo = whole.0[line] + keep(b) } else { hi = whole.1[line] - keep(b) }
            }
        }
        // Where along the side the lugs of a bolt this size go.
        let rooms = |lug: &Lug, out: Way| {
            let free = |x: f64| (0..2).all(|h| fits(lug, h, out, x));
            places(lo, hi, lug.wide, per_side(hi - lo, lug, o.per_side), &free)
        };
        for out in both_ways(across) {
            if !level(out) {
                continue;
            }
            seam_lugs.extend(rooms(&lug, out).into_iter().map(|x| (out, x)));
        }
        for out in both_ways(across) {
            if !seam_lugs.iter().any(|l| l.0 == out) {
                let smaller = [5.0, 4.0, 3.0].into_iter().find(|&b| b < o.bolt && both_ways(across).iter().all(|&out| level(out) && !rooms(&Lug::new(b), out).is_empty()));
                return Err(invalid("bolt", no_room(out, &lug, reach(&lug, 0).max(reach(&lug, 1)), smaller)));
            }
        }
    }
    host::limit_calls(invalid("bolts_per_side", "this takes more steps than SolidCraft lets one run make: fewer bolts, one base, or no rods (leave the part empty)"));

    step(0.4, "Making the lugs")?;
    let mut work: [Work; 2] = Default::default();
    for &(out, x) in &seam_lugs {
        for h in 0..2 {
            let s = stand(&lug, h, out, x);
            work[h].add.push(lug_body(&s, lug.thick, lug.out)?);
            let mut at = [0.0; 3];
            at[out.axis] = out.at(s.face, lug.out / 2.0);
            at[line] = x;
            let way = into[h];
            work[h].take.push(drill(seam.axis, at, way.at(seam.at, -1.0), way.at(seam.at, lug.thick + lug.out + 1.0), lug.hole)?);
            // Through the slope, so the washer has a flat seat and a socket gets in.
            work[h].take.push(drill(seam.axis, at, way.at(seam.at, lug.thick), way.at(seam.at, lug.thick + lug.out + 1.0), lug.seat)?);
        }
    }
    for (b, h, out, b3, at) in &foot_lugs {
        let side = feet[*b].0;
        let r = (b3.0[up], b3.1[up]);
        work[*h].add.push(if flat_parting {
            host::block(b3.0, b3.1, "Mold lug")?
        } else {
            lug_body(&Stand { into: into[*h], from: seam.at, depth: depth[*h], out: *out, face: out.end(&bx[*h]), along: (up, r.0, r.1) }, lug.wide, lug.out)?
        });
        let floor = side.end(&whole);
        work[*h].take.push(drill(up, *at, side.at(floor, 1.0), side.back().at(floor, lug.thick + 1.0), lug.hole)?);
    }

    step(0.6, "Making the base")?;
    let rubber = silicone.as_ref().map(|_| boxes[picked.len()]);
    let mut bases = Vec::new();
    // What is cut from each piece past its lugs.
    let mut drills: Vec<Vec<String>> = vec![Vec::new(); all.len()];
    let mut notes: Vec<String> = Vec::new();
    for (b, (side, on)) in feet.iter().enumerate() {
        let floor = side.end(&whole);
        let foot = on.iter().fold(bx[on[0]], |a, &h| around(&a, &bx[h]));
        let plate = |by: f64, from: f64, to: f64| {
            let mut p = ([0, 1, 2].map(|i| foot.0[i] - by), [0, 1, 2].map(|i| foot.1[i] + by));
            let (x, y) = (side.at(floor, from), side.at(floor, to));
            (p.0[up], p.1[up]) = (x.min(y), x.max(y));
            p
        };
        let block = |x: Box3, name: &str| host::block(x.0, x.1, name);
        let body = block(plate(PLAY + RIM, -o.rim, o.thick), "Mold base working")?;
        let pocket = block(plate(PLAY, -o.rim - 1.0, 0.0), "Mold base pocket")?;
        let mine: Vec<_> = foot_lugs.iter().filter(|f| f.0 == b).collect();
        let (mut ears, mut notches, mut holes) = (Vec::new(), Vec::new(), Vec::new());
        for out in both_ways(foot_axis) {
            // One ear for the lugs on a side, each with its way through the rim.
            let Some(over) = mine.iter().filter(|f| f.2 == out).map(|f| f.3).reduce(|a, b| around(&a, &b)) else { continue };
            let run_along = if flat_parting { across } else { seam.axis };
            let span = |by: f64| (run_along, (over.0[run_along] - by).max(foot.0[run_along] - PLAY - RIM), (over.1[run_along] + by).min(foot.1[run_along] + PLAY + RIM));
            let face = out.end(&foot);
            let ear = spans([span(3.0), (out.axis, face, out.at(face, lug.out + 1.0)), (up, side.at(floor, -o.rim), side.at(floor, o.thick))]);
            let notch = spans([span(0.5), (out.axis, out.at(face, -1.0), out.at(face, lug.out + 5.0)), (up, side.at(floor, -o.rim - 1.0), side.at(floor, 0.0))]);
            // Beside the notch the ear is only as high as the plate.
            let outer = face + out.sign * (PLAY + RIM);
            let trim = spans([span(4.0), (out.axis, outer, out.at(face, lug.out + 5.0)), (up, side.at(floor, -o.rim - 1.0), side.at(floor, 0.0))]);
            ears.push(block(ear, "Mold base ear")?);
            notches.push(block(notch, "Mold base notch")?);
            notches.push(block(trim, "Mold base trim")?);
        }
        // The rim gives way to rods that come out low in the mold's sides, and lets the base off with them in.
        for r in rod_list.0.iter().filter(|r| r.axis != up) {
            let wide = r.d + 0.3;
            let low = side.sign * (floor - r.at[up]) - wide / 2.0;
            if low < o.rim {
                for out in both_ways(r.axis) {
                    let along = 3 - up - r.axis;
                    notches.push(block(gap(&foot, *side, out, o.rim, low.max(0.0), (PLAY + RIM).max(lug.out + 1.0), along, r.at[along], wide), "Mold base rod gap")?);
                }
            }
        }
        // And to the heads and nuts of a level parting's bolts.
        if flat_parting {
            let seat = on.iter().map(|&h| deep[h] - lug.thick).fold(f64::INFINITY, f64::min);
            if let Some(low) = head_gap(seat, o.rim, o.bolt) {
                for &(out, x) in &seam_lugs {
                    notches.push(block(gap(&foot, *side, out, o.rim, low, PLAY + RIM, line, x, lug.seat + 1.0), "Mold base head gap")?);
                }
            }
        }
        for f in &mine {
            holes.push(drill(up, f.4, side.at(floor, -1.0), side.at(floor, o.thick + 1.0), lug.hole)?);
            holes.push(drill(up, f.4, side.at(floor, o.thick - head(o.bolt)), side.at(floor, o.thick + 1.0), lug.seat)?);
        }
        join(&body, &ears)?;
        join(&pocket, &notches)?;
        cut(&body, &[pocket])?;
        let seal = if o.seal { rubber.as_ref().and_then(|r| ridge(&foot, r, *side)) } else { None };
        if let Some(line) = &seal {
            join(&body, &[band(line, *side, RIDGE.0, side.at(floor, 0.5), side.at(floor, -RIDGE.1))?])?;
            // The doors and inserts that come down to the base stand on the ridge as well.
            for k in (0..picked.len()).filter(|&k| on_ridge(&boxes[k], line, *side, floor)) {
                let groove = band(line, *side, GROOVE.0, side.at(floor, 1.0), side.at(floor, -GROOVE.1))?;
                match halves.iter().position(|&h| h == k) {
                    Some(h) => work[h].take.push(groove),
                    None => drills[k].push(groove),
                }
            }
        }
        for k in (0..picked.len()).filter(|k| !halves.contains(k) && behind_rim(&boxes[*k], &foot, *side, o.rim)) {
            notes.push(format!("`{}` pulls out only with the {} base off: take the base off first", picked[k], side.name()));
        }
        // A rod lower than the ridge goes through that too: it fills the gap it makes.
        if seal.is_some() {
            for r in rod_list.0.iter().filter(|r| r.axis != up && side.sign * (floor - r.at[up]) - (r.d + 0.3) / 2.0 < RIDGE.1) {
                holes.push(drill(r.axis, r.at, foot.0[r.axis], foot.1[r.axis], r.d + 0.3)?);
            }
        }
        if let Some(r) = &rubber {
            let short = (floor - side.end(r)).abs();
            if o.seal && seal.is_none() && short < 0.05 {
                notes.push(format!("the {} base has no sealing ridge: the mold is too narrow beside the silicone there", side.name()));
            } else if short > 0.05 && short < 4.0 {
                notes.push(format!("the silicone stops {} mm short of the {} base: pack that gap, or the silicone sags into it", round(short), side.name()));
            }
        }
        let there: Vec<(&Side, &Box3)> = on.iter().map(|&h| (&sides[side.axis][h], &bx[h])).collect();
        let others: Vec<Box3> = (0..all.len()).filter(|k| !halves.contains(k)).map(|k| boxes[k]).collect();
        if opening(&there, *side, floor, &others) {
            notes.push(format!("the {} base covers an opening in the mold, such as a pour hole or a vent: leave that base off while you pour through it", side.name()));
        }
        for r in rod_list.0.iter().filter(|r| r.axis == up) {
            holes.push(drill(up, r.at, side.at(floor, -1.0), side.at(floor, o.thick + 1.0), r.d + 0.3)?);
        }
        cut(&body, &holes)?;
        bases.push((body, seal.is_some(), *side));
    }

    step(0.8, "Joining the lugs and drilling")?;
    for (h, w) in work.iter().enumerate() {
        join(&picked[halves[h]], &w.add)?;
        cut(&picked[halves[h]], &w.take)?;
    }
    let mut rod_reply = Vec::new();
    for r in &rod_list.0 {
        let (from, to) = (whole.0[r.axis] - 1.0, whole.1[r.axis] + 1.0);
        // Only the pieces it meets.
        let meets = |b: &Box3| (0..3).filter(|i| *i != r.axis).all(|i| r.at[i] + r.d / 2.0 > b.0[i] && r.at[i] - r.d / 2.0 < b.1[i]);
        for k in (0..all.len()).filter(|&k| meets(&boxes[k])) {
            // Wider than the part's hole by less in the silicone, which seals on the rod.
            let play = if k < picked.len() { 0.3 } else { 0.1 };
            drills[k].push(drill(r.axis, r.at, from, to, r.d + play)?);
        }
        let bases = if r.axis == up { o.thick * bases.len() as f64 } else { 0.0 };
        rod_reply.push(json!({"diameter_mm": round(r.d), "along": (NAMES[r.axis]), "at": r.at.map(round), "length_mm": (to - from + bases + 30.0).ceil()}));
    }

    for (name, list) in all.iter().zip(&drills) {
        cut(name, list)?;
    }
    // A door or insert that is all inside a rod's hole goes with it.
    if !rod_list.0.is_empty() && picked.len() > 2 {
        let left = host::names()?;
        for gone in picked.iter().filter(|n| !left.contains(n)) {
            notes.push(format!("`{gone}` is gone: a rod takes its whole place, so you don't need that piece"));
        }
    }

    step(0.9, "Checking the pieces")?;
    let bases: Vec<(String, bool, Way)> = bases
        .into_iter()
        .map(|(body, sealed, side)| Ok((host::rename(&body, &format!("Mold base plate {}", side.name()))?, sealed, side)))
        .collect::<Result<_, PluginError>>()?;
    let made: Vec<&str> = halves.iter().map(|&h| picked[h].as_str()).chain(bases.iter().map(|b| b.0.as_str())).collect();
    // A half may have come with a cavity closed inside it, which is a shell of its own.
    let shells = |m: &Value, name: &str| m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name).and_then(|b| b["kernel"]["shells"].as_u64());
    let after = run("inspect.measure", json!({"bodies": made}))?;
    for name in &made {
        let (had, has) = (shells(&measured, name).unwrap_or(1), shells(&after, name).unwrap_or(0));
        if has == 0 || has > had {
            return Err(PluginError::Trap(format!("`{name}` came out in {has} shells, from {had}")));
        }
    }
    if !bases.is_empty() {
        run("appearance.assign", json!({"bodies": bases.iter().map(|b| &b.0).collect::<Vec<_>>(), "color": BASE_COLOUR}))?;
    }
    host::reveal(&made)?;

    if !feet.is_empty() && o.bolt > 0.0 {
        if !bolted {
            notes.push("the mold is too low for bolts to the base as well: the rim holds it, so clamp the base on for the pour".into());
        } else if unbolted {
            notes.push("the base has fewer bolts than it could: a side is too short, has a hole in it, or a rod comes out there".into());
        }
    }
    if bases.iter().any(|b| b.1) {
        notes.push("put a thin bead of plasticine or sealant in the groove before you bolt the base on".into());
    }
    if !rod_reply.is_empty() {
        notes.push("coat the rods with release agent before you pour, and pull them out before you open the mold".into());
        if silicone.is_none() && named("Silicone") {
            notes.push("the rods' holes go through the mold only: pick `Silicone` under Silicone as well to have them cut through it".into());
        }
    }
    let mut no_rod = Vec::new();
    if rod_list.1 > 0 {
        no_rod.push(format!("{} of the part's holes got no rod: only plain round holes of 2 mm or more, not threaded, straight through along X, Y or Z, clear of each other's rods, at most {MOST_RODS}", rod_list.1));
    }
    if crossed > 0 {
        no_rod.push(format!("{crossed} of the part's holes got no rod: it would come out across a pour hole, a vent or a door. Move that opening, or leave that hole to the mold"));
    }
    let sunk = o.thick - head(o.bolt);
    let plural = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut did = Vec::new();
    if !seam_lugs.is_empty() {
        did.push(format!("{} across the parting", plural(seam_lugs.len(), "bolt")));
    }
    if !bases.is_empty() {
        did.push(plural(bases.len(), "base plate"));
    }
    if !rod_reply.is_empty() {
        did.push(format!("holes for {}", plural(rod_reply.len(), "rod")));
    }
    if did.is_empty() {
        return Err(invalid(
            "part",
            if no_rod.is_empty() { "the part has no plain round hole straight through it that a rod can go through".into() } else { no_rod.join("; ") },
        ));
    }
    notes.extend(no_rod);
    Ok(json!({
        "summary": format!("Added to the mold: {}.", did.join(", ")),
        "halves": [picked[halves[0]], picked[halves[1]]],
        "parting": {"axis": (NAMES[seam.axis]), "at_mm": round(seam.at)},
        "bolts": (o.bolt > 0.0).then(|| json!({
            "size": format!("M{}", o.bolt),
            "parting": {"count": seam_lugs.len(), "length_mm": bolt_length(2.0 * lug.thick, o.bolt)},
            "base": {"count": foot_lugs.len(), "length_mm": bolt_length(sunk + lug.thick, o.bolt)},
        })),
        "bases": bases.iter().map(|b| json!({"name": b.0, "side": b.2.name(), "sealing_ridge": b.1})).collect::<Vec<_>>(),
        "rods": rod_reply,
        "notes": notes,
        "host_calls": host::calls(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    /// Two halves 40 x 60 x 50 high parted at x = 0, the low one with a key 2.5 proud.
    fn halves() -> [Mesh; 2] {
        let low = Mesh::merged(&[cuboid([-20.0, 0.0, 0.0], [0.0, 60.0, 50.0]), cuboid([-1.0, 5.0, 5.0], [2.5, 9.0, 9.0])]);
        [low, cuboid([0.0, 0.0, 0.0], [20.0, 60.0, 50.0])]
    }

    #[test]
    fn the_parting_is_the_flat_face_and_not_the_keys_tips() {
        let [low, high] = halves();
        assert_eq!(seam(&low, &high), Some(Seam { axis: 0, at: 0.0, first_low: true }));
        assert_eq!(seam(&high, &low), Some(Seam { axis: 0, at: 0.0, first_low: false }));
        // Laid out beside each other they don't meet.
        assert_eq!(seam(&low, &cuboid([30.0, 0.0, 0.0], [50.0, 60.0, 50.0])), None);
    }

    #[test]
    fn a_side_with_a_hole_in_it_is_not_whole_there() {
        // A wall 10 thick with a window at x 10 to 20, z 10 to 20, its outside at y = 10.
        let wall = Mesh::merged(&[
            cuboid([0.0, 0.0, 0.0], [10.0, 10.0, 40.0]),
            cuboid([20.0, 0.0, 0.0], [40.0, 10.0, 40.0]),
            cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]),
            cuboid([10.0, 0.0, 20.0], [20.0, 10.0, 40.0]),
        ]);
        let f = Frame::new(1);
        let seen = wall.local(f);
        let side = Side::new(&seen, f);
        let out = Way { axis: 1, sign: 1.0 };
        assert!(side.whole(out, 10.0, &([22.0, 10.0, 2.0], [38.0, 10.0, 38.0])));
        assert!(!side.whole(out, 10.0, &([5.0, 10.0, 5.0], [25.0, 10.0, 25.0])));
        // Past its edge, and on its other face.
        assert!(!side.whole(out, 10.0, &([30.0, 10.0, 2.0], [45.0, 10.0, 38.0])));
        assert!(side.whole(out.back(), 0.0, &([22.0, 0.0, 2.0], [38.0, 0.0, 38.0])));
    }

    #[test]
    fn a_rod_that_breaks_into_an_opening_is_found() {
        // Two halves meeting at x = 0, tops at z = 10; the high one stops at x = 20, where a door begins.
        let f = Frame::new(2);
        let seen = [cuboid([-20.0, 0.0, 0.0], [0.0, 20.0, 10.0]), cuboid([0.0, 0.0, 0.0], [20.0, 20.0, 10.0])].map(|m| m.local(f));
        let sides = [Side::new(&seen[0], f), Side::new(&seen[1], f)];
        let up = Way { axis: 2, sign: 1.0 };
        let rod = |x: f64| Rod { axis: 2, at: [x, 10.0, 5.0], d: 4.0 };
        assert!(!breaks_in(&sides, up, 10.0, &rod(8.0)));
        assert!(!breaks_in(&sides, up, 10.0, &rod(0.5)), "across the parting is no opening");
        assert!(breaks_in(&sides, up, 10.0, &rod(19.0)));
        assert!(!breaks_in(&sides, up, 10.0, &rod(30.0)), "nothing there at all");
    }

    #[test]
    fn places_go_to_the_ends_and_step_aside() {
        assert_eq!(places(0.0, 100.0, 20.0, 3, &|_| true), [10.0, 50.0, 90.0]);
        assert_eq!(places(0.0, 100.0, 20.0, 1, &|_| true), [50.0]);
        // Something across the middle from 35 to 55: the nearest place that clears it.
        let p = places(0.0, 100.0, 20.0, 1, &|x| x + 10.0 <= 35.0 || x - 10.0 >= 55.0);
        assert_eq!(p, [65.0]);
        assert!(places(0.0, 15.0, 20.0, 1, &|_| true).is_empty());
        assert!(places(0.0, 100.0, 20.0, 2, &|_| false).is_empty());
        // Never closer than their own width, however many are asked for.
        let p = places(0.0, 100.0, 20.0, 8, &|_| true);
        assert!(p.len() == 5 && p.windows(2).all(|w| w[1] - w[0] >= 20.0 - 1e-9), "{p:?}");
    }

    #[test]
    fn the_ridge_runs_between_the_silicone_and_the_outside() {
        let mold = ([0.0, 0.0, 0.0], [60.0, 40.0, 30.0]);
        let down = Way { axis: 2, sign: -1.0 };
        let line = ridge(&mold, &([10.0, 8.0, 0.0], [46.0, 32.0, 25.0]), down).unwrap();
        assert_eq!((line.0[0], line.1[0], line.0[1], line.1[1]), (5.0, 53.0, 4.0, 36.0));
        // Closed at that side, or too narrow.
        assert_eq!(ridge(&mold, &([10.0, 8.0, 3.0], [46.0, 32.0, 25.0]), down), None);
        assert_eq!(ridge(&mold, &([4.0, 8.0, 0.0], [46.0, 32.0, 25.0]), down), None);
    }

    #[test]
    fn only_plain_straight_through_holes_get_a_rod() {
        let hole = |axis: [f64; 3], d: f64, through: bool| json!({"center": [1, 2, 3], "axis": axis, "diameter": d, "through": through});
        let mut stepped = hole([0.0, 0.0, 1.0], 6.0, true);
        stepped["counterbore"] = json!({"diameter": 9});
        let (r, left) = rods(&json!({"holes": [
            hole([0.0, -1.0, 0.0], 6.0, true), hole([0.0, 0.6, 0.8], 6.0, true), hole([1.0, 0.0, 0.0], 6.0, false), hole([1.0, 0.0, 0.0], 1.5, true), stepped
        ]}));
        assert_eq!(r, [Rod { axis: 1, at: [1.0, 2.0, 3.0], d: 6.0 }]);
        assert_eq!(left, 4);
    }

    #[test]
    fn holes_in_one_line_take_one_rod() {
        let hole = |at: [f64; 3], d: f64| json!({"center": at, "axis": [1.0, 0.0, 0.0], "diameter": d, "through": true});
        // Both ears of a fork, and a hole elsewhere.
        let (r, left) = rods(&json!({"holes": [hole([-25.0, 0.0, 45.0], 8.0), hole([25.0, 0.0, 45.0], 8.0), hole([25.0, 20.0, 45.0], 8.0)]}));
        assert_eq!((r.len(), left), (2, 0));
        // Ears of different widths: no one rod fills both. Nor one that is off the line by less than its width.
        assert_eq!(rods(&json!({"holes": [hole([-25.0, 0.0, 45.0], 8.0), hole([25.0, 0.0, 45.0], 5.0)]})), (vec![], 2));
        assert_eq!(rods(&json!({"holes": [hole([-25.0, 0.0, 45.0], 8.0), hole([25.0, 3.0, 45.0], 8.0)]})), (vec![], 2));
        // Ten forks take eight rods, and the ones left out are counted.
        let many: Vec<Value> = (0..10).flat_map(|k| [-25.0, 25.0].map(|x| hole([x, 20.0 * k as f64, 45.0], 8.0))).collect();
        assert_eq!((rods(&json!({"holes": many})).0.len(), rods(&json!({"holes": many})).1), (8, 4));
    }

    #[test]
    fn rods_that_would_cross_are_left_out() {
        let hole = |axis: [f64; 3], at: [f64; 3]| json!({"center": at, "axis": axis, "diameter": 8.0, "through": true});
        let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let kept = |z: f64| rods(&json!({"holes": [hole(x, [20.0, 20.0, 45.0]), hole(y, [5.0, 20.0, z])]}));
        assert_eq!((kept(45.0), kept(39.0)), ((vec![], 2), (vec![], 2)));
        // Clear above each other.
        assert_eq!((kept(36.0).0.len(), kept(36.0).1), (2, 0));
    }

    #[test]
    fn a_half_too_thin_for_its_lugs_is_told_what_does_fit() {
        // 10 thick with a rim of 6: 3 left, where M4 takes 6.
        let t = too_thin("Mold bottom", 10.0, 3.0, Some(6.0), 4.0);
        assert!(t.contains("make the rim 3 mm high or lower") && t.contains("another side") && !t.contains("M3"), "{t}");
        // 12 thick, 5 left: enough for M3.
        let t = too_thin("Mold bottom", 12.0, 5.0, Some(6.0), 4.0);
        assert!(t.contains("rim 5 mm") && t.contains("choose M3"), "{t}");
        // No base there.
        let t = too_thin("Mold bottom", 4.0, 4.0, None, 4.0);
        assert!(!t.contains("rim") && !t.contains("another side") && t.contains("clamp"), "{t}");
    }

    #[test]
    fn a_door_on_the_ridge_is_found() {
        let line = ([-52.5, -42.5, 0.0], [52.5, 42.5, 80.0]);
        let down = Way { axis: 2, sign: -1.0 };
        let on = |lo: [f64; 3], hi: [f64; 3]| on_ridge(&(lo, hi), &line, down, 0.0);
        assert!(on([20.0, 35.0, 0.0], [40.0, 50.0, 30.0]), "through the wall");
        assert!(on([-60.0, -50.0, 0.0], [0.0, 50.0, 80.0]), "a half");
        assert!(on([20.0, 35.0, 0.5], [40.0, 50.0, 30.0]), "just above the base");
        assert!(!on([20.0, 35.0, 5.0], [40.0, 50.0, 30.0]), "higher up");
        assert!(!on([-10.0, -10.0, 0.0], [10.0, 10.0, 30.0]), "inside the ridge");
        assert!(!on([20.0, 45.0, 0.0], [40.0, 50.0, 30.0]), "outside it");
    }

    #[test]
    fn a_threaded_hole_gets_no_rod() {
        let hole = json!({"center": [1, 2, 3], "axis": [0, 0, 1], "diameter": 5, "through": true, "thread": {"size": "M6"}});
        assert_eq!(rods(&json!({"holes": [hole]})), (vec![], 1));
    }

    #[test]
    fn the_rim_gives_way_where_a_head_or_a_rod_needs_it() {
        // M4 on a half 10 thick: the seat is 4 up, and a head with its washer takes 6.
        assert_eq!(head_gap(4.0, 3.0, 4.0), Some(-2.0));
        assert_eq!((head_gap(9.5, 3.0, 4.0), head_gap(9.5, 6.0, 4.0)), (None, Some(3.5)));
        let foot = ([0.0; 3], [100.0, 60.0, 10.0]);
        let (down, right) = (Way { axis: 2, sign: -1.0 }, Way { axis: 0, sign: 1.0 });
        // Through the rim, not into the pocket's floor under the mold.
        assert_eq!(gap(&foot, down, right, 6.0, 1.0, 3.3, 1, 30.0, 8.0), ([100.15, 26.0, 1.0], [104.3, 34.0, 7.0]));
        assert_eq!(gap(&foot, down.back(), right.back(), 6.0, -1.5, 3.3, 1, 30.0, 8.0), ([-4.3, 26.0, 3.0], [-0.15, 34.0, 11.5]));
    }

    #[test]
    fn a_door_the_rim_holds_is_known() {
        let foot = ([-60.0, -50.0, 0.0], [60.0, 50.0, 80.0]);
        let down = Way { axis: 2, sign: -1.0 };
        let held = |lo: [f64; 3], hi: [f64; 3]| behind_rim(&(lo, hi), &foot, down, 6.0);
        assert!(held([20.0, 35.0, 0.0], [40.0, 50.0, 30.0]));
        assert!(!held([20.0, 35.0, 7.0], [40.0, 50.0, 30.0]), "over the rim");
        assert!(!held([20.0, 35.0, 1.0], [40.0, 45.0, 30.0]), "inside the mold");
        assert!(held([20.0, 0.0, 0.0], [40.0, 20.0, 30.0]), "out at the base's own side");
    }

    #[test]
    fn lugs_from_an_earlier_run_are_known_by_their_gap() {
        let [low, high] = halves();
        let into = [Way { axis: 0, sign: -1.0 }, Way { axis: 0, sign: 1.0 }];
        let seam = seam(&low, &high).unwrap();
        assert!(!has_lugs(&[low.clone(), high.clone()], &seam, &into));
        let lug = |x0: f64, x1: f64| cuboid([x0, -14.0, 20.0], [x1, 1.0, 35.0]);
        let with = [Mesh::merged(&[low, lug(-6.0, -0.1)]), Mesh::merged(&[high.clone(), lug(0.1, 6.0)])];
        assert!(has_lugs(&with, &seam, &into));
        // One half alone is something of the mold's own.
        assert!(!has_lugs(&[with[0].clone(), high], &seam, &into));
    }

    #[test]
    fn an_opening_under_a_base_is_found_and_a_joint_is_not() {
        let f = Frame::new(2);
        // A plate 40 x 20 x 10 with a hole 4 x 4 from x 10, and what is beyond x = 40.3 is a door.
        let holed = Mesh::merged(&[
            cuboid([0.0, 0.0, 0.0], [10.0, 20.0, 10.0]),
            cuboid([14.0, 0.0, 0.0], [40.0, 20.0, 10.0]),
            cuboid([10.0, 0.0, 0.0], [14.0, 8.0, 10.0]),
            cuboid([10.0, 12.0, 0.0], [14.0, 20.0, 10.0]),
        ])
        .local(f);
        let whole = cuboid([0.0, 0.0, 0.0], [40.0, 20.0, 10.0]).local(f);
        let up = Way { axis: 2, sign: 1.0 };
        let foot = ([0.0; 3], [40.0, 20.0, 10.0]);
        let found = |m: &Mesh, foot: &Box3, others: &[Box3]| opening(&[(&Side::new(m, f), foot)], up, 10.0, others);
        assert!(found(&holed, &foot, &[]) && !found(&whole, &foot, &[]));
        // Silicone that comes out there fills it; silicone that stops short doesn't.
        assert!(!found(&holed, &foot, &[([5.0, 5.0, 2.0], [20.0, 15.0, 10.0])]));
        assert!(found(&holed, &foot, &[([5.0, 5.0, 2.0], [20.0, 15.0, 7.0])]));
        // A door beside it, with 0.3 between.
        assert!(!found(&whole, &([0.0; 3], [60.0, 20.0, 10.0]), &[([40.3, 0.0, 0.0], [60.0, 20.0, 10.0])]));
    }

    #[test]
    fn the_base_is_thick_enough_to_sink_its_bolts() {
        // M6: a head and its washer take 8, with 3 under them; the thickness given at first is enough.
        assert!(Options::read(&json!({"base_thickness": 10.9, "bolt": "M6"})).is_err());
        assert!(Options::read(&json!({"bolt": "M6"})).is_ok());
        assert!(Options::read(&json!({"base_thickness": 5})).is_err());
        assert!(Options::read(&json!({"base_thickness": 5, "bolt": "none"})).is_ok());
        assert!(Options::read(&json!({"bolt": "none", "bases": "none"})).is_err());
        assert_eq!(Options::read(&json!({"bases": "both"})).unwrap().bases.len(), 2);
        assert!(Options::read(&json!({"bolts_per_side": 1.5})).is_err());
    }
}
