//! The way the metal goes into a sand mold, as patterns for [`crate::sandpattern`]: basin, sprue, runner,
//! gates and feeder, each as a choice. Only for small aluminum parts in green sand: for anything else there
//! are no numbers here, and [`Options::read`] and [`small_enough`] say so.
//!
//! - The **runner** lies in the drag, just under the parting, beside the pattern, and goes on past the last
//!   gate. The **gates** lie in the cope, on top of it, so the metal fills the runner first. Both are part of
//!   the pattern board: loose, nothing would hold them in place.
//! - The **sprue** stands in the cope over the runner's near end, thin end down, with the **basin** beside its
//!   top: a deep pool, a low ridge, and the sprue behind it. One loose piece, drawn up out of the cope.
//! - The **feeder** stands on the pattern over its thickest place and is open at the top. It gets wider going
//!   up and is a loose piece too. Where the pattern rises beside its foot, it is cut to the pattern: feeding comes
//!   first, and a flat place only makes it easier to take off (NAVPERS 10584, page 307).
//!
//! Where a number comes from is beside it. "One founder's practice" is one person's public videos with no
//! second source. NAVSHIPS 250-0334 is the US Navy Foundry Manual (1958),
//! https://legacy.maritime.org/doc/foundry/part2.php, with the printed page. NAVPERS 10584 is the US Navy
//! training course Molder 3 & 2 (1952), https://archive.org/details/us-navy-trade-manuals, with the printed page.

use crate::casting::{flag, num};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, LEVEL};
use crate::sandpattern::level_hit;
use serde_json::{Value, json};
use std::f64::consts::{PI, TAU};

type V3 = [f64; 3];

/// Runner and gates over the sprue's foot, by cross-section: 1:3:3, which page 96 gives for an aluminum plate.
const RATIO: f64 = 3.0;
/// The feeder touches the casting over at least this many times the place's thickness: page 101.
const CONTACT: f64 = 1.5;
/// The feeder is at least this many times as high as it is wide: page 100.
const TALL: f64 = 1.5;
/// The heaviest part (g) that a number was found for: a 2 kg block, one founder's practice,
/// https://youtu.be/y1wPdnriau4?t=498.
const HEAVIEST: f64 = 2000.0;
/// Solid aluminum, g/cm³: https://en.wikipedia.org/wiki/Aluminium.
const ALUMINUM: f64 = 2.699;

// Our own choices from here on, in mm.
/// From the sprue's middle to the edge of the first gate, or farther to keep [`LEAST_SAND`] from the feeder.
const LEAD: f64 = 25.0;
/// The runner round the sprue's foot, and how far it goes on behind it.
const ROUND_FOOT: f64 = 1.0;
const BEHIND: f64 = 3.0;
/// How far a gate lies on a pattern that is in the drag alone.
const LAP: f64 = 10.0;
/// How far a gate goes into the pattern's wall, to be one body with it.
const INTO: f64 = 0.5;
/// The least of the pattern's wall above a gate.
const ABOVE_GATE: f64 = 0.1;
/// A gate that goes on so far past the nearest wall in front of it, to one behind it, is named in the notes.
const PAST_WALL: f64 = 5.0;
/// The round edge from the ridge into the sprue, and what is flat round it.
const EDGE: f64 = 3.0;
const FLAT: f64 = 2.0;
/// The least sprue under the basin, and the least sand between any two of these pieces, or to the pattern.
const LEAST_SPRUE: f64 = 20.0;
const LEAST_SAND: f64 = 10.0;
/// The peg under a loose piece, the play round it, and what its hole is deeper.
const PEG: f64 = 4.0;
const PEG_PLAY: f64 = 0.15;
const PEG_SHORT: f64 = 0.5;
/// The least a feeder may touch, across, and the straight neck before it gets wider.
const LEAST_CONTACT: f64 = 5.0;
const NECK: f64 = 1.0;
/// How much the pattern's top may rise or fall under a feeder's foot, for each mm from its middle.
const SLOPE: f64 = 0.3;
/// So much thinner than the thickest place still counts as one.
const AS_THICK: f64 = 0.9;
/// How far apart the circles are that look for the pattern at a feeder, and how many more places are looked at when
/// it is in the way at the first.
const LOOK: f64 = 0.25;
const MORE_PLACES: usize = 8;
const COLOUR: &str = "#5b8def";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Basin {
    pub width: f64,
    pub depth: f64,
    /// The ridge's height above the pool's floor.
    pub ridge: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub sprue: bool,
    /// The sprue's diameters, at its foot and at its top.
    pub foot: f64,
    pub top: f64,
    pub basin: Option<Basin>,
    pub runner: bool,
    pub runner_depth: f64,
    /// `None`: from [`RATIO`].
    pub runner_width: Option<f64>,
    pub past: f64,
    pub gates: usize,
    pub gate_thick: f64,
    pub gate_width: Option<f64>,
    /// From the pattern to the runner.
    pub gate_length: f64,
    /// The side they are on: the axis and which way.
    pub side: (usize, f64),
    pub feeder: bool,
    /// `None`: from [`CONTACT`].
    pub feeder_diameter: Option<f64>,
}

impl Options {
    /// `metal` as the dialog has it; `board` when both halves are on a board.
    pub fn read(p: &Value, metal: &str, board: bool) -> Result<Self, PluginError> {
        let within = |k: &str, d: f64, lo: f64, hi: f64| {
            let x = num(p, k, d);
            if (lo..=hi).contains(&x) { Ok(x) } else { Err(invalid(k, format!("must be between {lo} and {hi} mm"))) }
        };
        let or_worked_out = |k: &str, lo: f64, hi: f64| {
            let x = num(p, k, 0.0);
            if x == 0.0 { Ok(None) } else if (lo..=hi).contains(&x) { Ok(Some(x)) } else { Err(invalid(k, format!("must be 0 (worked out) or between {lo} and {hi} mm"))) }
        };
        let sprue = flag(p, "sprue", false);
        let gates = num(p, "gates", 1.0);
        if !(0.0..=4.0).contains(&gates) || gates.fract() != 0.0 {
            return Err(invalid("gates", "must be 0 to 4"));
        }
        let o = Options {
            sprue,
            foot: within("sprue_foot", 8.0, 4.0, 19.05)?,
            top: within("sprue_top", 13.0, 5.0, 40.0)?,
            basin: if flag(p, "basin", true) && sprue {
                Some(Basin { width: within("basin_width", 32.0, 15.0, 100.0)?, depth: within("basin_depth", 30.0, 10.0, 80.0)?, ridge: within("basin_ridge", 7.5, 2.0, 40.0)? })
            } else {
                None
            },
            runner: flag(p, "runner", false),
            runner_depth: within("runner_depth", 12.0, 4.0, 50.0)?,
            runner_width: or_worked_out("runner_width", 5.0, 100.0)?,
            past: within("runner_past", 25.0, 5.0, 200.0)?,
            gates: gates as usize,
            gate_thick: within("gate_thickness", 6.0, 1.0, 25.0)?,
            gate_width: or_worked_out("gate_width", 3.0, 200.0)?,
            gate_length: within("gate_length", 20.0, LEAST_SAND, 200.0)?,
            side: match p.get("gate_side").and_then(Value::as_str).unwrap_or("front") {
                "front" => (1, -1.0),
                "back" => (1, 1.0),
                "left" => (0, -1.0),
                "right" => (0, 1.0),
                other => return Err(invalid("gate_side", format!("`{other}` is not front, back, left or right"))),
            },
            feeder: flag(p, "feeder", false),
            feeder_diameter: or_worked_out("feeder_diameter", LEAST_CONTACT, 200.0)?,
        };
        if !o.any() {
            return Ok(o);
        }
        if metal != "aluminum" {
            return Err(invalid(o.first(), "this tool has numbers for the sprue, basin, runner, gates and feeder only for small aluminum parts in green sand, and none for another metal: turn them off, and ask somebody who casts this metal"));
        }
        if o.runner && !board {
            return Err(invalid("runner", "a loose runner has nothing that holds it in its place beside the pattern: choose Both halves on a board, or turn it off and cut the runner and the gate in the sand by hand"));
        }
        if o.sprue && o.top <= o.foot {
            return Err(invalid("sprue_top", format!("must be more than the foot's {} mm: the sprue gets thinner going down, and is drawn up out of the sand", o.foot)));
        }
        if let Some(b) = o.basin {
            if b.ridge > b.depth - 5.0 {
                return Err(invalid("basin_ridge", format!("leaves too little depth over the ridge. It is measured up from the basin's floor, not down from its top: use at most {} mm", plan::round(b.depth - 5.0))));
            }
            let least = o.top + 2.0 * (EDGE + FLAT);
            if b.width < least {
                return Err(invalid("basin_width", format!("too narrow for the sprue's top and the round edge at it: use at least {} mm", plan::round(least))));
            }
        }
        Ok(o)
    }

    pub fn any(&self) -> bool {
        self.sprue || self.runner || self.feeder
    }

    /// The field of the first piece asked for.
    fn first(&self) -> &'static str {
        if self.sprue { "sprue" } else if self.runner { "runner" } else { "feeder" }
    }

    /// The runner's and the gates' cross-section that the sprue's foot asks for, mm².
    fn section(&self) -> f64 {
        RATIO * disc(self.foot)
    }

    /// The runner's width at the parting; its sides slope by `draft` (radians).
    fn runner_wide(&self, draft: f64) -> f64 {
        self.runner_width.unwrap_or_else(|| (wide(self.section(), self.runner_depth, draft) * 10.0).ceil() / 10.0).max(if self.runner_width.is_some() { 0.0 } else { self.foot + 2.0 * ROUND_FOOT })
    }

    /// Each gate's width at the parting.
    fn gate_wide(&self, draft: f64) -> f64 {
        self.gate_width.unwrap_or_else(|| (wide(self.section() / self.gates.max(1) as f64, self.gate_thick, draft) * 10.0).ceil() / 10.0)
    }
}

/// Refuses a part that is heavier than any that a number was found for. The volume is the part's own: the casting
/// shrinks to it.
pub fn small_enough(o: &Options, volume_mm3: f64) -> Result<(), PluginError> {
    let grams = volume_mm3 / 1000.0 * ALUMINUM;
    if o.any() && grams > HEAVIEST {
        return Err(invalid(o.first(), format!(
            "the part weighs about {} kg in aluminum, and this tool has numbers for the sprue, basin, runner, gates and feeder only for small parts, up to {} kg (the heaviest that one was found for: one founder's practice): turn them off, and ask somebody who casts parts of this size",
            plan::round((grams / 10.0).ceil() / 100.0), HEAVIEST / 1000.0
        )));
    }
    Ok(())
}

fn disc(d: f64) -> f64 {
    PI / 4.0 * d * d
}

/// How wide a bar is at the parting, when its sides slope and its cross-section is `area`.
fn wide(area: f64, high: f64, draft: f64) -> f64 {
    area / high + high * draft.tan()
}

/// A rectangle seen from above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl Rect {
    fn round(at: [f64; 2], r: f64) -> Rect {
        Rect { min: at.map(|x| x - r), max: at.map(|x| x + r) }
    }
    /// How far a point is outside: 0 when it is not.
    fn to(&self, p: [f64; 2]) -> f64 {
        let out = |i: usize| (self.min[i] - p[i]).max(p[i] - self.max[i]).max(0.0);
        out(0).hypot(out(1))
    }
    /// How far two are apart: less than 0 when they overlap.
    fn apart(&self, other: &Rect) -> f64 {
        (0..2).map(|i| (self.min[i] - other.max[i]).max(other.min[i] - self.max[i])).fold(f64::NEG_INFINITY, f64::max)
    }
}

/// A core print on the pattern, seen from above: its middle line and its radius. The core fills it, so no metal
/// gets through it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print {
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub r: f64,
}

impl Print {
    /// How far it is from a rectangle, to half a mm: 0 when they meet.
    fn apart(&self, rect: &Rect) -> f64 {
        let way = [self.to[0] - self.from[0], self.to[1] - self.from[1]];
        let long = way[0].hypot(way[1]);
        let (a, n) = (way.map(|w| w / long), [long.ceil() as usize, (2.0 * self.r).ceil() as usize]);
        let mut least = f64::INFINITY;
        for i in 0..=n[0] {
            for k in 0..=n[1] {
                let (t, s) = (long * i as f64 / n[0] as f64, self.r * (2.0 * k as f64 / n[1] as f64 - 1.0));
                least = least.min(rect.to([self.from[0] + t * a[0] - s * a[1], self.from[1] + t * a[1] + s * a[0]]));
            }
        }
        least
    }

