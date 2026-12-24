//! The holder for inserts (#43): two plates made once in aluminum or steel, each with a pocket
//! the core or cavity insert drops into, so only the inserts (3D-printed, say) change from part to
//! part. An option of the injection mold, with a press frame (which sets the inserts' size).
//!
//! The A plate holds the cavity insert, the B plate the core insert; their faces stop `proud`
//! short of the parting, so the press clamps on the inserts and not on the plates. Each pocket has
//! a round relief at its corners, so a square insert seats in a pocket milled with a round cutter.
//! Each insert is held by two screws from the back of its plate. Guide pins join the plates, one
//! off the pattern so they close one way only; pry slots at the parting let them be parted. The
//! sprue, the press's seats, the bolts, the ejector pins and the cooling lines go on through the
//! plates.
//!
//! [`plan`] works from numbers alone (tested natively); [`make`] cuts it.

use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::plan::{Bounds, Frame, MIN_MATERIAL};
use serde_json::{Value, json};

/// The holder's sizes, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The plates across (u, v); 0: the inserts and `wall` round them.
    pub length: f64,
    pub width: f64,
    /// Metal round the pocket when the size is worked out.
    pub wall: f64,
    /// Metal behind each insert.
    pub back: f64,
    /// How far the inserts stand out of the plates at the parting.
    pub proud: f64,
    /// The radius of the cutter the pockets are milled with (their corner reliefs).
    pub relief: f64,
    pub guide: f64,
    /// The screws' clearance hole; 0: none.
    pub screw: f64,
    /// Room round each insert in its pocket (a 3D-printed insert's tolerance, say).
    pub clearance: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub a: Bounds,
    pub b: Bounds,
    /// The pockets: the inserts' box grown by the clearance, each to its plate's parting face.
    pub pocket_a: Bounds,
    pub pocket_b: Bounds,
    pub reliefs: Vec<(f64, f64)>,
    /// Through both plates; the last is off the pattern.
    pub guides: Vec<(f64, f64)>,
    /// Pry slots at the parting, one each end along u.
    pub pry: Vec<Bounds>,
}

/// The metal left under a screw head, between its counterbore and the insert: the shoulder the
/// head bears on, so the screw pulls the insert into its pocket. MoldCraft's least metal round any
/// hole (`plan::MIN_MATERIAL`, as in the wall check).
pub const SHOULDER: f64 = MIN_MATERIAL;

/// A screw's counterbore in the back of a plate, for a clearance hole of `d`: (diameter, depth).
pub fn counterbore(d: f64) -> (f64, f64) {
    ((1.65 * d * 10.0).round() / 10.0, ((d + 0.5) * 10.0).round() / 10.0)
}

/// How deep a screw's tapping hole goes into its insert.
pub fn tap_depth(d: f64) -> f64 {
    1.5 * d
}

/// The two plates round the inserts' block `blk`, meeting at `level`. Refused: the field to
/// change and why.
/// The holder's sizes to fit a press (#43): its length and width the largest mold the press takes
/// across its clamp (a platen press's mold size; a vise press's largest mold, the side along the
/// clamp the one the holder's plates stack up along, chosen for the largest footprint). The other
/// sizes are `s`'s. Refused, with the field to point at: a press whose largest mold is not known,
/// one too short along the clamp for the plates, or too small for the inserts and guide pins.
pub fn fit_press(blk: &Bounds, level: f64, s: &Sizes, press: &crate::press::Press) -> Result<Sizes, (&'static str, String)> {
    let worked_out = plan(blk, level, &Sizes { length: 0.0, width: 0.0, ..*s })?;
    let stack = worked_out.a.max[2].max(worked_out.b.max[2]) - worked_out.a.min[2].min(worked_out.b.min[2]);
    let name = press.name;
    let (big, small) = if let Some([x, y]) = press.plan {
        (x.max(y), x.min(y))
    } else if let Some(sides) = press.largest {
        // Each side in turn along the clamp, if the plates fit along it: the largest footprint.
        let best = (0..3)
            .filter(|&k| sides[k] + crate::press::TOL >= stack)
            .map(|k| {
                let (p, q) = (sides[(k + 1) % 3], sides[(k + 2) % 3]);
                (p.max(q), p.min(q))
            })
            .max_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
        match best {
            Some(f) => f,
            None => {
                return Err((
                    "holder_size",
                    format!(
                        "the holder's plates stack {} mm along the clamp, and the largest mold the {name} takes is {} x {} x {} mm: make the holder's back or the inserts thinner, or give the holder's size",
                        round(stack),
                        round(sides[0]),
                        round(sides[1]),
                        round(sides[2])
                    ),
                ));
            }
        }
    } else {
        return Err(("holder_size", format!("the largest mold the {name} takes is not known: give the holder's length and width instead")));
    };
    // The longer side along the inserts' longer side.
    let (length, width) = if blk.size(0) >= blk.size(1) { (big, small) } else { (small, big) };
    let fitted = Sizes { length, width, ..*s };
    plan(blk, level, &fitted).map_err(|(field, e)| {
        (if field == "holder_length" { "holder_size" } else { field }, format!("{e}; the {name} takes a holder of {} x {} mm at most", round(length), round(width)))
    })?;
    Ok(fitted)
}

