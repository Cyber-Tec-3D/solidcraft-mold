//! An injection mold's core and cavity inserts: the block round the part split into the cavity
//! (A) side, which the plastic comes in through, and the core (B) side, which the part is pushed
//! off by ejector pins.
//!
//! - **Parting**: a surface that follows the part's outline (see [`crate::parting`]), or a flat
//!   plane.
//! - **Cavities**: one, or 2 to 8 copies of the part in two columns ([`crate::layout`]). With
//!   several and a parting that follows the outline, each cavity sits in a pocket that follows
//!   its outline, and the rest of the parting is level with the gates, so the runners lie on it.
//! - **Feed**: one cavity is edge gated on its -u side (a tapered sprue, a cold-slug well, a
//!   round runner, a thin gate), or fed by a direct sprue into its top; several are gated on
//!   their -v sides from runners along each row, joined by a cross runner to the sprue.
//! - **Ejector pins**, **cooling channels**, **alignment keys**, **bolt holes**.
//! - **Side actions**: where an insert would lock on the part, a block of it that pulls sideways
//!   instead is cut out as its own body (one cavity).
//! - **Press frame**: inserts of a fixed size centred on the sprue, with seats for the press's
//!   locating ring and sprue bushing.
//! - **Shot**: the plastic a shot takes, the area it presses on and the force to hold the mold
//!   shut, against the press's if given.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::layout::{self, Layout, Run, Shot, Way};
use crate::mesh::{Columns, Mesh, reach};
use crate::parting::{Outline, Walls};
use crate::plan::{self, Bounds, Frame, Parting};
use crate::survey::{self, Survey};
use serde_json::{Value, json};
use std::f64::consts::PI;

const GRID: usize = 32;
/// Rays for a parting surface that follows the outline, at most: one section each, three calls
/// each (the sketch, its outline, finishing it). Fewer when the host-call budget needs them
/// elsewhere.
const RAYS: usize = 36;
const SAMPLES: usize = 8;
const OVERLAP: f64 = 0.2;
/// How far a cavity's pocket reaches past its outline, with several cavities.
const POCKET: f64 = 2.5;
/// The gate's land: how long its thin part is.
const LAND: f64 = 1.5;
const HOST_CALLS: usize = 256;
const CAVITY_COLOUR: &str = "#d9534f";
const CORE_COLOUR: &str = "#5bc0de";
const SLIDER_COLOUR: &str = "#f0ad4e";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Edge,
    Direct,
}

/// A press frame: the inserts' size across, and the press's seats on the cavity insert's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressFrame {
    pub length: f64,
    pub width: f64,
    pub ring: (f64, f64),
    pub bushing: (f64, f64),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub frame: Frame,
    /// None: follow the outline.
    pub flat: Option<(Parting, Option<(String, [f64; 3])>)>,
    pub walls: Walls,
    pub wall: f64,
    pub shrink: f64,
    pub cavities: usize,
    pub gap: f64,
    pub gate: Gate,
    /// The side a single cavity is gated on, across the pull.
    pub gate_side: Way,
    pub sprue: f64,
    pub runner: f64,
    pub runner_length: f64,
    pub gate_width: f64,
    pub gate_thickness: f64,
    pub ejectors: usize,
    pub ejector_diameter: f64,
    pub cooling: Option<f64>,
    pub side_actions: bool,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
    pub press: Option<PressFrame>,
    pub density: f64,
    pub pressure: f64,
    pub press_shot: f64,
    pub press_clamp: f64,
    pub draft: f64,
    pub show_draft: bool,
    pub hide_part: bool,
    pub lay_out: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let choice = p.get("parting").and_then(Value::as_str).unwrap_or("follow");
        let flat = if choice == "follow" { None } else { Some(casting::flat_parting(p, choice)?) };
        let gate = match p.get("gate").and_then(Value::as_str).unwrap_or("edge") {
            "edge" => Gate::Edge,
            "direct" => Gate::Direct,
            other => return Err(invalid("gate", format!("`{other}` is not edge or direct"))),
        };
        let ejectors = p.get("ejectors").and_then(Value::as_u64).unwrap_or(4);
        if ejectors > 12 {
            return Err(invalid("ejectors", "at most 12"));
        }
        let cavities = p.get("cavities").and_then(Value::as_u64).unwrap_or(1) as usize;
        if ![1, 2, 4, 6, 8].contains(&cavities) {
            return Err(invalid("cavities", "1, 2, 4, 6 or 8"));
        }
        if cavities > 1 && gate == Gate::Direct {
            return Err(invalid("gate", "several cavities are fed by runners: choose the edge gate"));
        }
        let frame = casting::frame(p)?;
        let gate_side = match p.get("gate_side").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Way { axis: 0, sign: -1.0 },
            side => {
                let (sign, axis) = match side.as_bytes() {
                    [b'-', c] => (-1.0, *c),
                    [b'+', c] => (1.0, *c),
                    _ => return Err(invalid("gate_side", format!("`{side}` is not a side"))),
                };
                let world = match axis {
                    b'X' => 0,
                    b'Y' => 1,
                    b'Z' => 2,
                    _ => return Err(invalid("gate_side", format!("`{side}` is not a side"))),
                };
                if world == frame.w {
                    return Err(invalid("gate_side", format!("the gate goes in from a side across the opening direction ({}): not {side}", frame.axis_name())));
                }
                Way { axis: if world == (frame.w + 1) % 3 { 0 } else { 1 }, sign }
            }
        };
        let press = if flag(p, "press_frame", false) {
            let nonneg = |k: &str, d: f64| {
                let x = num(p, k, d);
                if x.is_finite() && x >= 0.0 { Ok(x) } else { Err(invalid(k, "can't be less than 0")) }
            };
            Some(PressFrame {
                length: positive(p, "frame_length", 100.0)?,
                width: positive(p, "frame_width", 100.0)?,
                ring: (nonneg("ring_diameter", 0.0)?, nonneg("ring_depth", 5.0)?),
                bushing: (nonneg("bushing_diameter", 0.0)?, nonneg("bushing_depth", 10.0)?),
            })
        } else {
            None
        };
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            frame,
            flat,
            walls: match p.get("walls").and_then(Value::as_str).unwrap_or("middle") {
                "middle" => Walls::Middle,
                "bottom" => Walls::Bottom,
                "top" => Walls::Top,
                other => return Err(invalid("walls", format!("`{other}` is not middle, bottom or top"))),
            },
            wall: positive(p, "wall", 15.0)?,
            shrink: casting::shrink(p, 0.5)?,
            cavities,
            gap: positive(p, "cavity_gap", 12.0)?,
            gate,
            gate_side,
            sprue: positive(p, "sprue_diameter", 3.5)?,
            runner: positive(p, "runner_diameter", 4.0)?,
            runner_length: positive(p, "runner_length", 8.0)?,
            gate_width: positive(p, "gate_width", 3.0)?,
            gate_thickness: positive(p, "gate_thickness", 1.0)?,
            ejectors: ejectors as usize,
            ejector_diameter: positive(p, "ejector_diameter", 3.0)?,
            cooling: if flag(p, "cooling", true) { Some(positive(p, "cooling_diameter", 6.0)?) } else { None },
            side_actions: flag(p, "side_actions", true),
            keys: casting::keys(p, true)?,
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 5.5)?) } else { None },
            press,
            density: positive(p, "density", 1.05)?,
            pressure: positive(p, "cavity_pressure", 30.0)?,
            press_shot: num(p, "press_shot", 0.0).max(0.0),
            press_clamp: num(p, "press_clamp", 0.0).max(0.0),
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// The parting surface: flat, following the outline of one cavity, or (several cavities) each
/// cavity's outline inside its pocket and level elsewhere.
enum Surface {
    Flat(f64),
    Follow { outline: Outline, pockets: Vec<(Bounds, (f64, f64))>, level: f64 },
}