    /// How high its top is over the parting, `side` from its middle line: its middle line lies in the parting.
    fn high(&self, side: f64) -> f64 {
        (self.r * self.r - side * side).max(0.0).sqrt()
    }

    /// A point seen from above, as (along it from where it begins, from its middle line), and how long it is.
    fn along(&self, p: [f64; 2]) -> ([f64; 2], f64) {
        let way = [self.to[0] - self.from[0], self.to[1] - self.from[1]];
        let long = way[0].hypot(way[1]);
        let (a, d) = (way.map(|w| w / long), [p[0] - self.from[0], p[1] - self.from[1]]);
        ([d[0] * a[0] + d[1] * a[1], d[1] * a[0] - d[0] * a[1]], long)
    }

    /// Its surface higher than `low` over the parting, near a place: `reach` along it to both sides. Points half a mm
    /// apart round it and 2 mm along it, and exactly beside the place; at its two ends down to `low` too.
    fn surface(&self, low: f64, near: [f64; 2], reach: f64) -> Vec<V3> {
        let ([middle, _], long) = self.along(near);
        let (from, to) = ((middle - reach).clamp(0.0, long), (middle + reach).clamp(0.0, long));
        let steps = ((to - from) / 2.0).ceil().max(1.0) as usize;
        let a = [0, 1].map(|i| (self.to[i] - self.from[i]) / long);
        let begin = (low / self.r).clamp(0.0, 1.0).asin();
        let round = ((PI - 2.0 * begin) * self.r / 0.5).ceil().max(2.0) as usize;
        let mut all = Vec::new();
        for t in (0..=steps).map(|i| from + (to - from) * i as f64 / steps as f64).chain([middle.clamp(0.0, long)]) {
            for k in 0..=round {
                let (up, side) = (begin + (PI - 2.0 * begin) * k as f64 / round as f64).sin_cos();
                let (side, high) = (self.r * side, self.r * up);
                let at = [self.from[0] + t * a[0] - side * a[1], self.from[1] + t * a[1] + side * a[0]];
                let down = if t == 0.0 || t == long { (high - low).max(0.0).ceil() as usize } else { 0 };
                all.extend((0..=down).map(|i| [at[0], at[1], (high - i as f64).max(low)]));
            }
        }
        all
    }
}

/// How far a point, as (from the middle, height), is outside a feeder's outline, and the outline's point nearest to it:
/// 0 when it is not.
fn to_outline(outline: &[[f64; 2]; 5], p: [f64; 2]) -> (f64, [f64; 2]) {
    let mut least = (f64::INFINITY, p);
    for w in outline.windows(2) {
        let (a, d) = (w[0], [w[1][0] - w[0][0], w[1][1] - w[0][1]]);
        if d[1] > 0.0 && (a[1]..=w[1][1]).contains(&p[1]) && p[0] <= a[0] + d[0] * (p[1] - a[1]) / d[1] {
            return (0.0, p);
        }
        let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12)).clamp(0.0, 1.0);
        let q = [a[0] + t * d[0], a[1] + t * d[1]];
        let far = (p[0] - q[0]).hypot(p[1] - q[1]);
        if far < least.0 {
            least = (far, q);
        }
    }
    least
}

/// Where a feeder stands: the middle of its foot on the pattern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    pub at: V3,
    /// How high that is over the parting.
    above: f64,
    /// The lowest of the pattern's top under the foot, and whether all of it is level.
    low: f64,
    level: bool,
    /// How far across it touches, and how far across it is above that.
    pub contact: f64,
    pub diameter: f64,
    /// How thick the place is.
    pub thick: f64,
    /// A peg under it has enough of the pattern round it.
    pub peg: bool,
    /// It stands on the cope half, not on the flat back of one in the drag.
    pub on_cope: bool,
    /// Where the pattern rises into the feeder, or nearly, inside its foot or beside it: the feeder is cut to it.
    pub beside: Option<[f64; 2]>,
    /// How much sand is between it and a core print, and where, when that is less than [`LEAST_SAND`].
    pub thin: Option<(f64, [f64; 2])>,
}

impl Foot {
    /// The shape that [`Layout::feeder_body`] gives a feeder up to `top`, as (from the middle, height), upward, from the
    /// lowest of the pattern under its foot.
    fn outline(&self, top: f64, draft: f64) -> [[f64; 2]; 5] {
        let (touch, full, z) = (self.contact / 2.0, self.diameter / 2.0, self.at[2]);
        let wide = z + NECK + full - touch;
        let top = top.max(wide);
        [[0.0, self.low], [touch, self.low], [touch, z + NECK], [full, wide], [full + (top - wide) * draft.tan(), top]]
    }
}

/// Where a gate is only partly in front of a wall: beside the wall it goes on to one behind it, and metal fills the
/// room between.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Recess {
    /// Its middle, seen from above.
    at: [f64; 2],
    /// How far it goes on, and how much metal that is (mm³).
    deep: f64,
    volume: f64,
}

/// Everything seen from above, before the frames and their height are known.
#[derive(Clone, Debug)]
pub struct Layout {
    pub runner: Option<Rect>,
    pub gates: Vec<Rect>,
    recesses: Vec<Recess>,
    /// With recesses: the sides where these gates have none.
    better: Vec<&'static str>,
    pub sprue: Option<[f64; 2]>,
    /// The pool of the basin and all of it, at its top.
    basin: Option<(Rect, Rect)>,
    pub foot: Option<Foot>,
    draft: f64,
}

/// The pattern's halves as they are, for finding places on them.
pub struct Pattern<'a> {
    pub drag: Option<&'a Mesh>,
    pub cope: Option<&'a Mesh>,
    pub bounds: Bounds,
    /// The same without the core prints: the gates are spread over this.
    pub part: Bounds,
    pub prints: Vec<Print>,
    pub parting: f64,
}

/// Each side, and its name in the dialog.
const SIDES: [((usize, f64), &str); 4] = [((1, -1.0), "Front (-Y)"), ((1, 1.0), "Back (+Y)"), ((0, -1.0), "Left (-X)"), ((0, 1.0), "Right (+X)")];

/// From along a side (u) and out from its `edge` (v) to the design.
fn on_side((axis, sign): (usize, f64), edge: f64, u: [f64; 2], v: [f64; 2]) -> Rect {
    let mut r = Rect { min: [0.0; 2], max: [0.0; 2] };
    (r.min[1 - axis], r.max[1 - axis]) = (u[0], u[1]);
    let w = v.map(|v| edge + sign * v);
    (r.min[axis], r.max[axis]) = (w[0].min(w[1]), w[0].max(w[1]));
    r
}