pub fn plan(blk: &Bounds, level: f64, s: &Sizes) -> Result<Plan, (&'static str, String)> {
    let need = 2.0 * (s.guide + 6.0);
    let (bu, bv) = (blk.size(0) + 2.0 * s.clearance, blk.size(1) + 2.0 * s.clearance);
    let length = if s.length > 0.0 { s.length } else { bu + 2.0 * s.wall };
    let width = if s.width > 0.0 { s.width } else { bv + 2.0 * s.wall };
    // The smallest holder from (l, w) up, in 0.5 mm steps, whose guide pins keep clear of the reliefs.
    let clear_from = |l: f64, w: f64| (0..=400).map(|k| 0.5 * k as f64).map(|grow| (l + 2.0 * grow, w + 2.0 * grow)).find(|&(l, w)| guide_metal(&layout(blk, level, s, l, w), s) + 1e-9 >= MIN_MATERIAL);
    if length < bu + need || width < bv + need {
        // Big enough for the pins' own room, and clear of the reliefs too, so the size named works.
        let (l, w) = clear_from(length.max((bu + need).ceil()), width.max((bv + need).ceil())).unwrap_or(((bu + need).ceil(), (bv + need).ceil()));
        return Err((
            "holder_length",
            format!(
                "the holder must be at least {} x {} mm round inserts of {} x {} mm, for its guide pins",
                up(l),
                up(w),
                round(blk.size(0)),
                round(blk.size(1))
            ),
        ));
    }
    if s.back < 3.0 {
        return Err(("holder_back", "the holder needs at least 3 mm of metal behind each insert".into()));
    }
    let p = layout(blk, level, s, length, width);
    let metal = guide_metal(&p, s);
    if metal + 1e-9 < MIN_MATERIAL {
        // The smallest holder whose guide pins keep clear of the reliefs, in 0.5 mm steps.
        let fits = clear_from(length, width);
        let fix = match fits {
            Some((l, _)) if s.length <= 0.0 && s.width <= 0.0 => format!("make the holder's wall at least {} mm", up(s.wall + (l - length) / 2.0)),
            Some((l, w)) => format!("make the holder at least {} x {} mm", up(l), up(w)),
            None => "make the holder bigger".into(),
        };
        let near = if metal > 0.0 { format!("come within {} mm of", round(metal)) } else { "break into".into() };
        return Err((
            if s.length <= 0.0 && s.width <= 0.0 { "holder_wall" } else { "holder_length" },
            format!("the guide pins {near} the pocket's corner reliefs, and need {MIN_MATERIAL} mm of metal between: {fix}, or the reliefs or the pins smaller"),
        ));
    }
    Ok(p)
}

/// What the screws' counterbores need of the back of the plates: room for the screw head and a
/// [`SHOULDER`] under it. Only where screws are placed (`placed`): with none, no counterbore is cut.
pub fn check_back(s: &Sizes, placed: bool) -> Result<(), String> {
    if s.screw <= 0.0 || !placed {
        return Ok(());
    }
    let (head, deep) = counterbore(s.screw);
    let at_least = up(deep + SHOULDER);
    if s.back + 1e-9 < at_least {
        return Err(format!(
            "a {} mm back is too thin for the {} mm screws: their heads sit in a {head} mm counterbore {deep} mm deep, and need a {SHOULDER} mm shoulder under them to bear on, or they press on the insert and do not hold it; make the back at least {at_least} mm, or the screws smaller",
            round(s.back),
            round(s.screw)
        ));
    }
    Ok(())
}

/// The least metal between a guide pin's hole and a pocket corner's relief.
fn guide_metal(p: &Plan, s: &Sizes) -> f64 {
    if s.relief <= 0.0 {
        return f64::INFINITY;
    }
    let gap = |(u, v): (f64, f64), (x, y): (f64, f64)| ((u - x).powi(2) + (v - y).powi(2)).sqrt() - s.guide / 2.0 - s.relief;
    p.guides.iter().flat_map(|&g| p.reliefs.iter().map(move |&r| gap(g, r))).fold(f64::INFINITY, f64::min)
}