impl Surface {
    fn at(&self, u: f64, v: f64) -> f64 {
        match self {
            Surface::Flat(h) => *h,
            Surface::Follow { outline, pockets, level } => {
                if pockets.is_empty() {
                    return outline.height_at(u, v);
                }
                pockets
                    .iter()
                    .find(|(b, _)| (b.min[0]..=b.max[0]).contains(&u) && (b.min[1]..=b.max[1]).contains(&v))
                    .map_or(*level, |(_, by)| outline.height_at(u - by.0, v - by.1))
            }
        }
    }
}

/// Where the part's side is on a line along u (axis 0) or v (axis 1) at the other coordinate
/// `across` and height `w`: its lowest crossing (the -u or -v side) or, `high`, its highest.
fn side_edge(local: &Mesh, axis: usize, across: f64, w: f64, high: bool) -> Option<f64> {
    let along = Mesh {
        points: local.points.iter().map(|p| if axis == 0 { [p[1], p[2], p[0]] } else { [p[0], p[2], p[1]] }).collect(),
        triangles: local.triangles.clone(),
    };
    let columns = Columns::new(&along);
    // At the height asked, or just inside it (a parting on the part's top or bottom face).
    [w, w - 0.3, w + 0.3].iter().find_map(|&h| {
        let runs = columns.runs(across, h);
        if high { runs.last().map(|r| r.1) } else { runs.first().map(|r| r.0) }
    })
}

/// What the feed built: the sprue, the volume of plastic in it, and the area it covers.
struct Fed {
    sprue: (f64, f64),
    volume: f64,
    area: f64,
    reply: Value,
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
    let parts = host::parts(&o.body, false)?;
    step(0.0, "Reading the part")?;
    let prepared = casting::prepare(&parts, o.shrink)?;
    let base = &prepared[0];
    let local = base.mesh.local(f);
    let pb = casting::local_bounds(&prepared, f);
    let (uc, vc) = (pb.mid(0), pb.mid(1));
    let n = o.cavities;
    let gap = if n > 1 { o.gap.max(2.0 * POCKET + o.runner + 4.0) } else { o.gap };
    let lay = Layout::new(n, (pb.size(0), pb.size(1)), gap).map_err(|e| invalid("cavities", e))?;
    let mut notes: Vec<String> = Vec::new();

    // The host-call budget: everything else first, the parting's rays with what is left.
    let per_cavity_pins = if n > 1 { o.ejectors.min((24 / n).max(1)) } else { o.ejectors };
    // Side actions only take calls if the part is likely to need them: undercuts against a flat
    // parting at its widest are a fair sign.
    let likely_locked = {
        let probe = Survey::new(&local, pb, 16);
        let heights = plan::sample_heights(&pb, 24);
        let h = plan::parting_height(Parting::Widest, &pb, &heights, &probe.counts(&heights)).unwrap_or(pb.mid(2));
        !probe.undercuts(|_, _| h).is_empty()
    };
    let base_calls = 95 + n * (7 + per_cavity_pins);
    // Side actions: up to 4 for one cavity; with several, one or two for each, if they fit. One
    // cavity tries them whatever the probe says, but only sets steps aside when it finds undercuts.
    let mut slider_budget = if o.side_actions && (likely_locked || n == 1) { if n == 1 { 4 } else { n * (4 / n).max(1) } } else { 0 };
    let rays_for = |sliders: usize| -> usize {
        let sliders = if likely_locked { sliders } else { 0 };
        let others = base_calls + if sliders > 0 { sliders * 9 + 2 } else { 0 };
        ((HOST_CALLS.saturating_sub(others + 15)) / 3).min(RAYS) / 4 * 4
    };
    if n > 1 && slider_budget > 0 {
        let short = if o.flat.is_none() { rays_for(slider_budget) < 20 } else { base_calls + slider_budget * 9 + 2 + 15 > HOST_CALLS };
        if short {
            slider_budget = 0;
            notes.push(format!("no side actions: {n} cavities leave too few steps for them; choose fewer cavities{}", if o.flat.is_none() { " or a flat parting" } else { "" }));
        }
    }
    let rays = if o.flat.is_none() {
        let rays = rays_for(slider_budget);
        if rays < 20 {
            return Err(PluginError::Unsupported(format!(
                "{n} cavities leave too few steps for a parting that follows the outline: choose a flat parting, or fewer cavities or ejector pins"
            )));
        }
        rays
    } else {
        0
    };
    if per_cavity_pins < o.ejectors {
        notes.push(format!("{per_cavity_pins} ejector pins a cavity (of {} asked): {n} cavities share the steps a run may take", o.ejectors));
    }

    step(0.1, "Finding the parting surface")?;
    let survey = Survey::new(&local, pb, GRID);
    // The gate's direction: one cavity on its -u side, several on their -v sides.
    let gate_angle = if n > 1 {
        1.5 * PI
    } else {
        match (o.gate_side.axis, o.gate_side.sign > 0.0) {
            (0, true) => 0.0,
            (0, false) => PI,
            (_, true) => 0.5 * PI,
            _ => 1.5 * PI,
        }
    };
    let eps = 0.005 * pb.size(0).max(pb.size(1));
    let (outline, base_height) = match &o.flat {
        Some((parting, face)) => (None, casting::flat_height(*parting, face, f, &survey)?),
        None => {
            let outline = Outline::follow(&local, rays, SAMPLES, o.walls).map_err(|e| PluginError::Unsupported(e.to_string()))?;
            let (r, ..) = reach(&local, (uc, vc), gate_angle, eps).ok_or_else(|| PluginError::Unsupported("the part has no side to gate".into()))?;
            let h = outline.height_at(uc + (r + 1.0) * gate_angle.cos(), vc + (r + 1.0) * gate_angle.sin());
            (Some(outline), h)
        }
    };