impl Pattern<'_> {
    fn edge(&self, (axis, sign): (usize, f64)) -> f64 {
        if sign > 0.0 { self.bounds.max[axis] } else { self.bounds.min[axis] }
    }

    /// The middle of gate `i` of `n` along the side.
    fn gate_mid(&self, o: &Options, n: usize, i: usize) -> f64 {
        let k = 1 - o.side.0;
        self.part.mid(k) + (i as f64 - (n.max(1) - 1) as f64 / 2.0) * self.part.size(k) / n.max(1) as f64
    }

    /// The gates on the side asked for. `None` when one comes nearer than [`LEAST_SAND`] to a core print: the core
    /// would close it, or the sand between them would break.
    fn gates(&self, o: &Options, draft: f64) -> Result<Option<Vec<Rect>>, PluginError> {
        let (n, wide) = (o.gates, o.gate_wide(draft));
        if n > 1 && self.part.size(1 - o.side.0) / (n as f64) < wide + LEAST_SAND {
            return Err(invalid("gates", format!("{n} gates of {} mm do not fit side by side on this side of the pattern: use fewer or narrower ones, or another side", plan::round(wide))));
        }
        let clear = |g: &Rect| self.prints.iter().all(|p| p.apart(g) >= LEAST_SAND);
        let mut all = Vec::new();
        for u in (0..n).map(|i| self.gate_mid(o, n, i)) {
            let gate = |end: f64| on_side(o.side, self.edge(o.side), [u - wide / 2.0, u + wide / 2.0], [end, o.gate_length + o.runner_wide(draft)]);
            // First as far as the pattern's outermost: a print there is no wall to look for.
            if !clear(&gate(0.0)) {
                return Ok(None);
            }
            let g = gate(self.gate_end(o, u, wide)?);
            if !clear(&g) {
                return Ok(None);
            }
            all.push(g);
        }
        Ok(Some(all))
    }

    /// Why the gates can't be on the side asked for, with the sides where they can.
    fn gate_meets_print(&self, o: &Options, draft: f64) -> PluginError {
        let work: Vec<&str> = SIDES.iter().filter(|s| s.0 != o.side && matches!(self.gates(&Options { side: s.0, ..*o }, draft), Ok(Some(_)))).map(|s| s.1).collect();
        let fix = if work.is_empty() {
            "No other side has room for these gates either: use narrower ones, or 0 gates, and cut them in the sand by hand clear of the core".to_string()
        } else {
            format!("On which side: choose {}", work.join(" or "))
        };
        invalid("gate_side", format!("on this side a gate would meet a core print, or leave less than {LEAST_SAND} mm of sand to it. The core lies in that print and would close the gate, so the part would not fill. {fix}"))
    }

    /// The heights that a gate's wall is looked for at, and how far the gate goes on past it.
    fn gate_wall(&self, o: &Options) -> (Vec<f64>, f64) {
        if self.cope.is_some() { (vec![self.parting + 0.2, self.parting + o.gate_thick - 0.2], INTO) } else { (vec![self.parting - 0.2], LAP) }
    }

    /// The recess that a gate from [`Pattern::gates`] fills beside the wall nearest to the runner, when it is
    /// deeper than [`PAST_WALL`].
    fn recess(&self, o: &Options, gate: &Rect) -> Option<Recess> {
        let mesh = self.cope.or(self.drag)?;
        let ((axis, sign), edge) = (o.side, self.edge(o.side));
        let k = 1 - axis;
        let (heights, more) = self.gate_wall(o);
        let mut inward = [0.0; 2];
        inward[axis] = -sign;
        let last = sign * (edge - if sign > 0.0 { gate.min[axis] } else { gate.max[axis] }) - more;
        // A place without a wall is open as far as the gate goes.
        let wall = |u: f64, z: f64| {
            let mut from = [0.0, 0.0, z];
            (from[axis], from[k]) = (edge + sign, u);
            level_hit(mesh, from, inward).map_or(last, |hit| (hit - 1.0).min(last))
        };
        let n = (gate.max[k] - gate.min[k]).ceil().max(1.0);
        let step = (gate.max[k] - gate.min[k]) / n;
        // The middles of strips across the gate, and its two edges, which have no width and only tell the depth.
        let strips = (0..n as usize).map(|i| (gate.min[k] + (i as f64 + 0.5) * step, step));
        let across: Vec<(f64, f64)> = [(gate.min[k], 0.0)].into_iter().chain(strips).chain([(gate.max[k], 0.0)]).collect();
        let walls: Vec<Vec<(f64, f64, f64)>> = heights.iter().map(|&z| across.iter().map(|&(u, w)| (u, w, wall(u, z))).collect()).collect();
        // The side of a ball or a cylinder is no recess: it only curves away, and the gate's end follows it.
        let ledge = walls.windows(2).any(|w| w[0].iter().zip(&w[1]).any(|(a, b)| (a.2 - b.2).abs() > PAST_WALL));
        if !ledge && walls.iter().all(|w| curves_away(w)) {
            return None;
        }
        let places = walls.concat();
        let near = places.iter().map(|p| p.2).fold(f64::INFINITY, f64::min);
        let deep = last - near;
        if deep <= PAST_WALL {
            return None;
        }
        let area: f64 = places.iter().map(|p| p.1 * (p.2 - near)).sum();
        let weight: f64 = places.iter().map(|p| p.2 - near).sum();
        let mut at = [0.0; 2];
        at[k] = places.iter().map(|p| p.0 * (p.2 - near)).sum::<f64>() / weight;
        at[axis] = edge - sign * (near + deep / 2.0);
        Some(Recess { at, deep, volume: area * o.gate_thick / heights.len() as f64 })
    }

    /// How far into the pattern a gate at `u` along the side goes, from the pattern's outermost: past the
    /// wall in the cope, or over the flat back of a pattern that is in the drag alone.
    fn gate_end(&self, o: &Options, u: f64, width: f64) -> Result<f64, PluginError> {
        let (axis, sign) = o.side;
        let edge = self.edge(o.side);
        let world = |u: f64, v: f64, z: f64| { let mut p = [0.0, 0.0, z]; p[axis] = edge + sign * v; p[1 - axis] = u; p };
        let mut inward = [0.0; 2];
        inward[axis] = -sign;
        let along = [u - width / 2.0, u, u + width / 2.0];
        let nothing = || invalid("gate_side", format!("the pattern has no wall for a gate on that side near {}: choose another side, or fewer or narrower gates", plan::round(u)));
        let mesh = self.cope.or(self.drag).ok_or_else(nothing)?;
        let (heights, more) = self.gate_wall(o);
        let columns = Columns::new(mesh);
        // Low first: a wall that is not as high as the gate is told by its height.
        let reach = |z: f64| along.iter().map(|&u| level_hit(mesh, world(u, 1.0, z), inward)).try_fold(0.0f64, |far, hit| Some(far.max(hit? - 1.0)));
        let low = reach(heights[0]).ok_or_else(nothing)?;
        let deep = heights.iter().filter_map(|&z| reach(z)).fold(low, f64::max) + more;
        let high = along
            .iter()
            .map(|&u| {
                let [x, y, _] = world(u, -deep, 0.0);
                let run = columns.runs(x, y).into_iter().find(|r| if self.cope.is_some() { r.0 < self.parting + LEVEL } else { r.1 > self.parting - LEVEL });
                run.map_or(0.0, |r| if self.cope.is_some() { r.1 - self.parting } else { f64::INFINITY })
            })
            .fold(f64::INFINITY, f64::min);
        if high < o.gate_thick + ABOVE_GATE {
            let most = ((high - ABOVE_GATE) * 10.0 + 1e-6).floor() / 10.0;
            return Err(if most >= 1.0 {
                invalid("gate_thickness", format!("the pattern's wall in the cope is only {} mm high where the gate meets it: use a gate at most {most} mm thick", plan::round(high)))
            } else {
                nothing()
            });
        }
        Ok(-deep)
    }

    /// The top of the pattern that a feeder at a place stands on.
    fn top(&self, columns: &[Option<Columns>; 2], x: f64, y: f64) -> Option<(f64, f64, bool)> {
        let last = |c: &Option<Columns>| c.as_ref().and_then(|c| c.runs(x, y).last().copied());
        match last(&columns[1]) {
            Some(r) => Some((r.0, r.1, true)),
            None => last(&columns[0]).filter(|r| r.1 > self.parting - LEVEL).map(|r| (r.0, self.parting, false)),
        }
    }

    /// Where the pattern inside a feeder's foot or beside it is as high as the feeder's underside there, or nearly, in
    /// the shape that [`Layout::feeder_body`] gives it. Under a foot that is not level the top may rise by [`SLOPE`]:
    /// that much is no such place, or every ball would have one. Nor is a core print, which is no part of the casting:
    /// [`Pattern::sand`] looks at those.
    fn beside(&self, columns: &[Option<Columns>; 2], f: &Foot, draft: f64) -> Option<[f64; 2]> {
        let (touch, full) = (f.contact / 2.0, f.diameter / 2.0);
        let under = |r: f64| if r < touch { f.at[2] } else { f.at[2] + NECK + r.min(full) - touch + (r - full).max(0.0) / draft.tan() };
        let slope = |r: f64| if f.level { 0.0 } else { SLOPE * r.min(touch) };
        let mut r = 0.0;
        while under(r) < self.bounds.max[2] {
            // Held against the underside one circle farther in, so that a wall between two circles is not missed.
            let low = under(r);
            // Up its side, which is nearly upright, the steps go by height.
            r = if r < touch { (r + LOOK).min(touch) } else if r < full { (r + LOOK).min(full) } else { r + 2.0 * LOOK * draft.tan() };
            // About 1 mm apart.
            let n = (TAU * r).ceil().max(24.0) as usize;
            let mut round = (0..n).map(|k| (TAU * k as f64 / n as f64).sin_cos()).map(|(s, c)| [f.at[0] + r * c, f.at[1] + r * s]);
            if let Some(at) = round.find(|p| self.top(columns, p[0], p[1]).is_some_and(|t| t.1 > low + slope(r) + LEVEL && !self.on_print(*p, t.1))) {
                return Some(at);
            }
        }
        None
    }

    /// Whether the pattern's top at a place, as high as this, is a core print's.
    fn on_print(&self, at: [f64; 2], top: f64) -> bool {
        self.prints.iter().any(|p| {
            let ([along, side], long) = p.along(at);
            (0.0..=long).contains(&along) && side.abs() <= p.r && top <= self.parting + p.high(side) + LOOK
        })
    }

    /// The least sand between a feeder up to `top` and the core prints, and where that is: 0 when it touches one. The
    /// sand there has to hold the core. Only what of a print is higher than the feeder's underside is beside it, and
    /// where the pattern's metal is between them, or over the print, the core holds without that sand.
    fn sand(&self, columns: &[Option<Columns>; 2], f: &Foot, top: f64, draft: f64) -> (f64, [f64; 2]) {
        let outline = f.outline(top, draft);
        let metal = |x: f64, y: f64, z: f64| self.top(columns, x, y).is_some_and(|t| t.1 > z + LOOK);
        let mut least = (f64::INFINITY, [0.0; 2]);
        for print in self.prints.iter().filter(|p| self.parting + p.r > f.low + LEVEL) {
            for [x, y, up] in print.surface(f.low - self.parting, [f.at[0], f.at[1]], outline[4][0] + LEAST_SAND) {
                let (z, d) = (self.parting + up, [x - f.at[0], y - f.at[1]]);
                let r = d[0].hypot(d[1]);
                let (far, near) = to_outline(&outline, [r, z]);
                if far >= least.0.min(LEAST_SAND) || metal(x, y, z) {
                    continue;
                }
                // Straight from the print to the feeder, half a mm at a time.
                let n = (far / 0.5).ceil().max(2.0);
                let between = |t: f64| {
                    let k = if r > 0.0 { (r + t * (near[0] - r)) / r } else { 1.0 };
                    metal(f.at[0] + k * d[0], f.at[1] + k * d[1], z + t * (near[1] - z))
                };
                if far > LEVEL && (1..n as usize).any(|i| between(i as f64 / n)) {
                    continue;
                }
                least = (far, [x, y]);
                if far <= LEVEL {
                    return (0.0, [x, y]);
                }
            }
        }
        least
    }

    /// The feeder's place: of those as thick as the thickest, where its foot has the most room. `thick` is each
    /// place's thickness and where it is, the thickest last. `high` is the cope's height.
    fn feeder(&self, o: &Options, high: f64, draft: f64, thick: &[(f64, V3)], dowels: &[([f64; 2], f64, f64)]) -> Result<Foot, PluginError> {
        let columns = [self.drag, self.cope].map(|m| m.map(Columns::new));
        let most = thick.last().map_or(0.0, |t| t.0);
        let wanted = o.feeder_diameter.unwrap_or(CONTACT * most);
        // How far from the middle the top is one face, more or less level: its radius, and the lowest and the highest there.
        let room = |x: f64, y: f64| {
            let (_, z, cope) = self.top(&columns, x, y)?;
            let (mut r, mut low, mut high) = (0.0, z, z);
            while r < wanted / 2.0 {
                let next = (r + 0.5f64).min(wanted / 2.0);
                let (mut lo, mut hi) = (low, high);
                for k in 0..24 {
                    let (s, c) = (TAU * k as f64 / 24.0).sin_cos();
                    match self.top(&columns, x + next * c, y + next * s) {
                        Some((_, t, on)) if on == cope && (t - z).abs() <= (SLOPE * next).max(LEVEL) => {
                            lo = lo.min(t);
                            hi = hi.max(t);
                        }
                        _ => return Some((r, z, low, high, cope)),
                    }
                }
                (r, low, high) = (next, lo, hi);
            }
            Some((r, z, low, high, cope))
        };
        let mut all: Vec<(f64, Foot)> = Vec::new();
        for &(t, [x, y, _]) in thick.iter().filter(|t| t.0 >= AS_THICK * most) {
            let Some((r, z, low, high, on_cope)) = room(x, y) else { continue };
            // Of places with the same room, the one nearest the pattern's middle.
            let score = r - 1e-3 * (x - self.bounds.mid(0)).hypot(y - self.bounds.mid(1));
            all.push((score, Foot { at: [x, y, z], above: z - self.parting, low, level: high - low < 1e-6, contact: 2.0 * r, diameter: wanted, thick: t, peg: false, on_cope, beside: None, thin: None }));
        }
        // Of places with the same score the first one stays first.
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.retain(|b| b.1.contact >= LEAST_CONTACT);
        if all.is_empty() {
            return Err(invalid("feeder", "the thickest place has no top that a feeder can stand on: it is too narrow or too steep there. Turn the part so that this place has a level top, or turn the feeder off"));
        }
        // The core has to lie in its prints: a feeder never touches one.
        let sand = |f: &Foot| self.sand(&columns, f, self.parting + high, draft);
        let Some((mut foot, mut left)) = all.iter().map(|b| (b.1, sand(&b.1))).find(|f| f.1.0 > 0.0) else {
            return Err(invalid("feeder", "wherever the part is thickest, a feeder would run into a core print, where the core has to lie. Try a smaller Feeder diameter, or turn the feeder off"));
        };
        let as_good = |f: &Foot, than: &Foot| (f.level || !than.level) && f.contact > than.contact - 1e-6;
        // Of places as good, one with enough sand to hold the core. Without any it stays, and the notes say so.
        if left.0 < LEAST_SAND
            && let Some(better) = all.iter().map(|b| b.1).filter(|f| as_good(f, &foot)).map(|f| (f, sand(&f))).find(|f| f.1.0 >= LEAST_SAND)
        {
            (foot, left) = better;
        }
        // A foot that is not level is cut to the pattern, whatever rises there. A level one goes to a place that is
        // free, touches as much and has no less sand to a core print, if one is found, and is cut to the pattern too if
        // not.
        foot.beside = self.beside(&columns, &foot, draft);
        if let (Some(at), true) = (foot.beside, foot.level) {
            let mut others: Vec<Foot> = all.iter().map(|b| b.1).filter(|f| f.at != foot.at && as_good(f, &foot)).collect();
            // The places nearest to this one are mostly beside the same thing: the farthest from it come first.
            let far = |f: &Foot| (f.at[0] - at[0]).hypot(f.at[1] - at[1]);
            others.sort_by(|a, b| far(b).total_cmp(&far(a)));
            let enough = left.0.min(LEAST_SAND);
            if let Some(free) = others.into_iter().map(|f| (f, sand(&f))).filter(|f| f.1.0 >= enough).take(MORE_PLACES).find(|f| self.beside(&columns, &f.0, draft).is_none()) {
                (foot, left) = free;
            }
        }
        foot.thin = Some(left).filter(|l| l.0 < LEAST_SAND);
        let deep = foot.at[2] - PEG - PEG_SHORT - 2.0;
        let under = self.top(&columns, foot.at[0], foot.at[1]).map_or(f64::INFINITY, |r| r.0);
        foot.peg = foot.contact >= 2.0 * PEG && under <= deep && dowels.iter().all(|(at, d, top)| *top < deep || (at[0] - foot.at[0]).hypot(at[1] - foot.at[1]) > (d + PEG) / 2.0 + 2.0);
        Ok(foot)
    }

    /// Where everything goes. `high` is the cope's height, `draft` is the slope of the outside walls (radians), `dowels` each one's middle,
    /// diameter and top.
    pub fn layout(&self, o: &Options, high: f64, draft: f64, thick: &[(f64, V3)], dowels: &[([f64; 2], f64, f64)]) -> Result<Layout, PluginError> {
        let foot = if o.feeder { Some(self.feeder(o, high, draft, thick, dowels)?) } else { None };
        let mut out = Layout { runner: None, gates: Vec::new(), recesses: Vec::new(), better: Vec::new(), sprue: None, basin: None, foot, draft };
        if !o.sprue && !o.runner {
            return Ok(out);
        }
        let rect = |u: [f64; 2], v: [f64; 2]| on_side(o.side, self.edge(o.side), u, v);
        let (runner, gate) = (o.runner_wide(draft), o.gate_wide(draft));
        if o.runner && o.sprue && runner < o.foot + 2.0 * ROUND_FOOT {
            return Err(invalid("runner_width", format!("too narrow for the sprue's foot: use at least {} mm, or 0", plan::round(o.foot + 2.0 * ROUND_FOOT))));
        }
        let n = if o.runner { o.gates } else { 0 };
        let mid = |i: usize| self.gate_mid(o, n, i);
        if n > 0 {
            out.gates = self.gates(o, draft)?.ok_or_else(|| self.gate_meets_print(o, draft))?;
            out.recesses = out.gates.iter().filter_map(|g| self.recess(o, g)).collect();
            if !out.recesses.is_empty() {
                let clean = |o: &Options| matches!(self.gates(o, draft), Ok(Some(all)) if all.iter().all(|g| self.recess(o, g).is_none()));
                out.better = SIDES.iter().filter(|s| s.0 != o.side && clean(&Options { side: s.0, ..*o })).map(|s| s.1).collect();
            }
        }
        let half = if n > 0 { gate / 2.0 } else { 0.0 };
        // Without a runner nothing ties it to a distance, so a wide one stands farther off.
        let off = o.gate_length + runner / 2.0;
        let mut sprue = [mid(0) - half - LEAD, if o.runner { off } else { off.max(LEAST_SAND + o.top / 2.0) }];
        // The ledge round the sprue, and the pool beyond it, as long as it is wide.
        let ledge = o.top / 2.0 + EDGE + FLAT;
        let basin = |sprue: [f64; 2]| {
            o.basin.map(|b| {
                let v = [sprue[1] - b.width / 2.0, sprue[1] + b.width / 2.0];
                (rect([sprue[0] - ledge - b.width, sprue[0] - ledge], v), rect([sprue[0] - ledge - b.width, sprue[0] + ledge], v))
            })
        };
        if let (Some(f), true) = (out.foot, o.sprue) {
            let round = Rect::round([f.at[0], f.at[1]], out.feeder_top(&f, high) / 2.0);
            let near = |s: [f64; 2]| basin(s).map_or_else(|| Rect::round(rect([s[0]; 2], [s[1]; 2]).min, o.top / 2.0), |b| b.1).apart(&round);
            while near(sprue) < LEAST_SAND {
                sprue[0] -= 1.0;
            }
        }
        if o.runner {
            out.runner = Some(rect([sprue[0] - o.foot / 2.0 - BEHIND, mid(n.max(1) - 1) + half + o.past], [o.gate_length, o.gate_length + runner]));
        }
        if o.sprue {
            let at = rect([sprue[0]; 2], [sprue[1]; 2]).min;
            out.sprue = Some(at);
            out.basin = basin(sprue);
        }
        Ok(out)
    }
}