/// What the screws' tapping holes need of the inserts: each goes [`tap_depth`] into its insert from
/// the back and must stop [`SHOULDER`] short of the parting face, measured at the screw (`parting`
/// gives the parting height there: a surface that follows the part is not level). `at` holds the
/// cavity's screws, then the core's. Refused with the injection mold's `wall` that gives the
/// thinnest place that much (the press frame fixes the inserts across, so a thicker wall only
/// makes them taller, and the screws stay where they are).
pub fn check_taps(blk: &Bounds, at: &[Vec<(f64, f64)>; 2], parting: &dyn Fn(f64, f64) -> f64, s: &Sizes, wall: f64) -> Result<(), String> {
    if s.screw <= 0.0 {
        return Ok(());
    }
    // Round the tapping hole's edge as well as at its middle: the surface may slope.
    let r = 0.4 * s.screw;
    let round_hole = |(u, v): (f64, f64)| (0..=8).map(move |k| if k == 0 { (u, v) } else { let a = k as f64 * std::f64::consts::FRAC_PI_4; (u + r * a.cos(), v + r * a.sin()) });
    let high = |p: (f64, f64)| round_hole(p).map(|(u, v)| parting(u, v)).fold(f64::NEG_INFINITY, f64::max);
    let low = |p: (f64, f64)| round_hole(p).map(|(u, v)| parting(u, v)).fold(f64::INFINITY, f64::min);
    let cavity = at[0].iter().map(|&p| ("cavity", blk.max[2] - high(p)));
    let core = at[1].iter().map(|&p| ("core", low(p) - blk.min[2]));
    let Some((which, thick)) = cavity.chain(core).min_by(|a, b| a.1.total_cmp(&b.1)) else {
        return Ok(());
    };
    let tap = tap_depth(s.screw);
    let need = tap + SHOULDER;
    if thick + 1e-9 < need {
        return Err(format!(
            "the {which} insert is {} mm thick behind the holder's screws: their tapping holes go {} mm into it and need {SHOULDER} mm of metal beyond, or they open in the parting face; make the wall at least {} mm, or the screws smaller",
            round(thick),
            round(tap),
            up(wall + need - thick)
        ));
    }
    Ok(())
}

fn layout(blk: &Bounds, level: f64, s: &Sizes, length: f64, width: f64) -> Plan {
    let (bu, bv) = (blk.size(0) + 2.0 * s.clearance, blk.size(1) + 2.0 * s.clearance);
    let (mu, mv) = (blk.mid(0), blk.mid(1));
    let (u0, u1, v0, v1) = (mu - length / 2.0, mu + length / 2.0, mv - width / 2.0, mv + width / 2.0);
    let b = |min: [f64; 3], max: [f64; 3]| Bounds { min, max };
    let c = s.clearance;
    let a = b([u0, v0, level + s.proud], [u1, v1, blk.max[2] + s.back]);
    let bp = b([u0, v0, blk.min[2] - s.back], [u1, v1, level - s.proud]);
    let pocket_a = b([blk.min[0] - c, blk.min[1] - c, level - 1.0], [blk.max[0] + c, blk.max[1] + c, blk.max[2]]);
    let pocket_b = b([blk.min[0] - c, blk.min[1] - c, blk.min[2]], [blk.max[0] + c, blk.max[1] + c, level + 1.0]);
    let p = pocket_a;
    let reliefs = vec![(p.min[0], p.min[1]), (p.max[0], p.min[1]), (p.max[0], p.max[1]), (p.min[0], p.max[1])];
    // The guide pins in the corners, halfway between the pocket and the plate's edge.
    let gu = ((length - bu) / 4.0).max(s.guide / 2.0 + 3.0);
    let gv = ((width - bv) / 4.0).max(s.guide / 2.0 + 3.0);
    let shift = (s.guide / 2.0 + 2.0).min(4.0).max(2.0);
    let guides = vec![(u0 + gu, v0 + gv), (u1 - gu, v0 + gv), (u1 - gu, v1 - gv), (u0 + gu + shift, v1 - gv)];
    // Pry slots: 12 mm wide, 3 mm in, 1.5 mm into each plate at the parting, mid each end.
    let (half, deep, high) = (6.0, 3.0, 1.5);
    let w0 = level - s.proud - high;
    let w1 = level + s.proud + high;
    let pry = vec![b([u0 - 1.0, mv - half, w0], [u0 + deep, mv + half, w1]), b([u1 - deep, mv - half, w0], [u1 + 1.0, mv + half, w1])];
    Plan { a, b: bp, pocket_a, pocket_b, reliefs, guides, pry }
}