    // The cavities, moved to their places in the layout.
    step(0.15, "Placing the cavities")?;
    let mut cavities: Vec<String> = Vec::with_capacity(n);
    for (k, &(du, dv)) in lay.offsets.iter().enumerate().skip(1) {
        let reply = run("solid.move", json!({"bodies": [base.cavity], "copy": true, "translate": f.world(du, dv, 0.0), "body_name": format!("Mold cavity {}", k + 1)}))?;
        cavities.push(host::created(&reply, "solid.move")?);
    }
    let (du0, dv0) = lay.offsets[0];
    if du0 != 0.0 || dv0 != 0.0 {
        run("solid.move", json!({"bodies": [base.cavity], "translate": f.world(du0, dv0, 0.0)}))?;
    }
    cavities.insert(0, base.cavity.clone());
    let shifted = |b: &Bounds, (du, dv): (f64, f64)| Bounds { min: [b.min[0] + du, b.min[1] + dv, b.min[2]], max: [b.max[0] + du, b.max[1] + dv, b.max[2]] };
    let cavity_bounds: Vec<Bounds> = lay.offsets.iter().map(|&o| shifted(&pb, o)).collect();
    let mut all = cavity_bounds[0];
    for b in &cavity_bounds {
        all = union(&all, b);
    }

    let surface = match outline {
        None => Surface::Flat(base_height),
        Some(outline) if n == 1 => Surface::Follow { outline, pockets: Vec::new(), level: base_height },
        Some(outline) => Surface::Follow {
            outline,
            pockets: cavity_bounds.iter().zip(&lay.offsets).map(|(b, &o)| (grown_across(b, POCKET), o)).collect(),
            level: base_height,
        },
    };

    // The feed's plan (its geometry is cut once the block is there).
    let plan = plan_feed(o, &local, &survey, &lay, &pb, base_height, &surface)?;
    let layout_bounds = union(&all, &plan.reach);

    // The block: the layout and the wall round it, or the press frame centred on the sprue.
    let blk = match o.press {
        None => layout_bounds.grown(o.wall),
        Some(pf) => {
            let (su, sv) = plan.sprue;
            let b = Bounds {
                min: [su - pf.length / 2.0, sv - pf.width / 2.0, layout_bounds.min[2] - o.wall],
                max: [su + pf.length / 2.0, sv + pf.width / 2.0, layout_bounds.max[2] + o.wall],
            };
            let margin = 3.0;
            let need_l = 2.0 * (su - layout_bounds.min[0]).max(layout_bounds.max[0] - su) + 2.0 * margin;
            let need_w = 2.0 * (sv - layout_bounds.min[1]).max(layout_bounds.max[1] - sv) + 2.0 * margin;
            if need_l > pf.length || need_w > pf.width {
                return Err(invalid(
                    "frame_length",
                    format!("the part and its feed need a frame at least {} × {} mm (centred on the sprue)", plan::round(need_l.ceil()), plan::round(need_w.ceil())),
                ));
            }
            b
        }
    };
    // The wall actually left round the layout (a frame can leave less on some sides).
    let room = [layout_bounds.min[0] - blk.min[0], blk.max[0] - layout_bounds.max[0], layout_bounds.min[1] - blk.min[1], blk.max[1] - layout_bounds.max[1]]
        .into_iter()
        .fold(f64::INFINITY, f64::min)
        .min(o.wall);
    let inner = blk.grown(-room);

    step(0.2, "Cutting the cavities")?;
    let corners = (f.world(blk.min[0], blk.min[1], blk.min[2]), f.world(blk.max[0], blk.max[1], blk.max[2]));
    let (wmin, wmax) = ([0, 1, 2].map(|i| corners.0[i].min(corners.1[i])), [0, 1, 2].map(|i| corners.0[i].max(corners.1[i])));
    let mold = host::block(wmin, wmax, "Mold")?;
    host::cut(&mold, &cavities.iter().map(String::as_str).collect::<Vec<_>>())?;

    step(0.3, "Cutting the feed")?;
    let fed = cut_feed(&mold, o, &plan, &blk)?;
    if let Some(pf) = o.press {
        // The press's seats, round the sprue on the cavity insert's top.
        for (what, (d, depth)) in [("locating ring", pf.ring), ("sprue bushing", pf.bushing)] {
            if d > 0.0 && depth > 0.0 {
                if depth >= blk.max[2] - layout_bounds.max[2] {
                    return Err(invalid("wall", format!("the {what} seat is deeper than the insert above the part: make the wall more than {} mm", plan::round(depth))));
                }
                run("solid.cylinder", json!({
                    "diameter": d, "height": depth + 1.0, "base": f.world(fed.sprue.0, fed.sprue.1, blk.max[2] - depth), "axis": f.axis_name(),
                    "operation": "cut", "targets": [mold]
                }))?;
            }
        }
    }

    step(0.4, "Cutting the cooling channels and bolt holes")?;
    let mut cooling_lines: Vec<f64> = Vec::new();
    if let Some(d) = o.cooling {
        cooling_lines = cooling(&mold, o, d, &all, &blk, &lay, (vc, pb.size(1)), fed.sprue, &mut notes)?;
    }
    // Bolts at the corners and keys mid-side, in from the block's edges by half the wall left
    // round the layout, but never so near an edge that they break through it; any that would
    // then reach the cavities or the feed is left out.
    let inset = |d: f64| (room / 2.0).max(d / 2.0 + 2.5);
    let clear_of_layout = |(u, v): (f64, f64), d: f64| {
        let g = layout_bounds.grown(d / 2.0 + 1.0);
        !((g.min[0]..=g.max[0]).contains(&u) && (g.min[1]..=g.max[1]).contains(&v))
    };
    let mut bolt_holes = 0;
    if let Some(d) = o.bolts {
        let c = inset(d);
        for at in [(blk.min[0] + c, blk.min[1] + c), (blk.max[0] - c, blk.min[1] + c), (blk.max[0] - c, blk.max[1] - c), (blk.min[0] + c, blk.max[1] - c)] {
            if clear_of_layout(at, d) {
                features::hole(&mold, f, at.0, at.1, blk.min[2] - 1.0, blk.max[2], d)?;
                bolt_holes += 1;
            }
        }
        if bolt_holes < 4 {
            notes.push(format!("{bolt_holes} of 4 bolt holes: the others would reach the cavities; make the wall thicker"));
        }
    }

    step(0.5, "Cutting the ejector pin holes")?;
    let pins = ejector_holes(&mold, o, per_cavity_pins, &survey, &blk, &cooling_lines, &lay, fed.sprue)?;
    if pins < per_cavity_pins * n {
        notes.push(format!("{pins} of {} ejector pins: the part's underside has no more room for them", per_cavity_pins * n));
    }