impl Layout {
    /// What all of it takes up from above, the pattern's own box with it, under a cope `high`.
    pub fn footprint(&self, o: &Options, pattern: &Rect, high: f64) -> Rect {
        let all = [self.runner, self.sprue.map(|s| Rect::round(s, o.top / 2.0)), self.basin.map(|b| b.1), self.foot.map(|f| Rect::round([f.at[0], f.at[1]], self.feeder_top(&f, high) / 2.0))];
        all.into_iter().flatten().chain(self.gates.iter().copied()).fold(*pattern, |a, b| Rect { min: [0, 1].map(|i| a.min[i].min(b.min[i])), max: [0, 1].map(|i| a.max[i].max(b.max[i])) })
    }

    /// The feeder's diameter at the top of the cope: it is drawn upward, so it gets wider by the draft.
    fn feeder_top(&self, f: &Foot, high: f64) -> f64 {
        f.diameter + 2.0 * high * self.draft.tan()
    }

    /// The gates that the feeder runs into: those whose top is over its foot, and reaches under it or beside it.
    fn gates_in_feeder(&self, o: &Options, f: &Foot, top: f64) -> Vec<usize> {
        let high = f.at[2] - f.above + o.gate_thick;
        // It gets wider going up: it is widest at the gate's top.
        let wide = f.outline(top, self.draft).windows(2).filter(|w| w[0][1] < high).map(|w| w[0][0] + (w[1][0] - w[0][0]) * ((high - w[0][1]) / (w[1][1] - w[0][1])).min(1.0)).fold(f.contact / 2.0, f64::max);
        let round = Rect::round([f.at[0], f.at[1]], wide);
        (0..self.gates.len()).filter(|&i| high > f.low && self.gates[i].apart(&round) < 0.0).collect()
    }

    /// Checks what depends on the cope's height, `top` being its upper edge: what has no room is refused.
    pub fn check(&self, o: &Options, pattern: &Bounds, parting: f64, top: f64) -> Result<(), PluginError> {
        let r = plan::round;
        let high = top - parting;
        let over = Rect { min: [pattern.min[0], pattern.min[1]], max: [pattern.max[0], pattern.max[1]] };
        if let (Some(b), Some((_, all))) = (o.basin, self.basin) {
            let left = high - b.depth + b.ridge;
            if left < LEAST_SPRUE {
                return Err(invalid("basin_depth", format!("the cope is {} mm high, which leaves only {} mm of sprue under the basin: make the basin at most {} mm deep, or ask for more sand above", r(high), r(left), r(b.depth - LEAST_SPRUE + left))));
            }
            let below = top - b.depth - pattern.max[2];
            if all.apart(&over) < LEAST_SAND - 1e-6 && below < LEAST_SAND {
                return Err(invalid("basin_depth", format!("the basin's floor would be only {} mm above the pattern's top, and it reaches over it: ask for more sand above, a longer gate, or a shallower basin", r(below))));
            }
        }
        if let Some(at) = self.sprue {
            // It gets wider going up, so it is nearest at the pattern's top.
            let long = high - o.basin.map_or(0.0, |b| b.depth - b.ridge);
            let up = ((pattern.max[2] - parting) / long).clamp(0.0, 1.0);
            let left = Rect::round(at, (o.foot + (o.top - o.foot) * up) / 2.0).apart(&over);
            if left < LEAST_SAND - 1e-6 {
                let longer = ((o.gate_length + LEAST_SAND - left) * 10.0 - 1e-6).ceil() / 10.0;
                return Err(invalid("gate_length", format!("only {} mm of sand would be left between the sprue and the pattern, and the least is {LEAST_SAND} mm: use at least {} mm from the pattern to the runner, or a narrower sprue", r(left.max(0.0)), r(longer))));
            }
        }
        if let Some(f) = self.foot {
            // It widens at 45 degrees from what it touches.
            let wide = f.at[2] + NECK + (f.diameter - f.contact) / 2.0;
            if wide > top - NECK {
                return Err(invalid("feeder_diameter", format!("the cope is only {} mm high over the feeder's place: too low for one of {} mm. Ask for more sand above, or type a smaller one", r(top - f.at[2]), r(f.diameter))));
            }
        }
        Ok(())
    }

    /// The runner in the drag, and the gates in the cope, as bodies at the parting.
    pub fn feed(&self, o: &Options, parting: f64) -> Result<(Option<String>, Vec<String>), PluginError> {
        let runner = match self.runner {
            Some(r) => Some(block(r, [parting - o.runner_depth, parting], true, self.draft, ("runner_width", "Runner in work"))?),
            None => None,
        };
        let gates = self.gates.iter().map(|&g| block(g, [parting, parting + o.gate_thick], false, self.draft, ("gate_width", "Gate in work"))).collect::<Result<_, _>>()?;
        Ok((runner, gates))
    }

    /// The sprue with its basin, a peg of `peg` mm under it, standing at the parting under a cope up to `top`.
    pub fn sprue_body(&self, o: &Options, parting: f64, top: f64, peg: Option<f64>) -> Result<Option<String>, PluginError> {
        let Some([x, y]) = self.sprue else { return Ok(None) };
        let ledge = o.basin.map_or(top, |b| top - b.depth + b.ridge);
        let (foot, wide) = (o.foot / 2.0, o.top / 2.0);
        // Under a basin it goes on a little into it, so that no two faces lie on each other.
        let more = if o.basin.is_some() { NECK } else { 0.0 };
        let grown = wide + more * (wide - foot) / (ledge - parting);
        let name = if o.basin.is_some() { "Sprue and basin pattern" } else { "Sprue pattern" };
        let reply = run("solid.cone", json!({"radius": foot, "top_radius": grown, "height": ledge + more - parting, "base": [x, y, parting], "axis": "Z", "body_name": name}))?;
        let body = host::created(&reply, "solid.cone")?;
        if let (Some(b), Some((pool, all))) = (o.basin, self.basin) {
            let upper = block(all, [ledge, top], true, self.draft, ("basin_width", "Basin in work"))?;
            // The pool starts inside the ledge's block, a hair narrower than that is there.
            let inset = (top - ledge - NECK) * self.draft.tan() + 0.2;
            let (axis, _) = o.side;
            let mut deep = pool;
            for i in 0..2 {
                deep.min[i] += inset;
                deep.max[i] -= if i == axis { inset } else { 0.0 };
            }
            let lower = block(deep, [top - b.depth, ledge + NECK], true, self.draft, ("basin_width", "Pool in work"))?;
            run("solid.combine", json!({"target": body, "tools": [upper, lower], "operation": "join"}))?;
            let round = json!({"type": "fillet", "body": body, "edges": [[x + wide, y, ledge]], "radius": format!("{EDGE} mm"), "fit": "reduce", "overflow": "keep_edges", "tangent_chain": true, "turn": "auto"});
            if !host::attempt(round)?.is_ok_and(|m| !m.warning.is_some_and(|w| w.contains("reduced"))) {
                return Err(invalid("basin_width", format!("SolidCraft can't make the round edge of {EDGE} mm from the ridge into the sprue: use a wider basin, or a narrower sprue top")));
            }
        }
        if let Some(long) = peg {
            run("solid.cylinder", json!({"diameter": self.sprue_peg(o), "height": long + NECK, "base": [x, y, parting - long], "axis": "Z", "operation": "join", "targets": [body]}))?;
        }
        host::colour(&body, COLOUR)?;
        Ok(Some(body))
    }

    /// The peg under the sprue is half as thick as its foot.
    fn sprue_peg(&self, o: &Options) -> f64 {
        o.foot / 2.0
    }

    /// How long the peg is that a board of this thickness takes.
    pub fn peg_in(board: f64) -> f64 {
        PEG.min(board - PEG_SHORT - 1.0)
    }

    /// The feeder up to `top`, its foot shaped to `under`, the half it stands on. Beside a low foot, or on the flat
    /// back of a pattern in the drag, the `gates` can be in its way: it goes over them, and they feed it.
    pub fn feeder_body(&self, o: &Options, top: f64, under: &str, gates: &[String]) -> Result<Option<String>, PluginError> {
        let Some(f) = self.foot else { return Ok(None) };
        let [x, y, z] = f.at;
        let (touch, full) = (f.contact / 2.0, f.diameter / 2.0);
        // Very near to a print too, whose sides have their draft.
        let cut = !f.level || f.beside.is_some() || f.thin.is_some_and(|t| t.0 < NECK);
        // A foot that is cut starts inside the half under it, so that no two faces lie on each other. At the parting
        // the half that it is cut to is only beside it.
        let from = if cut && f.on_cope { f.low - NECK } else { z };
        let reply = run("solid.cylinder", json!({"diameter": f.contact, "height": z + NECK - from, "base": [x, y, from], "axis": "Z", "body_name": "Feeder pattern"}))?;
        let body = host::created(&reply, "solid.cylinder")?;
        let wide = z + NECK + full - touch;
        if full - touch > 1e-6 {
            run("solid.cone", json!({"radius": touch, "top_radius": full, "height": full - touch, "base": [x, y, z + NECK], "axis": "Z", "operation": "join", "targets": [body]}))?;
        }
        run("solid.cone", json!({
            "radius": full, "top_radius": full + (top - wide) * self.draft.tan(), "height": top - wide, "base": [x, y, wide], "axis": "Z", "operation": "join", "targets": [body]
        }))?;
        let mut shaped: Vec<&str> = if cut { vec![under] } else { Vec::new() };
        shaped.extend(self.gates_in_feeder(o, &f, top).into_iter().map(|i| gates[i].as_str()));
        if !shaped.is_empty() {
            run("solid.combine", json!({"target": body, "tools": shaped, "operation": "cut", "keep_tools": true}))?;
        }
        if f.peg {
            run("solid.cylinder", json!({"diameter": PEG, "height": PEG + NECK, "base": [x, y, z - PEG], "axis": "Z", "operation": "join", "targets": [body]}))?;
        }
        host::colour(&body, COLOUR)?;
        Ok(Some(body))
    }