/// Where an insert's two screws go, from the back of its plate: one each side along v, else
/// each end along u, in from the insert's edge, clear of the part's region `keep_out` (with the
/// feed) and of the holes `avoid` ((u, v), diameter). None for a side with no room.
pub fn screws(blk: &Bounds, keep_out: &Bounds, d: f64, avoid: &[((f64, f64), f64)]) -> Vec<(f64, f64)> {
    let head = 1.65 * d;
    let clear = |(u, v): (f64, f64)| {
        let inside = u - head / 2.0 > blk.min[0] && u + head / 2.0 < blk.max[0] && v - head / 2.0 > blk.min[1] && v + head / 2.0 < blk.max[1];
        let g = keep_out.grown(d / 2.0 + 1.0);
        let off_part = !((g.min[0]..=g.max[0]).contains(&u) && (g.min[1]..=g.max[1]).contains(&v));
        inside && off_part && avoid.iter().all(|&((x, y), hole)| ((u - x).powi(2) + (v - y).powi(2)).sqrt() > (hole + head) / 2.0 + 1.0)
    };
    let (mu, mv) = (blk.mid(0), blk.mid(1));
    let (hu, hv) = (blk.size(0) / 2.0, blk.size(1) / 2.0);
    let along = |m: f64, h: f64| [0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75].map(|t| m + t * h);
    // In from each side: halfway between the insert's edge and the part, at least the head.
    let inset_v = [((keep_out.min[1] - blk.min[1]) / 2.0).max(head / 2.0 + 1.0), ((blk.max[1] - keep_out.max[1]) / 2.0).max(head / 2.0 + 1.0)];
    let inset_u = [((keep_out.min[0] - blk.min[0]) / 2.0).max(head / 2.0 + 1.0), ((blk.max[0] - keep_out.max[0]) / 2.0).max(head / 2.0 + 1.0)];
    let pick = |spots: Vec<(f64, f64)>| spots.into_iter().find(|&p| clear(p));
    let by_v = [pick(along(mu, hu).iter().map(|&u| (u, blk.min[1] + inset_v[0])).collect()), pick(along(mu, hu).iter().map(|&u| (u, blk.max[1] - inset_v[1])).collect())];
    if let [Some(a), Some(b)] = by_v {
        return vec![a, b];
    }
    let by_u = [pick(along(mv, hv).iter().map(|&v| (blk.min[0] + inset_u[0], v)).collect()), pick(along(mv, hv).iter().map(|&v| (blk.max[0] - inset_u[1], v)).collect())];
    match by_u {
        [Some(a), Some(b)] => vec![a, b],
        _ => by_v.into_iter().chain(by_u).flatten().take(2).collect(),
    }
}

fn round(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// `x` rounded up to 0.001 mm: a least value named in a refusal must itself be enough.
fn up(x: f64) -> f64 {
    (x * 1000.0 - 1e-6).ceil() / 1000.0
}

/// Where each insert's screws go (the cavity's, then the core's), clear of what goes through its
/// plate; none without screws.
fn screw_places(blk: &Bounds, s: &Sizes, t: &Through, guides: &[(f64, f64)]) -> [Vec<(f64, f64)>; 2] {
    if s.screw <= 0.0 {
        return [Vec::new(), Vec::new()];
    }
    let mut common: Vec<((f64, f64), f64)> = t.bolts.iter().map(|&x| (x, t.bolt_d)).collect();
    common.extend(guides.iter().map(|&x| (x, s.guide)));
    [0, 1].map(|k| {
        let mut avoid = common.clone();
        if k == 0 {
            avoid.push((t.sprue, t.seats.iter().map(|x| x.0).fold(t.sprue_d, f64::max)));
        } else {
            avoid.extend(t.pins.iter().map(|&x| (x, t.pin_d)));
        }
        screws(blk, &t.keep_out, s.screw, &avoid)
    })
}

/// What goes on through the plates.
pub struct Through<'a> {
    pub sprue: (f64, f64),
    pub sprue_d: f64,
    /// The press's seats on the A plate's top: (diameter, depth).
    pub seats: &'a [(f64, f64)],
    pub bolts: &'a [(f64, f64)],
    pub bolt_d: f64,
    pub pins: &'a [(f64, f64)],
    pub pin_d: f64,
    /// Cooling lines: (v, w, diameter), along u.
    pub cooling: &'a [(f64, f64, f64)],
    /// The part and its feed, which the screws keep clear of.
    pub keep_out: Bounds,
    /// The parting height at (u, v), and the injection mold's wall (for what a refusal asks).
    pub parting: &'a dyn Fn(f64, f64) -> f64,
    pub wall: f64,
}