    step(0.6, "Splitting core from cavity")?;
    let split = match &surface {
        Surface::Flat(h) => {
            let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, *h), "normal": f.normal()}}))?;
            let other = host::created(&reply, "solid.split_body")?;
            let bx = host::boxes(&[&mold, &other])?;
            let (cavity, core) = if f.local(bx[0].0)[2] > f.local(bx[1].0)[2] { (mold, other) } else { (other, mold) };
            Split { cavity, core }
        }
        Surface::Follow { outline, pockets, level } => split_follow(&mold, f, outline, pockets, *level, &blk)?,
    };
    let (cavity, core) = (split.cavity.clone(), split.core.clone());
    let cavity = host::rename(&cavity, "Cavity insert")?;
    let core = host::rename(&core, "Core insert")?;
    host::ensure(&[&cavity, &core])?;

    let key_at: Vec<(f64, f64)> = match o.keys {
        Some((d, c)) => {
            let e = inset(d + 2.0 * c);
            // On three sides, leaving the gate's side free (several cavities: -u).
            let free = if n == 1 { o.gate_side } else { Way { axis: 0, sign: -1.0 } };
            [
                (Way { axis: 0, sign: 1.0 }, (blk.max[0] - e, inner.mid(1))),
                (Way { axis: 0, sign: -1.0 }, (blk.min[0] + e, inner.mid(1))),
                (Way { axis: 1, sign: -1.0 }, (inner.mid(0), blk.min[1] + e)),
                (Way { axis: 1, sign: 1.0 }, (inner.mid(0), blk.max[1] - e)),
            ]
            .into_iter()
            .filter(|(w, _)| *w != free)
            .map(|(_, k)| k)
                .filter(|&k| clear_of_layout(k, d + 2.0 * c))
                .collect()
        }
        None => Vec::new(),
    };
    if let Some((d, clearance)) = o.keys {
        step(0.8, "Adding the alignment keys")?;
        features::keys(&cavity, &core, f, &key_at, |u, v| surface.at(u, v), d, clearance)?;
    }

    // What locks, read off the inserts as made (before any laying out): in each column, no part
    // above the cavity insert's lowest point, none below the core insert's highest.
    step(0.85, "Checking the inserts pull off")?;
    let read = |cavity: &str, core: &str| -> Result<Vec<(plan::Undercut, f64, f64)>, PluginError> {
        // Coarser with more cavities, to stay under the transfer limit; the check then leaves out
        // slivers thinner than the coarseness can tell.
        let tolerance = match n {
            1 | 2 => 0.1,
            4 => 0.2,
            _ => 0.35,
        };
        let inserts = [host::part_mesh_any(cavity, tolerance)?.local(f), host::part_mesh_any(core, tolerance)?.local(f)];
        Ok(lay.offsets.iter().flat_map(|&by| survey.locked_by(&inserts[0], &inserts[1], by, tolerance + 0.1)).collect())
    };
    let mut locked = read(&cavity, &core)?;
    let mut sliders: Vec<Value> = Vec::new();
    if slider_budget > 0 && !locked.is_empty() {
        step(0.9, "Making the side actions")?;
        let keys = (key_at.as_slice(), o.keys.map(|(d, c)| d / 2.0 + c + 1.0).unwrap_or(0.0));
        sliders = side_actions(o, &local, &survey, &locked, &blk, &lay, slider_budget, keys, &cavity, &core, &mut notes)?;
        if !sliders.is_empty() {
            locked = read(&cavity, &core)?;
        }
    }
    let undercuts: Vec<plan::Undercut> = locked.iter().map(|x| x.0).collect();

    host::colour(&cavity, CAVITY_COLOUR)?;
    host::colour(&core, CORE_COLOUR)?;
    if o.hide_part {
        host::hide(&[&base.part])?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    let pivot = match &surface {
        Surface::Flat(h) => *h,
        Surface::Follow { outline, .. } => {
            let (lo, hi) = outline.span();
            (lo + hi) / 2.0
        }
    };
    if o.lay_out {
        features::lay_out(&cavity, f, &blk, pivot)?;
    }
    step(1.0, "Done")?;

    // The shot: the parts and the feed, and the area they press the mold open over.
    let (covered, fine) = Survey::covered(&local, pb, 80);
    let shot = Shot::new(base.volume * n as f64, fed.volume, layout::projected_area(covered, &fine) * n as f64 + fed.area, o.pressure);
    let kn = shot.clamp / 1000.0;
    let cm3 = shot.total_mm3() / 1000.0;
    if o.press_shot > 0.0 && cm3 > o.press_shot {
        notes.push(format!("a shot is {} cm³, more than the press's {} cm³", plan::round(cm3), o.press_shot));
    }
    if o.press_clamp > 0.0 && kn > o.press_clamp {
        notes.push(format!("the mold needs {} kN to stay shut, more than the press's {} kN: fewer cavities, or a lower injection pressure", plan::round(kn), o.press_clamp));
    }

    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    notes.extend(undercut_note.map(|n| {
        n.replace("a rigid casting would lock in the mold there", "the part would lock in the mold there")
            .replace("Cast in a flexible material, try", "Turn on side actions, use fewer cavities (side actions only leave by the layout's outer sides), try")
    }));
    let (draft_reply, draft_note) = features::draft_report(&base.mesh, f, o.draft);
    notes.extend(draft_note);
    let r = plan::round;
    let parting_reply = match &surface {
        Surface::Flat(h) => json!({"kind": "flat", "origin": f.world(r(uc), r(vc), r(*h)).map(r), "normal": f.normal()}),
        Surface::Follow { outline, .. } => {
            let (lo, hi) = outline.span();
            json!({"kind": "follows the outline", "from": r(lo), "to": r(hi), "along": f.axis_name(), "rays": outline.sections.len()})
        }
    };
    Ok(json!({
        "part": base.part,
        "inserts": {"cavity": cavity, "core": core},
        "opens_along": f.axis_name(),
        "parting": parting_reply,
        "cavities": n,
        "layout": {"columns": lay.cols, "rows": lay.rows},
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "press_frame": o.press.is_some(),
        "shrink_percent": o.shrink,
        "feed": fed.reply,
        "ejector_pins": pins,
        "cooling_channels": cooling_lines.len() * 2,
        "side_actions": sliders,
        "keys": key_at.len(),
        "bolt_holes": bolt_holes,
        "shot": {
            "parts_cm3": r(shot.parts_mm3 / 1000.0), "feed_cm3": r(shot.feed_mm3 / 1000.0), "total_cm3": r(cm3),
            "weight_g": r(cm3 * o.density), "projected_area_cm2": r(shot.projected_mm2 / 100.0),
            "cavity_pressure_mpa": o.pressure, "clamp_kn": r(kn), "clamp_tonnes": r(kn / 9.80665)
        },
        "draft": draft_reply,
        "undercuts": undercut_reply,
        "notes": notes,
    }))
}

fn union(a: &Bounds, b: &Bounds) -> Bounds {
    Bounds { min: [0, 1, 2].map(|i| a.min[i].min(b.min[i])), max: [0, 1, 2].map(|i| a.max[i].max(b.max[i])) }
}

/// A box grown across (u, v) only.
fn grown_across(b: &Bounds, by: f64) -> Bounds {
    Bounds { min: [b.min[0] - by, b.min[1] - by, b.min[2]], max: [b.max[0] + by, b.max[1] + by, b.max[2]] }
}