    /// Drills the pegs' holes: the sprue's in the board, which is `lift` thick, and the feeder's in `target`.
    pub fn peg_holes(&self, o: &Options, target: &str, parting: f64, lift: f64) -> Result<(), PluginError> {
        let mut holes = Vec::new();
        if let (Some([x, y]), true) = (self.sprue, lift > 0.0) {
            holes.push(([x, y, parting + lift], self.sprue_peg(o), Self::peg_in(lift)));
        }
        if let Some(f) = self.foot.filter(|f| f.peg) {
            holes.push(([f.at[0], f.at[1], f.at[2] + lift], PEG, PEG));
        }
        for ([x, y, z], d, long) in holes {
            run("solid.cylinder", json!({"diameter": d + 2.0 * PEG_PLAY, "height": long + PEG_SHORT + 1.0, "base": [x, y, z - long - PEG_SHORT], "axis": "Z", "operation": "cut", "targets": [target]}))?;
        }
        Ok(())
    }

    /// The numbers, for the reply.
    pub fn figures(&self, o: &Options, high: f64) -> Value {
        let r = plan::round;
        json!({
            "sprue": self.sprue.map(|at| json!({"at": at.map(r), "foot_mm": o.foot, "top_mm": o.top, "foot_mm2": r(disc(o.foot))})),
            "basin": o.basin.filter(|_| self.sprue.is_some()).map(|b| json!({"width_mm": b.width, "depth_mm": b.depth, "ridge_mm": b.ridge})),
            "runner": self.runner.map(|_| json!({"width_mm": r(o.runner_wide(self.draft)), "depth_mm": o.runner_depth, "section_mm2": r(section(o.runner_wide(self.draft), o.runner_depth, self.draft)), "past_the_last_gate_mm": o.past})),
            "gates": (!self.gates.is_empty()).then(|| json!({"count": self.gates.len(), "width_mm": r(o.gate_wide(self.draft)), "thickness_mm": o.gate_thick, "section_mm2": r(self.gates.len() as f64 * section(o.gate_wide(self.draft), o.gate_thick, self.draft)),
                "recesses": self.recesses.iter().map(|q| json!({"at": q.at.map(r), "deep_mm": r(q.deep), "volume_mm3": r(q.volume)})).collect::<Vec<_>>(), "sides_without": self.better})),
            "feeder": self.foot.map(|f| json!({"at": f.at.map(r), "diameter_mm": r(f.diameter), "touches_mm": r(f.contact), "place_is_thick_mm": r(f.thick), "peg": f.peg})),
            "metal_height_mm": r(high),
        })
    }

    /// What to know about these pieces. `high` is how high the metal stands over the parting.
    pub fn notes(&self, o: &Options, high: f64) -> Vec<String> {
        let r = plan::round;
        let mut out = Vec::new();
        out.push("the sizes of the pouring patterns are for small aluminum parts in green sand only. They are starting values that you can change, not a design that was checked: nobody has cast with them yet, and the tool computes no flow and no filling time".to_string());
        if self.sprue.is_some() {
            out.push(format!(
                "from one founder's practice, with no second source: a sprue of 8 mm at the foot and about 13 mm at the top (https://youtu.be/m6W71s-cd_0?t=248){}. That a sprue gets thinner toward the casting is also in the US Navy Foundry Manual (NAVSHIPS 250-0334, 1958, page 95)",
                if o.basin.is_some() { ", a basin about 32 mm wide and 30 mm deep, with a ridge 5 to 10 mm above its floor (https://youtu.be/m6W71s-cd_0?t=504). The ridge's height counts from the floor, not from the top. The pool's length and the round edge are our choice" } else { "" }
            ));
            if high > 90.0 {
                out.push(format!("the metal stands {} mm high over the parting. For small parts one founder's practice is a little over 3 in, about 76 mm (https://youtu.be/XrIK-8stoiE?t=1110): less sand above may be enough", r(high)));
            }
        }
        if self.runner.is_some() {
            let areas = [disc(o.foot), section(o.runner_wide(self.draft), o.runner_depth, self.draft), self.gates.len() as f64 * section(o.gate_wide(self.draft), o.gate_thick, self.draft)];
            out.push(format!(
                "cross-sections of sprue foot, runner and gates: {} : {} : {} mm². The manual gives 1:3:3 for an aluminum plate (page 96). A runner below the gates that goes on past the last one is one founder's practice (https://youtu.be/99n1fDkBEPw?t=279). How far past, the depths and the gate's length are our choice",
                r(areas[0].round()), r(areas[1].round()), r(areas[2].round())
            ));
        }
        if !self.recesses.is_empty() {
            let places: Vec<String> = self.recesses.iter().map(|q| format!("near ({}, {}) it goes on for {} mm, about {} cm³ of metal", r(q.at[0].round()), r(q.at[1].round()), r(q.deep.round()), r((q.volume / 100.0).round() / 10.0))).collect();
            let fix = if self.better.is_empty() { "No other side is free of this: try a narrower gate".to_string() } else { format!("On which side: choose {}, or try a narrower gate", self.better.join(" or ")) };
            out.push(format!(
                "A GATE IS ONLY PARTLY IN FRONT OF THE NEAREST WALL. Beside it the gate goes on to the wall behind, and metal fills the room between: {}. You can't saw that off straight along the part's side. {fix}",
                places.join("; ")
            ));
        }
        if let Some(f) = self.foot {
            out.push(format!(
                "the feeder stands on the thickest place, about {} mm thick (one founder's practice: https://youtu.be/XrIK-8stoiE?t=1084), is {} mm across and touches the pattern over {} mm. The manual asks for a contact of at least 1 1/2 times the thickness (page 101) and a height of 1 1/2 times the diameter (page 100); this one is {} mm high{}{}",
                r((f.thick * 10.0).round() / 10.0), r(f.diameter), r(f.contact), r((high_over(f, high) * 10.0).round() / 10.0),
                if high_over(f, high) < TALL * f.diameter - 0.1 { format!(". IT IS LOWER THAN THAT, which asks for {} mm: ask for more sand above, or it can run empty before the place has set", r((TALL * f.diameter * 10.0).round() / 10.0)) } else { String::new() },
                if f.contact < CONTACT * f.thick - 0.1 { ". IT TOUCHES LESS THAN THAT, because the pattern's top is no wider there or the diameter you typed is smaller: the place can still end up hollow" } else { "" }
            ));
            if let Some([x, y]) = f.beside {
                out.push(format!(
                    "THE FEEDER GROWS TOGETHER WITH THE PART, or nearly, near ({}, {}), where the part rises at its foot. Before you close the mold, look at the sand round the foot there: if it is only a thin edge that would break off, take it away. After casting you can't saw the feeder off straight: saw above what rises there, then cut round it and file. A feeder on a flat face comes off much more easily (NAVPERS 10584, page 307): if you can, turn the part so that its thickest place has a wide level top",
                    r(x.round()), r(y.round())
                ));
            }
            if let Some((sand, [x, y])) = f.thin {
                out.push(format!(
                    "ONLY ABOUT {} MM OF SAND is between the feeder and a core print near ({}, {}), and it has to hold the core there (the gates keep {LEAST_SAND} mm, our choice): look at it before you close the mold, or try a smaller Feeder diameter",
                    r((sand * 10.0).floor() / 10.0), r(x.round()), r(y.round())
                ));
            }
            if !f.peg {
                out.push("the feeder has no peg, because the pattern has no room for its hole: hold it in place while you ram".into());
            }
        }
        out
    }
}

/// Whether a wall, as (along, width, how far off) in order along it, bends only away on both sides, as a round one.
fn curves_away(wall: &[(f64, f64, f64)]) -> bool {
    let slopes: Vec<f64> = wall.windows(2).map(|w| (w[1].2 - w[0].2) / (w[1].0 - w[0].0)).collect();
    slopes.windows(2).all(|s| s[1] > s[0] - 0.1)
}

/// `high` counts from the parting; the feeder starts at its foot.
fn high_over(f: Foot, high: f64) -> f64 {
    high - f.above
}

/// The cross-section of a bar whose sides slope.
fn section(width: f64, high: f64, draft: f64) -> f64 {
    high * (width - high * draft.tan())
}