/// Host calls [`make`] makes at most, beside the pins, bolts and cooling lines it carries on.
pub const CALLS: usize = 34;

/// The plates, cut: (A plate, B plate) names and the reply's `holder`.
pub fn make(f: Frame, blk: &Bounds, level: f64, s: &Sizes, t: &Through, cavity: &str, core: &str, notes: &mut Vec<String>) -> Result<(String, String, Value), PluginError> {
    let p = plan(blk, level, s).map_err(|(field, e)| crate::invalid(field, e))?;
    // Where the screws go, and whether their tapping holes fit, before anything is made.
    let screw_at = screw_places(blk, s, t, &p.guides);
    check_back(s, screw_at.iter().any(|v| !v.is_empty())).map_err(|e| crate::invalid("holder_back", e))?;
    check_taps(blk, &screw_at, t.parting, s, t.wall).map_err(|e| crate::invalid("wall", e))?;
    let box_of = |b: &Bounds| {
        let (c0, c1) = (f.world(b.min[0], b.min[1], b.min[2]), f.world(b.max[0], b.max[1], b.max[2]));
        ([0, 1, 2].map(|i| c0[i].min(c1[i])), [0, 1, 2].map(|i| c0[i].max(c1[i])))
    };
    let (amin, amax) = box_of(&p.a);
    let a = host::block(amin, amax, "Holder A plate")?;
    let (bmin, bmax) = box_of(&p.b);
    let b = host::block(bmin, bmax, "Holder B plate")?;
    for (plate, pocket) in [(&a, &p.pocket_a), (&b, &p.pocket_b)] {
        let (min, max) = box_of(pocket);
        let cutter = host::block(min, max, "Holder pocket")?;
        host::cut(plate, &[&cutter])?;
    }
    let cyl = |d: f64, (u, v): (f64, f64), w0: f64, w1: f64, targets: Vec<&str>| {
        run("solid.cylinder", json!({"diameter": d, "height": w1 - w0, "base": f.world(u, v, w0), "axis": f.axis_name(), "operation": "cut", "targets": targets}))
    };
    let (bottom, top) = (p.b.min[2], p.a.max[2]);
    if s.relief > 0.0 {
        for &at in &p.reliefs {
            cyl(2.0 * s.relief, at, p.pocket_b.min[2], p.pocket_a.max[2], vec![&a, &b])?;
        }
    }
    for &at in &p.guides {
        cyl(s.guide, at, bottom - 1.0, top + 1.0, vec![&a, &b])?;
    }
    for pry in &p.pry {
        let (min, max) = box_of(pry);
        let cutter = host::block(min, max, "Holder pry slot")?;
        host::cut(&a, &[&cutter])?;
        let (min, max) = box_of(pry);
        let cutter = host::block(min, max, "Holder pry slot")?;
        host::cut(&b, &[&cutter])?;
    }
    // On through the plates: the sprue and the press's seats in the A plate; bolts through both;
    // ejector pins through the B plate; cooling lines through the side walls.
    cyl(t.sprue_d, t.sprue, blk.max[2] - 1.0, top + 1.0, vec![&a])?;
    for &(d, depth) in t.seats {
        if depth >= s.back {
            return Err(crate::invalid("holder_back", format!("the press's seat is {depth} mm deep: give the holder more than that behind the insert")));
        }
        cyl(d, t.sprue, top - depth, top + 1.0, vec![&a])?;
    }
    for &at in t.bolts {
        cyl(t.bolt_d, at, bottom - 1.0, top + 1.0, vec![&a, &b])?;
    }
    for &at in t.pins {
        cyl(t.pin_d, at, bottom - 1.0, blk.min[2] + 1.0, vec![&b])?;
    }
    for &(v, w, d) in t.cooling {
        let plate = if w > level { &a } else { &b };
        run("solid.cylinder", json!({
            "diameter": d, "height": p.a.size(0) + 2.0, "base": f.world(p.a.min[0] - 1.0, v, w), "axis": f.u_axis(), "operation": "cut", "targets": [plate]
        }))?;
    }
    // Two screws an insert, from the back of its plate: a clearance hole and counterbore in the
    // plate, a tapping hole 1.5 diameters into the insert.
    if s.screw > 0.0 {
        let d = s.screw;
        let (head, deep) = counterbore(d);
        for (k, (plate, insert)) in [(&a, cavity), (&b, core)].into_iter().enumerate() {
            let at = &screw_at[k];
            for &(u, v) in at {
                let (face, into) = if k == 0 { (top, blk.max[2]) } else { (bottom, blk.min[2]) };
                let sign = if k == 0 { -1.0 } else { 1.0 };
                let (w0, w1) = (face.min(into), face.max(into));
                cyl(d, (u, v), w0 - 1.0, w1 + 0.5, vec![plate])?;
                let (c0, c1) = if k == 0 { (face - deep, face + 1.0) } else { (face - 1.0, face + deep) };
                cyl(head, (u, v), c0, c1, vec![plate])?;
                let tip = into + sign * tap_depth(d);
                let start = into - sign * 0.5;
                cyl(0.8 * d, (u, v), start.min(tip), start.max(tip), vec![insert])?;
                // Cooling lines the tapping hole would reach.
                if t.cooling.iter().any(|&(lv, lw, ld)| (lv - v).abs() < (ld + 0.8 * d) / 2.0 + 1.0 && (lw - (into + tip) / 2.0).abs() < 0.75 * d + ld / 2.0) {
                    notes.push(format!("a holder screw at ({}, {}) may break into a cooling line: check before tapping", round(u), round(v)));
                }
            }
            if at.len() < 2 {
                notes.push(format!("{} of 2 screws hold the {} insert in the holder: there is no more room clear of the part, pins and holes", at.len(), if k == 0 { "cavity" } else { "core" }));
            }
        }
    }
    let reply = json!({
        "plates": [a, b],
        "size_mm": [round(p.a.size(0)), round(p.a.size(1)), round(p.a.size(2) + p.b.size(2) + 2.0 * s.proud)],
        "pocket_mm": [round(p.pocket_a.size(0)), round(p.pocket_a.size(1))],
        "pocket_depth_mm": [round(p.pocket_a.max[2] - p.a.min[2]), round(p.b.max[2] - p.pocket_b.min[2])],
        "insert_proud_mm": s.proud,
        "guides": p.guides.len(),
        "screws": [screw_at[0].len(), screw_at[1].len()],
    });
    Ok((a, b, reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes() -> Sizes {
        Sizes { length: 0.0, width: 0.0, wall: 15.0, back: 10.0, proud: 0.05, relief: 3.0, guide: 6.0, screw: 4.5, clearance: 0.0 }
    }

    fn blk() -> Bounds {
        Bounds { min: [-50.0, -40.0, -20.0], max: [50.0, 40.0, 25.0] }
    }

    #[test]
    fn a_holder_sized_to_fit_the_press() {
        // The plates stack 65 mm along the clamp (35 above the parting, 30 below).
        // A platen press: its mold size, the longer side along the inserts' longer side.
        let morgan = crate::press::listed("morgan-mrg-c1a").unwrap();
        let s = fit_press(&blk(), 0.0, &sizes(), &morgan).unwrap();
        assert!((s.length - 11.0 * 25.4).abs() < 1e-9 && (s.width - 8.0 * 25.4).abs() < 1e-9, "{s:?}");
        assert_eq!((s.wall, s.back, s.guide), (15.0, 10.0, 6.0));
        // A vise press, 8 x 5 x 5 in: a 5 in side along the clamp, 8 x 5 across.
        let lns = crate::press::listed("lns-150a").unwrap();
        let s = fit_press(&blk(), 0.0, &sizes(), &lns).unwrap();
        assert!((s.length - 8.0 * 25.4).abs() < 1e-9 && (s.width - 5.0 * 25.4).abs() < 1e-9, "{s:?}");
        // Too small for these inserts: says the size needed and the press's.
        let galomb = crate::press::listed("galomb-b-100").unwrap();
        let e = fit_press(&blk(), 0.0, &sizes(), &galomb).unwrap_err();
        assert_eq!(e.0, "holder_size");
        assert!(e.1.contains("must be at least") && e.1.contains("takes a holder of 101.6 x 63.5 mm at most"), "{}", e.1);
        // The plates longer than any side of the press's largest mold.
        let tall = Bounds { min: [-20.0, -20.0, -60.0], max: [20.0, 20.0, 60.0] };
        let e = fit_press(&tall, 0.0, &sizes(), &galomb).unwrap_err();
        assert!(e.1.contains("stack 140 mm along the clamp"), "{}", e.1);
    }

    #[test]
    fn a_press_whose_largest_mold_is_not_known_cannot_size_the_holder() {
        let typed = crate::press::read(&serde_json::json!({"press": "typed", "press_shot": 5})).unwrap().unwrap();
        let e = fit_press(&blk(), 0.0, &sizes(), &typed).unwrap_err();
        assert_eq!(e.0, "holder_size");
        assert!(e.1.contains("not known"), "{}", e.1);
    }

    #[test]
    fn the_plates_hold_the_inserts_with_the_wall_round_and_the_back_behind() {
        let p = plan(&blk(), 0.0, &sizes()).unwrap();
        assert_eq!(p.a, Bounds { min: [-65.0, -55.0, 0.05], max: [65.0, 55.0, 35.0] });
        assert_eq!(p.b, Bounds { min: [-65.0, -55.0, -30.0], max: [65.0, 55.0, -0.05] });
        // The pockets reach the inserts' backs and run out past the plates' parting faces.
        assert_eq!(p.pocket_a.max[2], 25.0);
        assert!(p.pocket_a.min[2] < p.a.min[2]);
        assert_eq!(p.pocket_b.min[2], -20.0);
        assert!(p.pocket_b.max[2] > p.b.max[2]);
        assert_eq!(p.reliefs, vec![(-50.0, -40.0), (50.0, -40.0), (50.0, 40.0), (-50.0, 40.0)]);
    }

    #[test]
    fn a_clearance_grows_the_pocket_and_a_given_size_is_kept() {
        let s = Sizes { clearance: 0.2, length: 150.0, width: 120.0, ..sizes() };
        let p = plan(&blk(), 0.0, &s).unwrap();
        assert_eq!((p.a.size(0), p.a.size(1)), (150.0, 120.0));
        assert!((p.pocket_a.size(0) - 100.4).abs() < 1e-9 && (p.pocket_a.size(1) - 80.4).abs() < 1e-9);
    }

    #[test]
    fn a_holder_too_small_for_its_guide_pins_is_refused_with_the_size_it_needs() {
        let s = Sizes { length: 110.0, width: 100.0, ..sizes() };
        let (field, e) = plan(&blk(), 0.0, &s).unwrap_err();
        assert_eq!(field, "holder_length");
        // 124 x 104 is room enough for the pins, but at that size they come too near the
        // reliefs: the size named is the one that clears those too, and it is made.
        assert!(e.contains("at least 128 x 108 mm"), "{e}");
        assert!(plan(&blk(), 0.0, &Sizes { length: 128.0, width: 108.0, ..sizes() }).is_ok());
    }

    #[test]
    fn a_back_too_thin_for_a_shoulder_under_the_screw_heads_is_refused_with_the_least_that_works() {
        // 4.5 mm screws: a 5 mm deep counterbore and a 1.5 mm shoulder.
        let e = check_back(&Sizes { back: 6.4, ..sizes() }, true).unwrap_err();
        assert!(e.contains("at least 6.5 mm") && e.contains("1.5 mm shoulder"), "{e}");
        assert!(check_back(&Sizes { back: 6.5, ..sizes() }, true).is_ok());
        // Bigger screws, a deeper counterbore.
        let e = check_back(&Sizes { back: 8.0, screw: 6.6, ..sizes() }, true).unwrap_err();
        assert!(e.contains("at least 8.6 mm"), "{e}");
        // No screws, or none that fit: only the 3 mm the holder always needs.
        assert!(check_back(&Sizes { back: 3.0, screw: 0.0, ..sizes() }, true).is_ok());
        assert!(check_back(&Sizes { back: 4.0, ..sizes() }, false).is_ok());
        assert!(plan(&blk(), 0.0, &Sizes { back: 4.0, ..sizes() }).is_ok());
    }

    #[test]
    fn guide_pins_too_near_the_corner_reliefs_are_refused_with_the_wall_that_clears_them() {
        // A 12 mm wall is enough for the 6 mm pins' own room, but the pin off the pattern comes
        // within 0.33 mm of a 3 mm relief.
        let (field, e) = plan(&blk(), 0.0, &Sizes { wall: 12.0, ..sizes() }).unwrap_err();
        assert_eq!(field, "holder_wall");
        assert!(e.contains("within 0.325 mm") && e.contains("wall at least 14 mm"), "{e}");
        let p = plan(&blk(), 0.0, &Sizes { wall: 14.0, ..sizes() }).unwrap();
        assert!(guide_metal(&p, &sizes()) >= MIN_MATERIAL);
        // No reliefs: nothing to clear.
        assert!(plan(&blk(), 0.0, &Sizes { wall: 12.0, relief: 0.0, ..sizes() }).is_ok());
        // A bigger relief: the pin would break into it.
        let e = plan(&blk(), 0.0, &Sizes { wall: 14.0, relief: 5.0, ..sizes() }).unwrap_err().1;
        assert!(e.contains("break into") && e.contains("at least 17 mm"), "{e}");
        // A given size names the size.
        let e = plan(&blk(), 0.0, &Sizes { length: 124.0, width: 104.0, ..sizes() }).unwrap_err().1;
        assert!(e.contains("at least 128 x 108 mm"), "{e}");
    }

    #[test]
    fn tapping_holes_must_stop_short_of_the_parting_face() {
        let at = [vec![(-40.0, -30.0), (40.0, 30.0)], vec![(-40.0, -30.0), (40.0, 30.0)]];
        let level = |h: f64| move |_: f64, _: f64| h;
        // The cavity insert is 25 mm thick, the core 20: room for 6.75 mm and 1.5 mm.
        assert!(check_taps(&blk(), &at, &level(0.0), &sizes(), 15.0).is_ok());
        // Parted 3 mm under the top: the cavity insert is only the 3 mm wall.
        let e = check_taps(&blk(), &at, &level(22.0), &sizes(), 3.0).unwrap_err();
        assert!(e.contains("cavity insert is 3 mm") && e.contains("wall at least 8.25 mm"), "{e}");
        assert!(check_taps(&blk(), &at, &level(25.0 - 8.25), &sizes(), 8.25).is_ok());
        assert!(check_taps(&blk(), &at, &level(22.0), &Sizes { screw: 0.0, ..sizes() }, 3.0).is_ok());
        // A surface that follows the part, level at 0 by the gate but rising towards +u: measured
        // at the screw there, at its hole's edge (u = 41.8, height 18.81), not at the gate.
        let rise = |u: f64, _: f64| (u * 0.45).max(0.0);
        let e = check_taps(&blk(), &at, &rise, &sizes(), 15.0).unwrap_err();
        assert!(e.contains("cavity insert is 6.19 mm") && e.contains("wall at least 17.06 mm"), "{e}");
        // Falling towards -u instead: the core insert is the thin one.
        let fall = |u: f64, _: f64| (u * 0.3).min(0.0);
        let e = check_taps(&blk(), &at, &fall, &sizes(), 15.0).unwrap_err();
        assert!(e.contains("core insert is 7.46 mm"), "{e}");
        // No screws placed: nothing to check.
        assert!(check_taps(&blk(), &[Vec::new(), Vec::new()], &rise, &sizes(), 15.0).is_ok());
        // The wall named is rounded up, so it is itself enough: 2.0004 mm short asks for 17.001.
        let e = check_taps(&blk(), &at, &level(25.0 - 8.25 + 2.0004), &sizes(), 15.0).unwrap_err();
        assert!(e.contains("wall at least 17.001 mm"), "{e}");
        assert!(check_taps(&blk(), &at, &level(25.0 - 8.25 + 2.0004 - 2.001), &sizes(), 17.001).is_ok());
    }

    #[test]
    fn the_guide_pins_are_off_the_pattern_and_clear_of_the_pocket() {
        let p = plan(&blk(), 0.0, &sizes()).unwrap();
        let g = &p.guides;
        assert_eq!(g.len(), 4);
        // Not a rectangle: the fourth is moved along u.
        assert_ne!(g[3].0, g[0].0);
        for &(u, v) in g {
            let outside = u.abs() > 50.0 + 3.0 || v.abs() > 40.0 + 3.0;
            assert!(outside, "({u}, {v}) is in the pocket");
            assert!(u.abs() < 65.0 - 3.0 && v.abs() < 55.0 - 3.0);
        }
    }

    #[test]
    fn screws_go_between_the_insert_edge_and_the_part_and_keep_clear_of_holes() {
        let keep = Bounds { min: [-30.0, -20.0, -5.0], max: [30.0, 20.0, 5.0] };
        let at = screws(&blk(), &keep, 4.5, &[]);
        assert_eq!(at, vec![(0.0, -30.0), (0.0, 30.0)]);
        // A hole where the first would go moves it along.
        let at = screws(&blk(), &keep, 4.5, &[((0.0, -30.0), 6.0)]);
        assert_eq!(at[0], (12.5, -30.0));
        // No room between the insert's edge and the part: none.
        let tight = Bounds { min: [-49.0, -39.0, -5.0], max: [49.0, 39.0, 5.0] };
        assert!(screws(&blk(), &tight, 4.5, &[]).is_empty());
    }
}