/// The feed worked out before anything is cut.
struct FeedPlan {
    /// Where the sprue comes down (u, v), and the parting height there.
    sprue: (f64, f64),
    height: f64,
    /// The sprue's radius at the nozzle and at the parting surface.
    radii: (f64, f64),
    /// Runners (round, at `height`), and gates: (u, v) box corners, from the part's edge out.
    runners: Vec<Run>,
    gates: Vec<(f64, f64, f64, f64)>,
    flow: Vec<f64>,
    /// The direct sprue's start (w) instead of runners and gates.
    direct: Option<f64>,
    reach: Bounds,
}

fn plan_feed(o: &Options, local: &Mesh, survey: &Survey, lay: &Layout, pb: &Bounds, h: f64, surface: &Surface) -> Result<FeedPlan, PluginError> {
    let (uc, vc) = (pb.mid(0), pb.mid(1));
    let r_top = o.sprue / 2.0;
    // The block isn't sized yet: the sprue's taper is reckoned over the part's height and the
    // wall above it.
    let rise = pb.max[2] + o.wall - h;
    let taper = 1.5f64.to_radians().tan();
    let none = |at: (f64, f64)| Bounds { min: [at.0, at.1, h], max: [at.0, at.1, h] };
    if o.gate == Gate::Direct {
        let tops = survey.tops();
        let middle = (survey.grid.bounds.mid(0), survey.grid.bounds.mid(1));
        let c = plan::spout_column(&survey.grid, &tops, middle).ok_or_else(|| PluginError::Unsupported("no top found on the part for a direct gate".into()))?;
        let at = survey.grid.column(c);
        let start = tops[c].unwrap_or(pb.max[2]) - OVERLAP;
        let r_bottom = r_top + (pb.max[2] + o.wall - start) * taper;
        return Ok(FeedPlan { sprue: at, height: start, radii: (r_top, r_bottom), runners: Vec::new(), gates: Vec::new(), flow: vec![0.0], direct: Some(start), reach: none(at) });
    }
    let r_bottom = (r_top + rise * taper).max(o.runner / 2.0 + 0.5);
    let gw = o.gate_width / 2.0;
    if lay.count() == 1 {
        // Out from the gate side at the part's middle, from where the parting height meets it.
        let way = o.gate_side;
        let (a, sg) = (way.axis, way.sign);
        let across = if a == 0 { vc } else { uc };
        let at = |along: f64, across: f64| if a == 0 { (along, across) } else { (across, along) };
        let edge = side_edge(local, a, across, h, sg > 0.0).ok_or_else(|| {
            PluginError::Unsupported("the parting surface does not meet the part's middle on its gate side, so an edge gate there would feed nothing: use a direct gate, another gate side, or another parting".into())
        })?;
        let outer = edge + sg * LAND;
        let sprue_along = outer + sg * o.runner_length;
        let sprue = at(sprue_along, across);
        let (g0, g1) = (outer.min(edge - sg * 0.5), outer.max(edge - sg * 0.5));
        let (gate_lo, gate_hi) = (at(g0, across - gw), at(g1, across + gw));
        let w = r_bottom.max(gw);
        let (r0, r1) = (sprue_along.min(edge) - if sg < 0.0 { r_bottom } else { 0.0 }, sprue_along.max(edge) + if sg > 0.0 { r_bottom } else { 0.0 });
        let (lo, hi) = (at(r0, across - w), at(r1, across + w));
        let reach = Bounds { min: [lo.0, lo.1, h], max: [hi.0, hi.1, h] };
        return Ok(FeedPlan {
            sprue,
            height: h,
            radii: (r_top, r_bottom),
            runners: vec![Run { from: sprue, to: at(outer - sg * 0.5, across) }],
            gates: vec![(gate_lo.0, gate_lo.1, gate_hi.0, gate_hi.1)],
            flow: vec![o.runner_length],
            direct: None,
            reach,
        });
    }
    // Several: each gated on its -v side, at its middle in u.
    let edge = side_edge(local, 1, uc, h, false).ok_or_else(|| PluginError::Unsupported("the parting surface does not meet the part's -v side at its middle, so it can't be gated there: try another parting".into()))?;
    if let Surface::Follow { .. } = surface
        && edge - LAND < pb.min[1] - POCKET + 0.5
    {
        return Err(PluginError::Unsupported("the part's -v side is too far in for its gate to reach from the pocket round it".into()));
    }
    let gates_outer: Vec<(f64, f64)> = lay.offsets.iter().map(|&(du, dv)| (uc + du, edge - LAND + dv)).collect();
    let low: Vec<f64> = lay.offsets.iter().map(|&(_, dv)| pb.min[1] + dv).collect();
    let fd = layout::feed(lay, &gates_outer, &low, POCKET, o.runner);
    let mut runners = fd.runners.clone();
    runners.extend(fd.branches.iter().map(|b| Run { from: b.from, to: (b.to.0, b.to.1 + 0.5) }));
    let gates: Vec<(f64, f64, f64, f64)> = gates_outer.iter().map(|&(u, v)| (u - gw, v, u + gw, v + LAND + 0.5)).collect();
    let mut reach = none(fd.sprue);
    for r in &runners {
        for p in [r.from, r.to] {
            reach = union(&reach, &Bounds { min: [p.0 - o.runner, p.1 - o.runner, h], max: [p.0 + o.runner, p.1 + o.runner, h] });
        }
    }
    reach = union(&reach, &Bounds { min: [fd.sprue.0 - r_bottom, fd.sprue.1 - r_bottom, h], max: [fd.sprue.0 + r_bottom, fd.sprue.1 + r_bottom, h] });
    Ok(FeedPlan { sprue: fd.sprue, height: h, radii: (r_top, r_bottom), runners, gates, flow: fd.flow, direct: None, reach })
}