/// A block between two heights whose four sides slope: it keeps its size at the top (and is drawn up, or lies
/// in the drag), or at the bottom.
fn block(r: Rect, z: [f64; 2], keeps_top: bool, draft: f64, (field, name): (&str, &str)) -> Result<String, PluginError> {
    let body = host::block([r.min[0], r.min[1], z[0]], [r.max[0], r.max[1], z[1]], name)?;
    let (x, y, m) = ((r.min[0] + r.max[0]) / 2.0, (r.min[1] + r.max[1]) / 2.0, (z[0] + z[1]) / 2.0);
    let sides = [[r.min[0], y, m], [r.max[0], y, m], [x, r.min[1], m], [x, r.max[1], m]];
    let (keeps, way) = if keeps_top { (z[1], -1.0) } else { (z[0], 1.0) };
    let tilted = host::attempt(json!({
        "type": "draft", "body": body, "faces": sides, "angle": format!("{} deg", draft.to_degrees()), "pull": [0.0, 0.0, way],
        "neutral": {"type": "custom", "plane": {"origin": [x, y, keeps], "x_dir": [1.0, 0.0, 0.0], "y_dir": [0.0, 1.0, 0.0]}}
    }))?;
    if tilted.is_err() {
        return Err(invalid(field, format!("SolidCraft can't slope its sides by the draft of {} degrees: make it wider or less deep, or use less draft", plan::round(draft.to_degrees()))));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    const DRAFT: f64 = 0.017453292519943295;

    fn read(p: Value) -> Result<Options, PluginError> {
        Options::read(&p, "aluminum", true)
    }
    fn refused<T: std::fmt::Debug>(r: Result<T, PluginError>) -> (String, String) {
        match r {
            Err(PluginError::InvalidInput(f)) => (f.field, f.reason),
            other => panic!("{other:?}"),
        }
    }
    const ALL: &str = r#"{"sprue": true, "runner": true, "feeder": true}"#;
    fn all() -> Value {
        serde_json::from_str(ALL).unwrap()
    }

    #[test]
    fn nothing_is_made_unless_it_is_asked_for_and_only_for_aluminum() {
        assert!(!read(json!({})).unwrap().any());
        for (key, field) in [("sprue", "sprue"), ("runner", "runner"), ("feeder", "feeder")] {
            let (at, why) = refused(Options::read(&json!({ key: true }), "bronze", true));
            assert!(at == field && why.contains("none for another metal"), "{why}");
        }
        assert!(Options::read(&json!({}), "bronze", false).is_ok());
        assert_eq!(refused(Options::read(&json!({"runner": true}), "aluminum", false)).0, "runner");
        assert!(Options::read(&json!({"sprue": true, "feeder": true}), "aluminum", false).is_ok());
        let o = read(all()).unwrap();
        // 2 kg of aluminum is 741 cm³.
        assert!(small_enough(&o, 740e3).is_ok());
        let why = refused(small_enough(&o, 742e3)).1;
        assert!(why.contains("only for small parts, up to 2 kg") && why.contains("about 2.01 kg"), "{why}");
        assert!(small_enough(&read(json!({})).unwrap(), 9e9).is_ok());
        for bad in [json!({"sprue": true, "sprue_top": 8}), json!({"sprue": true, "basin_ridge": 26}), json!({"sprue": true, "basin_width": 20}), json!({"gates": 5}), json!({"gate_side": "up"}), json!({"runner_width": 2})] {
            assert!(read(bad.clone()).is_err(), "{bad}");
        }
    }

    /// The foot of 8 mm is 50.27 mm², so runner and gates have at least 150.8 with their sloping sides.
    #[test]
    fn runner_and_gates_have_three_times_the_foots_section() {
        for gates in 1..=4 {
            let o = read(json!({"sprue": true, "runner": true, "gates": gates})).unwrap();
            let runner = section(o.runner_wide(DRAFT), o.runner_depth, DRAFT);
            let gate = gates as f64 * section(o.gate_wide(DRAFT), o.gate_thick, DRAFT);
            assert!((150.79..152.5).contains(&runner), "{runner}");
            assert!((150.79..153.3).contains(&gate), "{gate}");
        }
        assert_eq!(read(json!({"runner": true, "runner_width": 20})).unwrap().runner_wide(DRAFT), 20.0);
    }

    /// A plate 100 x 60 with 10 mm in each half, and a boss 30 mm wide on it.
    fn plate() -> [Mesh; 2] {
        let boss = cuboid([35.0, 15.0, 10.0], [65.0, 45.0, 30.0]);
        [cuboid([0.0, 0.0, -10.0], [100.0, 60.0, 0.0]), Mesh::merged(&[cuboid([0.0; 3], [100.0, 60.0, 10.0]), boss])]
    }
    fn on(halves: &[Mesh; 2]) -> Pattern<'_> {
        let bounds = Bounds { min: [0.0, 0.0, -10.0], max: [100.0, 60.0, 30.0] };
        Pattern { drag: Some(&halves[0]), cope: Some(&halves[1]), bounds, part: bounds, prints: Vec::new(), parting: 0.0 }
    }
    const BOSS: [(f64, V3); 3] = [(20.0, [5.0, 5.0, 0.0]), (30.0, [41.0, 21.0, 15.0]), (30.0, [50.0, 30.0, 15.0])];

    #[test]
    fn everything_lies_in_line_on_each_side() {
        let halves = plate();
        for side in ["front", "back", "left", "right"] {
            let mut p = all();
            p["gate_side"] = json!(side);
            let o = read(p).unwrap();
            let l = on(&halves).layout(&o, 88.9, DRAFT, &BOSS, &[]).unwrap();
            let (axis, sign) = o.side;
            let (runner, gate, sprue) = (l.runner.unwrap(), l.gates[0], l.sprue.unwrap());
            let pattern = Rect { min: [0.0; 2], max: [100.0, 60.0] };
            // The runner is a gate's length off the pattern, on its side; the gate goes half a mm into the wall.
            assert!((runner.apart(&pattern) - 20.0).abs() < 1e-9, "{side} {runner:?}");
            assert!((if sign > 0.0 { runner.min[axis] > pattern.max[axis] } else { runner.max[axis] < pattern.min[axis] }), "{side}");
            assert!((gate.apart(&pattern) + INTO).abs() < 1e-6, "{side} {gate:?}");
            // The sprue stands inside the runner, clear of the gate, and the runner goes on past the gate.
            assert!((0..2).all(|i| runner.min[i] + 4.0 < sprue[i] && sprue[i] < runner.max[i] - 4.0));
            assert!((gate.min[1 - axis] - sprue[1 - axis] - LEAD).abs() < 1e-9 && (runner.max[1 - axis] - gate.max[1 - axis] - 25.0).abs() < 1e-9);
            // The pool is behind the sprue, away from the gate, and clear of the pattern.
            let (pool, whole) = l.basin.unwrap();
            assert!(pool.max[1 - axis] < sprue[1 - axis] - 6.5 && whole.apart(&pattern) >= LEAST_SAND - 1e-9, "{side} {pool:?}");
            let print = l.footprint(&o, &pattern, 60.0);
            assert!([runner, gate, whole].iter().all(|r| (0..2).all(|i| print.min[i] <= r.min[i] && r.max[i] <= print.max[i])));
        }
    }

    #[test]
    fn a_gate_needs_a_wall_as_high_as_it_is_and_laps_over_a_flat_back() {
        let halves = plate();
        let with = |p: Value| read(p).unwrap();
        // The wall in the cope is 10 mm: a gate of 9.9 mm is the most.
        let (field, why) = refused(on(&halves).layout(&with(json!({"runner": true, "gate_thickness": 10})), 88.9, DRAFT, &[], &[]));
        assert!(field == "gate_thickness" && why.contains("at most 9.9 mm"), "{why}");
        assert!(on(&halves).layout(&with(json!({"runner": true, "gate_thickness": 9.9})), 88.9, DRAFT, &[], &[]).is_ok());
        // Only the drag half: the gate lies on its back.
        let low = Bounds { min: [0.0, 0.0, -10.0], max: [100.0, 60.0, 0.0] };
        let flat = Pattern { cope: None, bounds: low, part: low, ..on(&halves) };
        let l = flat.layout(&with(json!({"runner": true})), 88.9, DRAFT, &[], &[]).unwrap();
        assert!((l.gates[0].max[1] - LAP).abs() < 1e-6, "{:?}", l.gates);
        // A gate wider than the side has no wall at its corners, and three of them have no room.
        assert_eq!(refused(on(&halves).layout(&with(json!({"runner": true, "gate_width": 110})), 88.9, DRAFT, &[], &[])).0, "gate_side");
        assert_eq!(refused(on(&halves).layout(&with(json!({"runner": true, "gates": 3, "gate_width": 30})), 88.9, DRAFT, &[], &[])).0, "gates");
        assert_eq!(on(&halves).layout(&with(json!({"runner": true, "gates": 3})), 88.9, DRAFT, &[], &[]).unwrap().gates.len(), 3);
    }

    #[test]
    fn the_feeder_stands_where_its_foot_has_the_most_room() {
        let halves = plate();
        let place = |p: Value, dowels: &[([f64; 2], f64, f64)]| on(&halves).layout(&read(p).unwrap(), 88.9, DRAFT, &BOSS, dowels).map(|l| l.foot.unwrap());
        let f = place(json!({"feeder": true}), &[]).unwrap();
        // In the middle of the boss, 1 1/2 x 30 mm across, and touching the 30 mm that are there.
        assert_eq!((f.at, f.diameter, f.contact, f.level, f.peg, f.on_cope), ([50.0, 30.0, 30.0], 45.0, 30.0, true, true, true));
        // A dowel's hole just under it leaves no room for the peg.
        assert!(!place(json!({"feeder": true}), &[([50.0, 30.0], 6.0, 25.0)]).unwrap().peg);
        assert!(place(json!({"feeder": true}), &[([50.0, 30.0], 6.0, 9.0)]).unwrap().peg);
        // The sprue and its basin keep off a feeder that reaches over the pattern's side.
        let wide = read(json!({"sprue": true, "feeder": true, "feeder_diameter": 120})).unwrap();
        let l = on(&halves).layout(&wide, 88.9, DRAFT, &BOSS, &[]).unwrap();
        let f = l.foot.unwrap();
        assert!(l.basin.unwrap().1.apart(&Rect::round([50.0, 30.0], l.feeder_top(&f, 88.9) / 2.0)) >= LEAST_SAND);
        let small = place(json!({"feeder": true, "feeder_diameter": 20}), &[]).unwrap();
        assert_eq!((small.contact, small.diameter), (20.0, 20.0));
        // On a spike of 3 mm there is no place to stand.
        let spike = [halves[0].clone(), cuboid([48.0, 28.0, 0.0], [51.0, 31.0, 30.0])];
        assert_eq!(refused(on(&spike).layout(&read(json!({"feeder": true})).unwrap(), 88.9, DRAFT, &[(30.0, [49.5, 29.5, 10.0])], &[])).0, "feeder");
    }

    /// A block with a neck on it: on the level shoulder beside the neck, a feeder gets wider into the neck (#126).
    #[test]
    fn a_feeder_is_cut_to_what_rises_beside_it_when_no_place_as_good_is_free() {
        let lay = |high: f64, p: Value, places: &[(f64, V3)]| {
            let cope = Mesh::merged(&[cuboid([-40.0, -20.0, 0.0], [40.0, 20.0, 30.0]), cuboid([-6.0, -6.0, 30.0], [6.0, 6.0, 30.0 + high])]);
            let bounds = Bounds { min: [-40.0, -20.0, 0.0], max: [40.0, 20.0, 30.0 + high] };
            let pattern = Pattern { drag: None, cope: Some(&cope), bounds, part: bounds, prints: Vec::new(), parting: 0.0 };
            let o = read(p).unwrap();
            let l = pattern.layout(&o, 88.9, DRAFT, places, &[]).unwrap();
            (l.foot.unwrap(), l.notes(&o, 88.9).join("\n"))
        };
        let one = [(30.0, [-18.0, 0.0, 0.0])];
        let (f, said) = lay(9.0, json!({"feeder": true}), &one);
        assert!(f.level && f.at == [-18.0, 0.0, 30.0] && f.beside.is_some_and(|p| p.iter().all(|x| x.abs() <= 6.0)), "{f:?}");
        assert!(said.contains("GROWS TOGETHER") && said.contains("page 307"), "{said}");
        // True of a near miss too, the sand not always thin, and the step in the mold before the saw.
        let at = |words: &str| said.find(words).unwrap_or_else(|| panic!("{words}: {said}"));
        assert!(at("or nearly") < at("Before you close the mold") && at("if it is only a thin edge") < at("After casting"), "{said}");
        // One that stays as wide as its foot goes past the neck, and nothing is said.
        let (f, said) = lay(9.0, json!({"feeder": true, "feeder_diameter": 20}), &one);
        assert!(f.beside.is_none() && !said.contains("GROWS TOGETHER"), "{said}");
        // 12 mm to the neck, and 11.9 at the foot: its own slope reaches a tall neck, and not a low one.
        let narrow = json!({"feeder": true, "feeder_diameter": 23.8});
        assert!(lay(3.0, narrow.clone(), &one).0.beside.is_none());
        assert!(lay(50.0, narrow.clone(), &one).0.beside.is_some());
        // A place farther off that touches as much is free, and is taken. One at the edge touches less, and is not.
        let f = lay(50.0, narrow.clone(), &[(30.0, [-24.0, 0.0, 0.0]), one[0]]).0;
        assert!(f.at[0] == -24.0 && f.beside.is_none(), "{f:?}");
        let f = lay(50.0, narrow, &[(30.0, [-32.0, 0.0, 0.0]), one[0]]).0;
        assert!(f.at[0] == -18.0 && f.beside.is_some(), "{f:?}");
    }

    /// The thickest place is in the drag at the parting: the feeder stands on the cope's side over it. Where a wall
    /// of the cope stands beside that place, the feeder is cut to the wall.
    #[test]
    fn over_a_thick_place_in_the_drag_the_feeder_stands_at_the_parting() {
        let halves = [cuboid([-40.0, -20.0, -30.0], [40.0, 20.0, 0.0]), cuboid([0.0, -20.0, 0.0], [10.0, 20.0, 25.0])];
        let foot = |cope: bool| {
            let bounds = Bounds { min: [-40.0, -20.0, -30.0], max: [40.0, 20.0, if cope { 25.0 } else { 0.0 }] };
            let pattern = Pattern { drag: Some(&halves[0]), cope: cope.then_some(&halves[1]), bounds, part: bounds, prints: Vec::new(), parting: 0.0 };
            pattern.layout(&read(json!({"feeder": true})).unwrap(), 88.9, DRAFT, &[(30.0, [-20.0, 0.0, -15.0])], &[]).unwrap().foot.unwrap()
        };
        for cope in [false, true] {
            let f = foot(cope);
            assert!(!f.on_cope && f.at[2] == 0.0 && f.beside.is_some() == cope, "{f:?}");
        }
    }

    /// All of a part in the cope with a feeder on it, and what the notes say.
    fn alone(cope: &Mesh, prints: Vec<Print>, p: Value, places: &[(f64, V3)]) -> Result<(Foot, String), PluginError> {
        let (min, max) = cope.bounds();
        let bounds = Bounds { min, max };
        let o = read(p).unwrap();
        let l = Pattern { drag: None, cope: Some(cope), bounds, part: bounds, prints, parting: 0.0 }.layout(&o, 88.9, DRAFT, places, &[])?;
        Ok((l.foot.unwrap(), l.notes(&o, 88.9).join("\n")))
    }

    /// A boss 4 mm wide on a level top, 25 mm from the feeder's middle and between two of the 24 ways in which the
    /// foot's room is looked for: the foot is 60 mm across and goes over it.
    #[test]
    fn a_feeder_is_cut_to_what_rises_wholly_inside_its_foot() {
        let (s, c) = 7.5f64.to_radians().sin_cos();
        let boss = cuboid([25.0 * c - 2.0, 25.0 * s - 2.0, 40.0], [25.0 * c + 2.0, 25.0 * s + 2.0, 50.0]);
        let block = cuboid([-60.0, -60.0, 0.0], [60.0, 60.0, 40.0]);
        let (f, said) = alone(&Mesh::merged(&[block.clone(), boss]), Vec::new(), json!({"feeder": true}), &[(40.0, [0.0; 3])]).unwrap();
        assert!(f.level && f.contact == 60.0 && f.beside.is_some_and(|p| (p[0] - 25.0 * c).abs() <= 2.0 && (p[1] - 25.0 * s).abs() <= 2.0), "{f:?}");
        assert!(said.contains("GROWS TOGETHER WITH THE PART, or nearly, near (2"), "{said}");
        assert!(alone(&block, Vec::new(), json!({"feeder": true}), &[(40.0, [0.0; 3])]).unwrap().0.beside.is_none());
    }

    /// A block 120 x 40 x 40 with a neck in the middle of its top: the places nearest the middle, nine of them, are all
    /// beside the neck, and those at x 39.4 are free.
    #[test]
    fn a_free_place_is_found_beyond_those_beside_the_same_neck() {
        let cope = Mesh::merged(&[cuboid([-60.0, -20.0, 0.0], [60.0, 20.0, 40.0]), cuboid([-6.0, -6.0, 40.0], [6.0, 6.0, 70.0])]);
        let places: Vec<(f64, V3)> = (0..32).flat_map(|i| (0..10).map(move |k| (40.0, [3.75 * i as f64 - 58.125, 3.75 * k as f64 - 16.875, 20.0]))).collect();
        let (f, said) = alone(&cope, Vec::new(), json!({"feeder": true}), &places).unwrap();
        assert!(f.at[0].abs() == 39.375 && f.at[1].abs() == 1.875 && f.beside.is_none(), "{f:?}");
        assert!(!said.contains("GROWS TOGETHER"), "{said}");
        // Without the free ones it is cut.
        let near: Vec<(f64, V3)> = places.into_iter().filter(|p| p.1[0].abs() < 39.0).collect();
        assert!(alone(&cope, Vec::new(), json!({"feeder": true}), &near).unwrap().0.beside.is_some());
    }

    /// A shoulder that rises 1 mm in 10 toward a neck, and a ball of 60 mm: both feet are not level, and only on the
    /// shoulder does the feeder grow together with something.
    #[test]
    fn a_foot_that_is_not_level_gets_the_note_too_and_a_ball_does_not() {
        let mut block = cuboid([-40.0, -20.0, 0.0], [6.0, 20.0, 30.0]);
        block.points.iter_mut().filter(|p| p[2] > 0.0).for_each(|p| p[2] += 0.1 * p[0]);
        let places = [(30.0, [-18.0, 0.0, 0.0])];
        let (f, said) = alone(&Mesh::merged(&[block.clone(), cuboid([-6.0, -6.0, 29.0], [6.0, 6.0, 60.0])]), Vec::new(), json!({"feeder": true}), &places).unwrap();
        assert!(!f.level && f.beside.is_some_and(|p| p[0] >= -6.0) && said.contains("GROWS TOGETHER"), "{f:?} {said}");
        let (f, said) = alone(&block, Vec::new(), json!({"feeder": true}), &places).unwrap();
        assert!(!f.level && f.beside.is_none() && !said.contains("GROWS TOGETHER"), "{f:?}");

        // Half of it, as rings of 96 corners 3 degrees apart and its two poles.
        let at = |i: usize, k: usize| {
            let ((s, c), (u, v)) = ((TAU * k as f64 / 96.0).sin_cos(), (PI / 60.0 * i as f64).sin_cos());
            [30.0 * v * c, 30.0 * v * s, 30.0 * u]
        };
        let mut ball = Mesh { points: (0..30).flat_map(|i| (0..96).map(move |k| at(i, k))).collect(), triangles: Vec::new(), shift: [0.0; 3] };
        ball.points.extend([[0.0; 3], [0.0, 0.0, 30.0]]);
        for k in 0..96 {
            let j = (k + 1) % 96;
            ball.triangles.extend([[2880, j, k], [29 * 96 + k, 29 * 96 + j, 2881]]);
            for i in 0..29 {
                let (a, b) = (i * 96, (i + 1) * 96);
                ball.triangles.extend([[a + k, a + j, b + j], [a + k, b + j, b + k]]);
            }
        }
        for x in [0.0, 1.0, 3.3, 5.0, 7.0] {
            for wide in [0.0, 12.0] {
                let (f, _) = alone(&ball, Vec::new(), json!({"feeder": true, "feeder_diameter": wide}), &[(40.0, [x, 0.4, 0.0])]).unwrap();
                assert!(!f.level && f.beside.is_none(), "{x} {f:?}");
            }
        }
    }

    /// Half a round bar of 48 sides along Y at the parting, from `y` on.
    fn bar(r: f64, y: f64, long: f64) -> Mesh {
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        for y in [y, y + long] {
            m.points.extend((0..=48).map(|k| (PI * k as f64 / 48.0).sin_cos()).map(|(s, c)| [r * c, y, r * s]));
        }
        for k in 0..49 {
            let j = (k + 1) % 49;
            m.triangles.extend([[k, j, 49 + j], [k, 49 + j, 49 + k]]);
        }
        m.triangles.extend((1..48).flat_map(|k| [[0, k + 1, k], [49, 49 + k, 50 + k]]));
        m
    }

    /// A pipe that lies along Y with its core's prints, 14 mm high, at both ends, and beside it a wide pad that is `high`
    /// over the parting and goes on beside the prints, 1 mm from them.
    fn pad_and_prints(high: f64) -> (Mesh, Vec<Print>) {
        let prints = vec![Print { from: [0.0, -71.0], to: [0.0, -20.0], r: 14.0 }, Print { from: [0.0, 20.0], to: [0.0, 71.0], r: 14.0 }];
        (Mesh::merged(&[bar(20.0, -20.0, 40.0), bar(14.0, -71.0, 51.5), bar(14.0, 19.5, 51.5), cuboid([15.0, -60.0, 0.0], [100.0, 60.0, high])]), prints)
    }

    /// The notes' word for less sand than [`LEAST_SAND`].
    const THIN: &str = "MM OF SAND is between the feeder and a core print";

    fn beside_the_prints(high: f64, wide: f64, x: &[f64]) -> Result<(Foot, String), PluginError> {
        let (cope, prints) = pad_and_prints(high);
        let places: Vec<(f64, V3)> = x.iter().map(|&x| (40.0, [x, -35.0, 0.0])).collect();
        alone(&cope, prints, json!({"feeder": true, "feeder_diameter": wide}), &places)
    }

    /// The feeder is 40 mm across. Of two places that touch as much, the one at x 42 is nearer the pattern's middle, and
    /// has only 8 mm of sand to a print.
    #[test]
    fn of_places_as_good_a_feeder_takes_one_with_its_sand_to_a_core_print() {
        let (f, said) = beside_the_prints(1.0, 40.0, &[42.0, 60.0]).unwrap();
        assert!(f.at[0] == 60.0 && f.contact == 40.0 && f.thin.is_none() && !said.contains(THIN), "{f:?} {said}");
        // One that touches less is not as good, and the feeder stays.
        let f = beside_the_prints(1.0, 40.0, &[42.0, 85.0]).unwrap().0;
        assert!(f.at[0] == 42.0 && f.thin.is_some(), "{f:?}");
    }

    #[test]
    fn without_such_a_place_a_feeder_stays_and_the_notes_say_how_thin_the_sand_is() {
        let (f, said) = beside_the_prints(1.0, 40.0, &[42.0]).unwrap();
        let (sand, at) = f.thin.unwrap();
        // 42 - 20 to the feeder's side, and the print is 13.96 mm wide to that side, 1 mm over the parting.
        assert!(f.at[0] == 42.0 && (sand - (22.0 - 195f64.sqrt())).abs() < 0.01 && (at[1] + 35.0).abs() < 1.5 && f.beside.is_none(), "{f:?}");
        assert!(said.contains(&format!("ONLY ABOUT 8 {THIN} near (14, -35)")) && said.matches(THIN).count() == 1, "{said}");
    }

    /// Where a feeder would touch a print, a place that is less good is taken, and with none it is refused.
    #[test]
    fn a_feeder_that_would_touch_a_core_print_everywhere_is_refused() {
        let (field, why) = refused(beside_the_prints(1.0, 80.0, &[42.0]));
        assert!(field == "feeder" && why.contains("run into a core print") && why.contains("smaller Feeder diameter"), "{why}");
        let f = beside_the_prints(1.0, 80.0, &[42.0, 85.0]).unwrap().0;
        assert!(f.at[0] == 85.0 && f.contact < 40.0 && f.thin.is_none(), "{f:?}");
        // A smaller one, as the message says, stands there.
        assert_eq!(beside_the_prints(1.0, 40.0, &[42.0]).unwrap().0.at[0], 42.0);
    }

    /// The same pad 16 mm high, over the prints' 14: nothing of them is beside the feeder. Nor is a print behind a wall of
    /// the part.
    #[test]
    fn a_print_below_the_foot_or_behind_metal_changes_nothing() {
        let (f, said) = beside_the_prints(16.0, 40.0, &[42.0, 60.0]).unwrap();
        assert!(f.at[0] == 42.0 && f.thin.is_none() && !said.contains(THIN), "{f:?} {said}");
        let place = |wall: f64| {
            let print = Print { from: [0.0, 0.0], to: [0.0, 50.0], r: 14.0 };
            let half = Mesh::merged(&[bar(14.0, 0.0, 50.0), cuboid([16.0, -30.0, 0.0], [18.0, 80.0, wall]), cuboid([17.0, 0.0, 0.0], [60.0, 50.0, 5.0])]);
            alone(&half, vec![print], json!({"feeder": true, "feeder_diameter": 24}), &[(30.0, [32.0, 25.0, 0.0])]).unwrap().0
        };
        assert!(place(5.0).thin.is_some_and(|t| t.0 > 5.0 && t.0 < 7.5));
        assert!(place(20.0).thin.is_none());
    }

    /// A block 30 x 24 x 30 with a bore of 14 mm and its prints, split at the bore: 7.8 mm of metal over the bore, and the
    /// prints are 7.6 mm under the foot. The feeder reaches out over them, and stands where it did before (#126).
    #[test]
    fn a_small_bored_block_gets_its_feeder_where_it_did() {
        let prints = vec![Print { from: [15.0, -51.0], to: [15.0, 0.0], r: 7.2 }, Print { from: [15.0, 24.0], to: [15.0, 75.0], r: 7.2 }];
        let half = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [30.0, 24.0, 15.0]), cuboid([7.8, -51.0, 0.0], [22.2, 0.5, 7.2]), cuboid([7.8, 23.5, 0.0], [22.2, 75.0, 7.2])]);
        for wide in [20.0, 30.0, 45.0] {
            let (f, said) = alone(&half, prints.clone(), json!({"feeder": true, "feeder_diameter": wide}), &[(11.0, [5.0, 12.0, 0.0]), (11.0, [15.0, 12.0, 11.0])]).unwrap();
            assert!(f.at == [15.0, 12.0, 15.0] && f.beside.is_none() && f.thin.is_none() && !said.contains(THIN), "{f:?} {said}");
        }
    }

    #[test]
    fn the_sand_between_a_feeder_and_a_print_is_measured_in_space() {
        let print = Print { from: [0.0, 0.0], to: [0.0, 50.0], r: 5.0 };
        let half = cuboid([-5.0, 0.0, -1.0], [5.0, 50.0, -0.5]);
        let bounds = Bounds { min: [-5.0, 0.0, 0.0], max: [5.0, 50.0, 5.0] };
        let p = Pattern { drag: None, cope: Some(&half), bounds, part: bounds, prints: vec![print], parting: 0.0 };
        let columns = [None, Some(Columns::new(&half))];
        let sand = |at: V3, contact: f64, diameter: f64| {
            let f = Foot { at, above: at[2], low: at[2], level: true, contact, diameter, thick: 20.0, peg: false, on_cope: true, beside: None, thin: None };
            p.sand(&columns, &f, 100.0, 0.0).0
        };
        // Beside it at the parting, past its end, and beside what of it is higher than 3 mm: 4 mm to each side.
        assert!((sand([22.0, 25.0, 0.0], 20.0, 20.0) - 7.0).abs() < 1e-9);
        assert!((sand([0.0, 68.0, 0.0], 20.0, 20.0) - 8.0).abs() < 1e-9);
        assert!((sand([22.0, 25.0, 3.0], 20.0, 20.0) - 8.0).abs() < 1e-9);
        // With the slope from 5 to 15 mm over its top edge: the line from (15, 1) to (5, 11), and the print's round top.
        let slope = sand([20.0, 25.0, 0.0], 10.0, 30.0);
        assert!((slope - (16.0 / 2f64.sqrt() - 5.0)).abs() < 0.02, "{slope}");
        // On it, and over it.
        assert_eq!(sand([0.0, 25.0, 0.0], 10.0, 10.0), 0.0);
        assert_eq!(sand([0.0, 25.0, 6.0], 10.0, 10.0), f64::INFINITY);
    }

    /// A tall wall between two low steps, a gate as wide as the wall, and a feeder on the step beside it.
    #[test]
    fn a_feeder_on_a_low_step_goes_over_a_gate_beside_it() {
        let cope = Mesh::merged(&[cuboid([0.0; 3], [100.0, 60.0, 10.0]), cuboid([30.0, 0.0, 0.0], [70.0, 60.0, 30.0])]);
        let bounds = Bounds { min: [0.0; 3], max: [100.0, 60.0, 30.0] };
        let pattern = Pattern { drag: None, cope: Some(&cope), bounds, part: bounds, prints: Vec::new(), parting: 0.0 };
        let gates = |thick: f64, y: f64| {
            let o = read(json!({"runner": true, "feeder": true, "feeder_diameter": 60, "gate_width": 38, "gate_thickness": thick})).unwrap();
            let l = pattern.layout(&o, 88.9, DRAFT, &[(20.0, [85.0, y, 5.0])], &[]).unwrap();
            let f = l.foot.unwrap();
            assert!(f.on_cope && f.at[2] == 10.0, "{f:?}");
            l.gates_in_feeder(&o, &f, 88.9)
        };
        assert_eq!(gates(20.0, 15.0), [0]);
        // One lower than the step is under it, and one far off is clear.
        assert!(gates(6.0, 15.0).is_empty() && gates(20.0, 40.0).is_empty());
    }

    #[test]
    fn what_has_no_room_under_the_copes_top_is_refused() {
        let halves = plate();
        let bounds = on(&halves).bounds;
        let check = |p: Value, top: f64| { let o = read(p).unwrap(); on(&halves).layout(&o, 88.9, DRAFT, &BOSS, &[]).unwrap().check(&o, &bounds, 0.0, top) };
        assert!(check(json!({"sprue": true, "runner": true}), 88.9).is_ok());
        let (field, why) = refused(check(json!({"sprue": true, "runner": true}), 40.0));
        assert!(field == "basin_depth" && why.contains("at most 27.5 mm deep"), "{why}");
        assert!(check(json!({"sprue": true, "runner": true, "basin_depth": 27.5}), 40.0).is_ok());
        assert_eq!(refused(check(json!({"feeder": true}), 35.0)).0, "feeder_diameter");
        assert!(check(json!({"feeder": true}), 88.9).is_ok());
    }

    /// A block 80 x 50, 30 high in each half, with prints 51 mm long for a bore of 30 mm along Y through its middle.
    /// The core closes a gate at a print, and a print is no place to spread gates over.
    #[test]
    fn a_gate_keeps_clear_of_the_core_prints() {
        let half = |z: [f64; 2]| {
            let prints = [[-51.0, 0.5], [49.5, 101.0]].map(|y| cuboid([25.0, y[0], z[0] / 2.0], [55.0, y[1], z[1] / 2.0]));
            Mesh::merged(&[cuboid([0.0, 0.0, z[0]], [80.0, 50.0, z[1]]), prints[0].clone(), prints[1].clone()])
        };
        let halves = [half([-30.0, 0.0]), half([0.0, 30.0])];
        let across = |x: f64, r: f64| vec![Print { from: [x, -51.0], to: [x, 0.0], r }, Print { from: [x, 50.0], to: [x, 101.0], r }];
        let pattern = |prints: Vec<Print>| Pattern {
            drag: Some(&halves[0]),
            cope: Some(&halves[1]),
            bounds: Bounds { min: [0.0, -51.0, -30.0], max: [80.0, 101.0, 30.0] },
            part: Bounds { min: [0.0, 0.0, -30.0], max: [80.0, 50.0, 30.0] },
            prints,
            parting: 0.0,
        };
        let lay = |p: Value, prints: Vec<Print>| pattern(prints).layout(&read(p).unwrap(), 88.9, DRAFT, &[], &[]);
        for side in ["front", "back"] {
            let (field, why) = refused(lay(json!({"runner": true, "gate_side": side}), across(40.0, 15.0)));
            assert!(field == "gate_side" && why.ends_with("choose Left (-X) or Right (+X)"), "{why}");
        }
        for side in ["left", "right"] {
            for gates in [1, 2] {
                let l = lay(json!({"runner": true, "gate_side": side, "gates": gates, "gate_width": 12}), across(40.0, 15.0)).unwrap();
                assert!(l.gates.len() == gates && l.gates.iter().all(|g| g.min[1] > 0.0 && g.max[1] < 50.0), "{:?}", l.gates);
            }
        }
        // A gate from 34 to 46, with 9 mm of sand to a print beside it.
        assert!(lay(json!({"runner": true, "gate_width": 12}), across(60.0, 5.0)).is_err());
        assert_eq!(Print { from: [0.0, 0.0], to: [0.0, 10.0], r: 5.0 }.apart(&Rect { min: [9.0, 2.0], max: [12.0, 4.0] }), 4.0);
        // A gate wider than the other sides leaves none.
        let why = refused(lay(json!({"runner": true, "gate_width": 70}), across(40.0, 15.0))).1;
        assert!(why.contains("No other side"), "{why}");
    }

    /// An L from above, a box 80 x 60 less its corner from x 31 and up to y 39, 15 mm high in each half, and the same
    /// as a U with a second leg from x 62. The gate is 25.3 mm wide with its middle at x 40.
    #[test]
    fn a_gate_that_fills_a_recess_beside_a_wall_is_named_with_the_sides_that_are_clean() {
        let half = |z: [f64; 2], u: bool| {
            let mut all = vec![cuboid([0.0, 39.0, z[0]], [80.0, 60.0, z[1]]), cuboid([0.0, 0.0, z[0]], [31.0, 39.0, z[1]])];
            if u {
                all.push(cuboid([62.0, 0.0, z[0]], [80.0, 39.0, z[1]]));
            }
            Mesh::merged(&all)
        };
        let bounds = Bounds { min: [0.0, 0.0, -15.0], max: [80.0, 60.0, 15.0] };
        let lay = |u: bool, cope: bool, p: Value| {
            let halves = [half([-15.0, 0.0], u), half([0.0, 15.0], u)];
            let pattern = Pattern { drag: Some(&halves[0]), cope: cope.then_some(&halves[1]), bounds, part: bounds, prints: Vec::new(), parting: 0.0 };
            let o = read(p).unwrap();
            let l = pattern.layout(&o, 88.9, DRAFT, &[], &[]).unwrap();
            (l.notes(&o, 88.9).join("\n"), l)
        };
        for cope in [true, false] {
            let (said, l) = lay(false, cope, json!({"runner": true}));
            let (gate, q) = (l.gates[0], l.recesses[0]);
            // From the leg's side at x 31 to the gate's edge, 39 mm deep and 6 high.
            let by_hand = (gate.max[0] - 31.0) * 39.0 * 6.0;
            assert!((q.deep - 39.0).abs() < 1e-6 && (q.volume - by_hand).abs() < 39.0 * 6.0, "{q:?} {by_hand}");
            assert!(q.at[0] > 31.0 && q.at[0] < gate.max[0] && (q.at[1] - 19.5).abs() < 1e-6, "{q:?}");
            assert!(said.contains("ONLY PARTLY IN FRONT") && said.contains("39 mm") && said.contains("choose Back (+Y) or Left (-X)"), "{said}");
            assert_eq!(lay(false, cope, json!({"runner": true, "gate_side": "right"})).1.recesses.len(), 1);
            for side in ["back", "left"] {
                assert!(!lay(false, cope, json!({"runner": true, "gate_side": side})).0.contains("PARTLY"), "{side}");
            }
            // All of it is in front of the wall behind.
            assert!(lay(false, cope, json!({"runner": true, "gate_width": 17})).1.recesses.is_empty());
            // Two gates along both legs, with their middles at 20 and 60.
            assert_eq!(lay(true, cope, json!({"runner": true, "gates": 2, "gate_width": 24})).1.recesses.len(), 2);
        }
    }

    /// Flat and round walls only bend away; a step, a notch and a boss in front of a wall do not.
    #[test]
    fn a_round_side_is_no_recess() {
        let wall = |f: &dyn Fn(f64) -> f64| (0..=24).map(|i| i as f64 - 12.0).map(|u| (u, 1.0, f(u))).collect::<Vec<_>>();
        for away in [&(|_| 3.0) as &dyn Fn(f64) -> f64, &|u| 0.4 * u, &|u| 15.0 - (225.0 - u * u).sqrt()] {
            assert!(curves_away(&wall(away)));
        }
        for recess in [&(|u| if u < 0.0 { 0.0 } else { 20.0 }) as &dyn Fn(f64) -> f64, &|u| 12.0 - u.abs(), &|u| if u.abs() < 5.0 { 0.0 } else { 20.0 }] {
            assert!(!curves_away(&wall(recess)));
        }
    }

    /// 10 mm of sand is the least between the sprue and a pattern that reaches up beside it.
    #[test]
    fn a_wide_sprue_keeps_its_sand_to_a_tall_pattern() {
        let tall = [cuboid([0.0, 0.0, -1.0], [60.0, 60.0, 0.0]), cuboid([0.0; 3], [60.0; 3])];
        let bounds = Bounds { min: [0.0, 0.0, -1.0], max: [60.0; 3] };
        let pattern = Pattern { drag: Some(&tall[0]), cope: Some(&tall[1]), bounds, part: bounds, prints: Vec::new(), parting: 0.0 };
        let check = |p: Value| {
            let o = read(p).unwrap();
            pattern.layout(&o, 88.9, DRAFT, &[], &[]).unwrap().check(&o, &bounds, 0.0, 88.9)
        };
        let with = |length: f64| json!({"sprue": true, "basin": false, "runner": true, "sprue_top": 40, "gate_length": length});
        let (field, why) = refused(check(with(10.0)));
        assert_eq!(field, "gate_length");
        let least: f64 = why.split("use at least ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!(check(with(least)).is_ok() && check(with(least - 0.2)).is_err(), "{why}");
        // Without a runner it moves away by itself.
        assert!(check(json!({"sprue": true, "basin": false, "sprue_top": 40, "gate_length": 10})).is_ok());
        assert!(check(json!({"sprue": true, "basin": false, "runner": true})).is_ok());
    }

    /// Each number says where it comes from, and nothing promises a casting or a temperature.
    #[test]
    fn the_notes_name_the_source_of_each_number() {
        let halves = plate();
        let o = read(all()).unwrap();
        let l = on(&halves).layout(&o, 88.9, DRAFT, &BOSS, &[]).unwrap();
        let s = l.notes(&o, 100.0).join("\n");
        for word in ["one founder's practice", "no second source", "our choice", "page 96", "page 101", "nobody has cast", "TOUCHES LESS", "small aluminum parts in green sand only"] {
            assert!(s.contains(word), "{word}: {s}");
        }
        assert!(!s.contains("°"));
        // 45 mm across asks for 67.5 mm of height, and its foot is 30 mm over the parting.
        assert!(!s.contains("LOWER THAN THAT"));
        assert!(l.notes(&o, 97.0).join("\n").contains("LOWER THAN THAT, which asks for 67.5 mm"));
    }
}