/// Cuts the planned feed: the tapered sprue from the block's top, the cold-slug well under it,
/// the runners and the gates.
fn cut_feed(mold: &str, o: &Options, plan: &FeedPlan, blk: &Bounds) -> Result<Fed, PluginError> {
    let f = o.frame;
    let top = blk.max[2];
    let h = plan.height;
    // 1.5° a side of taper over the sprue's real length, and (feeding runners) at least as wide
    // as the runner where they meet.
    let r_top = plan.radii.0;
    let mut r_bottom = r_top + (top - h) * 1.5f64.to_radians().tan();
    if plan.direct.is_none() {
        r_bottom = r_bottom.max(o.runner / 2.0 + 0.5);
    }
    let (su, sv) = plan.sprue;
    run("solid.cone", json!({
        "radius": r_bottom, "top_radius": r_top, "height": top + 1.0 - h, "base": f.world(su, sv, h), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    let mut volume = layout::frustum(r_bottom, r_top, top - h);
    let mut area = 0.0;
    let r = plan::round;
    if plan.direct.is_some() {
        return Ok(Fed {
            sprue: plan.sprue,
            volume,
            area: PI * r_bottom * r_bottom,
            reply: json!({"gate": "direct", "sprue_at": f.world(su, sv, top).map(r), "sprue_diameter_top": r(2.0 * r_top), "sprue_diameter_bottom": r(2.0 * r_bottom)}),
        });
    }
    // The cold-slug well: catches the first, cooled plastic below the sprue.
    let well = 1.5 * 2.0 * r_bottom;
    run("solid.cylinder", json!({
        "diameter": 2.0 * r_bottom, "height": well, "base": f.world(su, sv, h - well), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    volume += layout::rod(2.0 * r_bottom, well);
    for run_ in &plan.runners {
        let len = run_.length();
        if len < 1e-6 {
            continue;
        }
        let axis = f.world((run_.to.0 - run_.from.0) / len, (run_.to.1 - run_.from.1) / len, 0.0);
        run("solid.cylinder", json!({
            "diameter": o.runner, "height": len, "base": f.world(run_.from.0, run_.from.1, h), "axis": axis,
            "operation": "cut", "targets": [mold]
        }))?;
        volume += layout::rod(o.runner, len);
        area += o.runner * len;
    }
    for &(u0, v0, u1, v1) in &plan.gates {
        let a = f.world(u0, v0, h - o.gate_thickness / 2.0);
        let b = f.world(u1, v1, h + o.gate_thickness / 2.0);
        let gate = host::block([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i])), "Gate")?;
        host::cut(mold, &[&gate])?;
        volume += (u1 - u0) * (v1 - v0) * o.gate_thickness;
        area += (u1 - u0) * (v1 - v0);
    }
    let spread = plan.flow.iter().copied().fold(f64::NEG_INFINITY, f64::max) - plan.flow.iter().copied().fold(f64::INFINITY, f64::min);
    Ok(Fed {
        sprue: plan.sprue,
        volume,
        area,
        reply: json!({
            "gate": "edge", "sprue_at": f.world(su, sv, top).map(r), "sprue_diameter_top": r(2.0 * r_top),
            "sprue_diameter_bottom": r(2.0 * r_bottom), "runner_diameter": o.runner,
            "gate_mm": [o.gate_width, o.gate_thickness, LAND],
            "flow_mm": plan.flow.iter().map(|x| r(*x)).collect::<Vec<_>>(),
            "balanced": spread < 0.5,
        }),
    })
}

/// Two straight channels across each insert along u, one cooling-hole diameter (at least 8 mm)
/// clear of the parts' tops and bottoms; along each row of cavities (one cavity: either side of
/// its middle), clear of the sprue and the corner bolts. The v of each line.
#[allow(clippy::too_many_arguments)]
fn cooling(mold: &str, o: &Options, d: f64, all: &Bounds, blk: &Bounds, lay: &Layout, part_v: (f64, f64), sprue: (f64, f64), notes: &mut Vec<String>) -> Result<Vec<f64>, PluginError> {
    let f = o.frame;
    let gap = d.max(8.0);
    let above = all.max[2] + gap;
    let below = all.min[2] - gap;
    let room = d / 2.0 + 2.0;
    if above > blk.max[2] - room || below < blk.min[2] + room {
        let need = gap + d / 2.0 + 2.0;
        notes.push(format!("no cooling channels: the wall leaves no room above and below the part; make it at least {} mm", plan::round(need.ceil())));
        return Ok(Vec::new());
    }
    let sprue_r = o.sprue.max(o.runner) / 2.0 + 1.0;
    let mut lines: Vec<f64> = if lay.count() == 1 {
        let off = (part_v.1 / 4.0).max(sprue_r + d / 2.0 + 1.6);
        vec![sprue.1 - off, sprue.1 + off]
    } else {
        let mut rows: Vec<f64> = lay.offsets.iter().map(|o| part_v.0 + o.1).collect();
        rows.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        rows
    };
    let edge = d / 2.0 + 2.0;
    lines.retain(|&v| v > blk.min[1] + edge && v < blk.max[1] - edge && (v - sprue.1).abs() > sprue_r + d / 2.0 + 1.5);
    if lines.is_empty() {
        notes.push("no cooling channels: no room for them clear of the sprue inside the block; make the wall thicker".into());
    }
    for &v in &lines {
        for wline in [above, below] {
            run("solid.cylinder", json!({
                "diameter": d, "height": blk.size(0) + 2.0, "base": f.world(blk.min[0] - 1.0, v, wline), "axis": f.u_axis(),
                "operation": "cut", "targets": [mold]
            }))?;
        }
    }
    Ok(lines)
}

/// Ejector pin holes from the bottom of the core insert up to each part's underside: where there
/// is part all round the pin, clear of the cooling channels, spread out; the same places in every
/// cavity. How many were cut.
#[allow(clippy::too_many_arguments)]
fn ejector_holes(mold: &str, o: &Options, per_cavity: usize, survey: &Survey, blk: &Bounds, cooling: &[f64], lay: &Layout, sprue: (f64, f64)) -> Result<usize, PluginError> {
    if per_cavity == 0 {
        return Ok(0);
    }
    let f = o.frame;
    let d = o.ejector_diameter;
    let bottoms = survey.bottoms();
    let clear_cooling = o.cooling.unwrap_or(0.0) / 2.0 + d / 2.0 + 1.5;
    let allowed: Vec<usize> = (0..survey.grid.columns())
        .filter(|&c| bottoms[c].is_some() && survey.solid_around(c, d / 2.0 + 1.0))
        .filter(|&c| {
            let (u, v) = survey.grid.column(c);
            lay.offsets.iter().all(|&(du, dv)| {
                cooling.iter().all(|&line| (v + dv - line).abs() > clear_cooling) && ((u + du - sprue.0).powi(2) + (v + dv - sprue.1).powi(2)).sqrt() > d + o.sprue
            })
        })
        .collect();
    let middle = (survey.grid.bounds.mid(0), survey.grid.bounds.mid(1));
    let picks = survey::spread(&survey.grid, &allowed, per_cavity, middle);
    for &(du, dv) in &lay.offsets {
        for &c in &picks {
            let (u, v) = survey.grid.column(c);
            let end = bottoms[c].unwrap_or(0.0) + OVERLAP;
            run("solid.cylinder", json!({
                "diameter": d, "height": end - (blk.min[2] - 1.0), "base": f.world(u + du, v + dv, blk.min[2] - 1.0), "axis": f.axis_name(),
                "operation": "cut", "targets": [mold]
            }))?;
        }
    }
    Ok(picks.len() * lay.count())
}

/// Where an insert would lock on the part, blocks of it that pull sideways instead: each
/// trapped region, in every cavity, gets a block from the region out through the insert's side,
/// the shortest way along which nothing of the part lies beyond the mold it holds and that misses
/// the other cavities and the feed, cut out of the insert as its own body; a way clear of the
/// alignment keys (`keys`: where, and how near is too near) if there is one. At most `budget` in
/// all. The reply's entries.
#[allow(clippy::too_many_arguments)]
fn side_actions(
    o: &Options,
    local: &Mesh,
    survey: &Survey,
    locked: &[(plan::Undercut, f64, f64)],
    blk: &Bounds,
    lay: &Layout,
    budget: usize,
    keys: (&[(f64, f64)], f64),
    cavity: &str,
    core: &str,
    notes: &mut Vec<String>,
) -> Result<Vec<Value>, PluginError> {
    let f = o.frame;
    let n = lay.count();
    let per_cavity = (budget / n).max(1);
    let regions = layout::trapped(&survey.grid, locked, per_cavity);
    let tol = 1e-3 * survey.grid.bounds.size(2).max(1.0);
    let mut out = Vec::new();
    let cell = (survey.grid.bounds.size(0) / survey.grid.n as f64, survey.grid.bounds.size(1) / survey.grid.n as f64);
    let reach_w = (0.02 * survey.grid.bounds.size(2)).max(0.5);
    let mut made = 0;
    for t in &regions {
        let b = &t.bounds;
        // The ways the part itself lets this region out, the same in every cavity.
        let free: Vec<Way> = Way::ALL
            .into_iter()
            .filter(|way| {
                let a = way.axis;
                let c = 1 - a;
                let along = Mesh { points: local.points.iter().map(|p| if a == 0 { [p[1], p[2], p[0]] } else { [p[0], p[2], p[1]] }).collect(), triangles: local.triangles.clone() };
                let cols = Columns::new(&along);
                let start = if way.sign > 0.0 { b.min[a] } else { b.max[a] };
                (0..4).all(|i| {
                    (0..4).all(|j| {
                        let x = b.min[c] + (b.max[c] - b.min[c]) * (i as f64 + 0.5) / 4.0;
                        let w = b.min[2] + (b.max[2] - b.min[2]) * (j as f64 + 0.5) / 4.0;
                        layout::clear(&cols.runs(x, w), start, *way, tol)
                    })
                })
            })
            .collect();
        for (k, &(du, dv)) in lay.offsets.iter().enumerate() {
            let near = f.world(b.mid(0) + du, b.mid(1) + dv, b.mid(2)).map(plan::round);
            if made >= budget {
                notes.push(format!("no side action for the undercut near {near:?}: a run has no steps left for more"));
                continue;
            }
            // The block: the region (moved to this cavity), grown across and up and down past the
            // samples (it only ever takes insert material) but not back from where it starts,
            // then out along the way through the insert's side.
            let shape = |way: Way| {
                let a = way.axis;
                let c = 1 - a;
                let grow_c = if c == 0 { cell.0 } else { cell.1 } / 2.0;
                let mut min = [b.min[0] + du, b.min[1] + dv, b.min[2] - reach_w];
                let mut max = [b.max[0] + du, b.max[1] + dv, b.max[2] + reach_w];
                min[c] -= grow_c;
                max[c] += grow_c;
                if way.sign > 0.0 {
                    max[a] = blk.max[a] + 1.0;
                } else {
                    min[a] = blk.min[a] - 1.0;
                }
                (min, max)
            };
            let travel = |w: &Way| {
                if w.sign > 0.0 { blk.max[w.axis] - (b.max[w.axis] + [du, dv][w.axis]) } else { b.min[w.axis] + [du, dv][w.axis] - blk.min[w.axis] }
            };
            let through_key = |w: &Way| {
                let (min, max) = shape(*w);
                layout::hits(min, max, keys.0, keys.1)
            };
            // Clear of the keys first, then the shortest.
            let chosen = layout::outward(lay, k, o.gate_side).into_iter().filter(|w| free.contains(w)).min_by(|x, y| through_key(x).cmp(&through_key(y)).then(travel(x).total_cmp(&travel(y))));
            let Some(way) = chosen else {
                let why = if free.is_empty() { "nothing pulls straight out of it sideways" } else { "the ways it could pull out are taken by another cavity or the feed" };
                notes.push(format!("no side action frees the undercut near {near:?}: {why}"));
                continue;
            };
            if through_key(&way) {
                notes.push(format!("the side action for the undercut near {near:?} runs through an alignment key: turn keys off, or file that key away"));
            }
            let a = way.axis;
            let (min, max) = shape(way);
            let (p, q) = (f.world(min[0], min[1], min[2]), f.world(max[0], max[1], max[2]));
            let (wmin, wmax) = ([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])));
            let insert = if t.top { cavity } else { core };
            made += 1;
            // Working names never used as final ones (see split_follow); the intersection can
            // come out in more than one piece (scraps where the block grazes the part), named
            // after it.
            let work = format!("Slider block {made}");
            let slider = host::block(wmin, wmax, &work)?;
            let cutter = host::copy(&slider, "Slider cutter")?;
            run("solid.combine", json!({"target": slider, "tools": [insert], "operation": "intersect", "keep_tools": true}))?;
            host::cut(insert, &[&cutter])?;
            let pieces: Vec<String> = names_now()?.into_iter().filter(|n| *n == slider || n.starts_with(&format!("{slider} ("))).collect();
            if pieces.len() > 1 {
                run("solid.combine", json!({"target": slider, "tools": &pieces[1..], "operation": "join", "touching": "one_body"}))?;
            }
            let name = host::rename(&slider, &format!("Side action {made}"))?;
            host::colour(&name, SLIDER_COLOUR)?;
            let mut dir = [0.0; 3];
            dir[a] = way.sign;
            let r = plan::round;
            out.push(json!({
                "body": name, "from": if t.top { "cavity insert" } else { "core insert" }, "cavity": k + 1,
                "pulls": f.world(dir[0], dir[1], dir[2]), "travel_mm": r(b.max[a] - b.min[a] + 1.0),
                "near": near
            }));
        }
    }
    Ok(out)
}

/// Splits the block along a parting surface that follows the outline: builds the solid above it
/// (a loft through each ray's section, and a pin at the middle); with several cavities, a copy of
/// it in each cavity's pocket, and the rest of the block level at `level`. Keeps the block's
/// material inside it as the cavity insert, the rest as the core. (cavity, core) names.
fn split_follow(mold: &str, f: Frame, outline: &Outline, pockets: &[(Bounds, (f64, f64))], level: f64, blk: &Bounds) -> Result<Split, PluginError> {
    let top = blk.max[2] + 1.0;
    let (cu, cv) = outline.centre;
    // Out past the block's farthest corner from the part's middle (the block need not be centred
    // on it: a press frame is centred on the sprue), and, with several cavities, from wherever
    // each copy goes.
    let shift = pockets.iter().map(|(_, (du, dv))| du.hypot(*dv)).fold(0.0f64, f64::max);
    let far = [(blk.min[0], blk.min[1]), (blk.min[0], blk.max[1]), (blk.max[0], blk.min[1]), (blk.max[0], blk.max[1])]
        .iter()
        .map(|&(u, v)| (u - cu).hypot(v - cv))
        .fold(0.0f64, f64::max)
        + shift
        + 5.0;
    let mut sketches: Vec<Value> = Vec::with_capacity(outline.sections.len());
    for (k, s) in outline.sections.iter().enumerate() {
        step(0.6 + 0.2 * k as f32 / outline.sections.len() as f32, "Building the parting surface")?;
        let reply = run("sketch.create", json!({
            "plane": {"origin": f.world(cu, cv, 0.0), "x_dir": f.world(s.angle.cos(), s.angle.sin(), 0.0), "y_dir": f.normal()},
            "name": format!("Parting section {}", k + 1)
        }))?;
        let id = reply["sketch"].clone();
        run("sketch.line", json!({"points": outline.section(k, far, top), "closed": true}))?;
        run("sketch.finish", json!({}))?;
        sketches.push(id);
    }
    // Two lofts, each through half the sections, joined. Inside the part the surface runs
    // through the middle of each column's material, which changes smoothly from ray to ray, so the
    // loft's curves through the sections stay smooth.
    let n = sketches.len();
    let half = n / 2;
    let first: Vec<Value> = sketches[..=half].iter().map(|s| json!({"sketch": s})).collect();
    let second: Vec<Value> = sketches[half..].iter().chain(std::iter::once(&sketches[0])).map(|s| json!({"sketch": s})).collect();
    let a = host::created(&run("solid.loft", json!({"sections": first, "body_name": "Parting solid"}))?, "solid.loft")?;
    let b = host::created(&run("solid.loft", json!({"sections": second, "body_name": "Parting solid"}))?, "solid.loft")?;
    run("solid.combine", json!({"target": a, "tools": [b], "operation": "join"}))?;
    let pin_bottom = outline.centre_height();
    run("solid.cylinder", json!({
        "diameter": 2.4 * outline.r0, "height": top - pin_bottom, "base": f.world(cu, cv, pin_bottom), "axis": f.axis_name(),
        "operation": "join", "targets": [a]
    }))?;
    let splitter = if pockets.is_empty() {
        a
    } else {
        // Each cavity's copy, cut to its pocket; the rest of the block level.
        let box_of = |b: &Bounds, name: &str| {
            let (p, q) = (f.world(b.min[0], b.min[1], blk.min[2] - 2.0), f.world(b.max[0], b.max[1], top + 1.0));
            host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), name)
        };
        let mut boxes = Vec::new();
        let mut pieces = Vec::new();
        for (k, (b, (du, dv))) in pockets.iter().enumerate() {
            let piece = if k + 1 == pockets.len() {
                run("solid.move", json!({"bodies": [a], "translate": f.world(*du, *dv, 0.0)}))?;
                a.clone()
            } else {
                let reply = run("solid.move", json!({"bodies": [a], "copy": true, "translate": f.world(*du, *dv, 0.0), "body_name": "Parting piece"}))?;
                host::created(&reply, "solid.move")?
            };
            let pocket = box_of(b, "Pocket")?;
            run("solid.combine", json!({"target": piece, "tools": [pocket], "operation": "intersect", "keep_tools": true}))?;
            boxes.push(pocket);
            pieces.push(piece);
        }
        let flat = {
            let (p, q) = (f.world(blk.min[0] - 1.0, blk.min[1] - 1.0, level), f.world(blk.max[0] + 1.0, blk.max[1] + 1.0, top + 1.0));
            host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), "Parting level")?
        };
        host::cut(&flat, &boxes.iter().map(String::as_str).collect::<Vec<_>>())?;
        run("solid.combine", json!({"target": flat, "tools": pieces, "operation": "join", "touching": "one_body"}))?;
        flat
    };
    // A trial split first: where the surface, read between two rays, crosses a corner of open
    // space inside the part, it leaves a sliver of one side under the part, cut off from the rest
    // of that side: it belongs to the other side, which is all round it. If there are any, the
    // splitter is reshaped (cavity-side slivers cut out of it, core-side ones joined to it) and
    // the block split again, so each insert comes out in one piece and is built by its own steps.
    // Working names are never final ones: SolidCraft misnames a body renamed to the name of one
    // that a later step took away (it comes out "Body1").
    // The splitter was built from section sketches and lofts, which would clutter the design (and
    // a plugin's sketches can't be hidden): make it a plain solid first, which takes them with it.
    // Nothing else is built from them, so the inserts keep their own steps.
    run("body.remove_history", json!({"body": splitter}))?;
    let (cavity_pieces, core_pieces) = trial(mold, &splitter)?;
    let (cavity, core) = if cavity_pieces.len() == 1 && core_pieces.len() == 1 {
        run("solid.remove", json!({"bodies": [mold, &splitter]}))?;
        (cavity_pieces[0].clone(), core_pieces[0].clone())
    } else {
        if cavity_pieces.len() > 1 {
            run("solid.combine", json!({"target": splitter, "tools": &cavity_pieces[1..], "operation": "cut"}))?;
        }
        if core_pieces.len() > 1 {
            run("solid.combine", json!({"target": splitter, "tools": &core_pieces[1..], "operation": "join", "touching": "one_body"}))?;
        }
        run("solid.remove", json!({"bodies": [&cavity_pieces[0], &core_pieces[0]]}))?;
        let cavity = host::copy(mold, "Cavity side")?;
        run("solid.combine", json!({"target": cavity, "tools": [splitter], "operation": "intersect", "keep_tools": true}))?;
        host::cut(mold, &[&splitter])?;
        (cavity, mold.to_string())
    };
    Ok(Split { cavity, core })
}

/// Splits copies of the block by the splitter (which it keeps): the cavity side's pieces and the
/// core side's, each largest first.
fn trial(mold: &str, splitter: &str) -> Result<(Vec<String>, Vec<String>), PluginError> {
    let before: Vec<String> = names_now()?;
    let up = host::copy(mold, "Trial cavity side")?;
    run("solid.combine", json!({"target": up, "tools": [splitter], "operation": "intersect", "keep_tools": true}))?;
    let down = host::copy(mold, "Trial core side")?;
    run("solid.combine", json!({"target": down, "tools": [splitter], "operation": "cut", "keep_tools": true}))?;
    let pieces = run("inspect.measure", json!({"summary": true}))?;
    let new: Vec<(String, f64)> = pieces["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((b["name"].as_str()?.to_string(), b["volume_mm3"].as_f64().unwrap_or(0.0))))
        .filter(|(n, _)| !before.contains(n))
        .collect();
    let side = |prefix: &str| {
        let mut v: Vec<(String, f64)> = new.iter().filter(|(n, _)| n == prefix || n.starts_with(&format!("{prefix} ("))).cloned().collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.into_iter().map(|x| x.0).collect::<Vec<_>>()
    };
    let (ups, downs) = (side(&up), side(&down));
    if ups.is_empty() || downs.is_empty() {
        return Err(PluginError::Trap("the split left no core or no cavity insert".into()));
    }
    Ok((ups, downs))
}

/// The block split in two.
struct Split {
    cavity: String,
    core: String,
}

fn names_now() -> Result<Vec<String>, PluginError> {
    let m = run("inspect.measure", json!({"names_only": true}))?;
    Ok(m["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().or_else(|| b.as_str()).map(str::to_string)).collect())
}
