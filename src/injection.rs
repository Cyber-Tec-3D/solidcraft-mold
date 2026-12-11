//! An injection mold's core and cavity inserts: the block around the part split into the cavity
//! (A) side, which the plastic comes in through, and the core (B) side, which the part is pushed
//! off by ejector pins.
//!
//! The split follows the part's outline (see [`crate::parting`]), or is a flat plane. Then:
//! - the feed: a tapered sprue from the top of the cavity insert down to the parting surface, a
//!   cold-slug well under it, a round runner along the parting surface and a thin edge gate into
//!   the part on its -u side; or a direct sprue straight down into the part's top;
//! - ejector pin holes up through the core insert to the part's underside, spread out;
//! - cooling channels: straight holes across each insert, clear of the part;
//! - alignment keys and bolt holes, as the casting mold's;
//! - the draft check (faces too square to the pull) and the undercut check.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh, reach};
use crate::parting::{Outline, Walls};
use crate::plan::{self, Bounds, Frame, Parting, Side};
use crate::survey::{self, Survey};
use serde_json::{Value, json};

const GRID: usize = 32;
/// Rays for a parting surface that follows the outline: one section each, three calls each.
const RAYS: usize = 36;
const SAMPLES: usize = 28;
const OVERLAP: f64 = 0.2;
const CAVITY_COLOUR: &str = "#d9534f";
const CORE_COLOUR: &str = "#5bc0de";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Edge,
    Direct,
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
    pub gate: Gate,
    pub sprue: f64,
    pub runner: f64,
    pub runner_length: f64,
    pub gate_width: f64,
    pub gate_thickness: f64,
    pub ejectors: usize,
    pub ejector_diameter: f64,
    pub cooling: Option<f64>,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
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
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            frame: casting::frame(p)?,
            flat,
            walls: match p.get("walls").and_then(Value::as_str).unwrap_or("middle") {
                "middle" => Walls::Middle,
                "bottom" => Walls::Bottom,
                "top" => Walls::Top,
                other => return Err(invalid("walls", format!("`{other}` is not middle, bottom or top"))),
            },
            wall: positive(p, "wall", 15.0)?,
            shrink: casting::shrink(p, 0.5)?,
            gate,
            sprue: positive(p, "sprue_diameter", 3.5)?,
            runner: positive(p, "runner_diameter", 4.0)?,
            runner_length: positive(p, "runner_length", 8.0)?,
            gate_width: positive(p, "gate_width", 3.0)?,
            gate_thickness: positive(p, "gate_thickness", 1.0)?,
            ejectors: ejectors as usize,
            ejector_diameter: positive(p, "ejector_diameter", 3.0)?,
            cooling: if flag(p, "cooling", true) { Some(positive(p, "cooling_diameter", 6.0)?) } else { None },
            keys: casting::keys(p, true)?,
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 5.5)?) } else { None },
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// The parting surface: flat at a height, or following the outline.
enum Surface {
    Flat(f64),
    Follow(Outline),
}

impl Surface {
    fn at(&self, u: f64, v: f64) -> f64 {
        match self {
            Surface::Flat(h) => *h,
            Surface::Follow(o) => o.height_at(u, v),
        }
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
    let parts = host::parts(&o.body, false)?;
    step(0.0, "Reading the part")?;
    let prepared = casting::prepare(&parts, o.shrink)?;
    let part = &prepared[0];
    let local = part.mesh.local(f);
    let bounds = casting::local_bounds(&prepared, f);
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));

    step(0.1, "Finding the parting surface")?;
    let survey = Survey::new(&local, bounds, GRID);
    let surface = match &o.flat {
        Some((parting, face)) => Surface::Flat(casting::flat_height(*parting, face, f, &survey)?),
        None => Surface::Follow(Outline::follow(&local, RAYS, SAMPLES, o.walls).map_err(|e| PluginError::Unsupported(e.to_string()))?),
    };
    let mut notes: Vec<String> = Vec::new();

    step(0.2, "Cutting the cavity")?;
    let blk = plan::block(&bounds, o.wall);
    let corners = (f.world(blk.min[0], blk.min[1], blk.min[2]), f.world(blk.max[0], blk.max[1], blk.max[2]));
    let (wmin, wmax) = ([0, 1, 2].map(|i| corners.0[i].min(corners.1[i])), [0, 1, 2].map(|i| corners.0[i].max(corners.1[i])));
    let mold = host::block(wmin, wmax, "Mold")?;
    host::cut(&mold, &[&part.cavity])?;

    step(0.3, "Cutting the sprue, runner and gate")?;
    let feed = match o.gate {
        Gate::Edge => edge_gate(&mold, o, &local, &bounds, &blk, &surface)?,
        Gate::Direct => direct_gate(&mold, o, &survey, &blk)?,
    };

    step(0.4, "Cutting the cooling channels and bolt holes")?;
    let mut cooling_lines: Vec<f64> = Vec::new();
    if let Some(d) = o.cooling {
        cooling_lines = cooling(&mold, o, d, &bounds, &blk, &feed, &mut notes)?;
    }
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&mold, f, &bounds, &blk, o.wall, d)?,
        None => 0,
    };

    step(0.5, "Cutting the ejector pin holes")?;
    let ejectors = ejector_holes(&mold, o, &survey, &blk, &cooling_lines, &feed)?;
    if ejectors.len() < o.ejectors {
        notes.push(format!("{} of {} ejector pins: the part's underside has no more room for them", ejectors.len(), o.ejectors));
    }

    step(0.6, "Splitting core from cavity")?;
    let (cavity, core) = match &surface {
        Surface::Flat(h) => {
            let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, *h), "normal": f.normal()}}))?;
            let other = host::created(&reply, "solid.split_body")?;
            let bx = host::boxes(&[&mold, &other])?;
            if f.local(bx[0].0)[2] > f.local(bx[1].0)[2] { (mold, other) } else { (other, mold) }
        }
        Surface::Follow(outline) => split_follow(&mold, f, outline, &blk)?,
    };
    let cavity = host::rename(&cavity, "Cavity insert")?;
    let core = host::rename(&core, "Core insert")?;
    host::ensure(&[&cavity, &core])?;

    let key_at = o.keys.map(|_| plan::key_positions(&bounds, o.wall, Side::Low)).unwrap_or_default();
    if let Some((d, clearance)) = o.keys {
        step(0.9, "Adding the alignment keys")?;
        features::keys(&cavity, &core, f, &key_at, |u, v| surface.at(u, v), d, clearance)?;
    }

    // The undercuts, read off the inserts as made (before any laying out): in each column, no
    // part above the cavity insert's lowest point, none below the core insert's highest.
    step(0.95, "Checking the inserts pull off")?;
    let inserts = [host::part_mesh_any(&cavity)?.local(f), host::part_mesh_any(&core)?.local(f)];
    let undercuts = survey.locked_by(&inserts[0], &inserts[1]);
    if matches!(surface, Surface::Follow(_)) {
        // The split was built with 36 section sketches and two lofts, which would clutter the
        // design (and its sketches can't be hidden from a plugin): keep the inserts as plain
        // solids, which takes those with them. The part's own features stay.
        step(0.97, "Tidying up")?;
        run("body.remove_history", json!({"body": cavity}))?;
        run("body.remove_history", json!({"body": core}))?;
    }

    host::colour(&cavity, CAVITY_COLOUR)?;
    host::colour(&core, CORE_COLOUR)?;
    if o.hide_part {
        host::hide(&[&part.part])?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    let pivot = match &surface {
        Surface::Flat(h) => *h,
        Surface::Follow(outline) => {
            let (lo, hi) = outline.span();
            (lo + hi) / 2.0
        }
    };
    if o.lay_out {
        features::lay_out(&cavity, f, &blk, pivot)?;
    }
    step(1.0, "Done")?;

    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    notes.extend(undercut_note.map(|n| n.replace("a rigid casting would lock in the mold there", "the part would lock in the mold there").replace("Cast in a flexible material, try", "Add a side action (slider) or lifter there, try")));
    let (draft_reply, draft_note) = features::draft_report(&part.mesh, f, o.draft);
    notes.extend(draft_note);
    let r = plan::round;
    let parting_reply = match &surface {
        Surface::Flat(h) => json!({"kind": "flat", "origin": f.world(r(uc), r(vc), r(*h)).map(r), "normal": f.normal()}),
        Surface::Follow(outline) => {
            let (lo, hi) = outline.span();
            json!({"kind": "follows the outline", "from": r(lo), "to": r(hi), "along": f.axis_name()})
        }
    };
    Ok(json!({
        "part": part.part,
        "inserts": {"cavity": cavity, "core": core},
        "opens_along": f.axis_name(),
        "parting": parting_reply,
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "shrink_percent": o.shrink,
        "feed": feed.reply,
        "ejector_pins": ejectors.len(),
        "cooling_channels": cooling_lines.len() * 2,
        "keys": key_at.len(),
        "bolt_holes": bolt_holes,
        "draft": draft_reply,
        "undercuts": undercut_reply,
        "notes": notes,
    }))
}

/// What the feed took up: where its sprue is (u, v), and the reply.
struct Feed {
    sprue: (f64, f64),
    /// The runner and gate run along v = this from the sprue to the part (edge gate).
    runner_v: Option<f64>,
    reply: Value,
}

/// A tapered sprue (narrow at the nozzle on top, wider at the parting surface so it pulls out),
/// a cold-slug well under it, a runner along -u at the parting height, and a thin edge gate into
/// the part where it reaches farthest along -u.
fn edge_gate(mold: &str, o: &Options, local: &Mesh, bounds: &Bounds, blk: &Bounds, surface: &Surface) -> Result<Feed, PluginError> {
    let f = o.frame;
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));
    let eps = 0.005 * bounds.size(0).max(bounds.size(1));
    let h = match surface {
        Surface::Flat(h) => *h,
        // Out along -u the surface is level: the runner lies on it.
        Surface::Follow(_) => {
            let (r, ..) = reach(local, (uc, vc), std::f64::consts::PI, eps).ok_or_else(|| PluginError::Unsupported("the part has no -u side".into()))?;
            surface.at(uc - r - 1.0, vc)
        }
    };
    // Where the part's -u side is at that height: a line along u, from -u, at (vc, h).
    let along_u = Mesh { points: local.points.iter().map(|p| [p[1], p[2], p[0]]).collect(), triangles: local.triangles.clone() };
    let first = Columns::new(&along_u).runs(vc, h).first().map(|r| r.0);
    let Some(edge_u) = first else {
        return Err(PluginError::Unsupported(
            "the parting surface does not meet the part's middle on its -u side, so an edge gate there would feed nothing: use a direct gate, or another parting".into(),
        ));
    };
    let r = uc - edge_u;
    let edge = uc - r;
    let land = 1.5;
    let gate_lo = f.world(edge - land, vc - o.gate_width / 2.0, h - o.gate_thickness / 2.0);
    let gate_hi = f.world(edge + 0.5, vc + o.gate_width / 2.0, h + o.gate_thickness / 2.0);
    let (gmin, gmax) = ([0, 1, 2].map(|i| gate_lo[i].min(gate_hi[i])), [0, 1, 2].map(|i| gate_lo[i].max(gate_hi[i])));
    let gate = host::block(gmin, gmax, "Gate")?;
    host::cut(mold, &[&gate])?;
    let sprue_u = edge - land - o.runner_length;
    let top = blk.max[2];
    // 1.5° a side of taper, and at least as wide as the runner where they meet.
    let r_top = o.sprue / 2.0;
    let r_bottom = (r_top + (top - h) * 1.5f64.to_radians().tan()).max(o.runner / 2.0 + 0.5);
    if sprue_u - r_bottom < blk.min[0] + 2.0 {
        let need = o.wall + (blk.min[0] + 2.0 - (sprue_u - r_bottom));
        return Err(invalid("wall", format!("the sprue and runner don't fit in a {} mm wall: make it at least {} mm, or shorten the runner", plan::round(o.wall), plan::round(need.ceil()))));
    }
    run("solid.cylinder", json!({
        "diameter": o.runner, "height": o.runner_length + 0.5, "base": f.world(sprue_u, vc, h), "axis": f.u_axis(),
        "operation": "cut", "targets": [mold]
    }))?;
    run("solid.cone", json!({
        "radius": r_bottom, "top_radius": r_top, "height": top + 1.0 - h, "base": f.world(sprue_u, vc, h), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    // The cold-slug well: catches the first, cooled plastic below the sprue.
    run("solid.cylinder", json!({
        "diameter": 2.0 * r_bottom, "height": 1.5 * 2.0 * r_bottom, "base": f.world(sprue_u, vc, h - 1.5 * 2.0 * r_bottom), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    let r = plan::round;
    Ok(Feed {
        sprue: (sprue_u, vc),
        runner_v: Some(vc),
        reply: json!({
            "gate": "edge", "sprue_at": f.world(sprue_u, vc, top).map(r), "sprue_diameter_top": r(2.0 * r_top),
            "sprue_diameter_bottom": r(2.0 * r_bottom), "runner_diameter": o.runner, "runner_length": o.runner_length,
            "gate_mm": [o.gate_width, o.gate_thickness, land], "gate_at": f.world(edge, vc, h).map(r)
        }),
    })
}

/// A tapered sprue straight down into the part's highest point nearest its middle.
fn direct_gate(mold: &str, o: &Options, survey: &Survey, blk: &Bounds) -> Result<Feed, PluginError> {
    let f = o.frame;
    let tops = survey.tops();
    let middle = (survey.grid.bounds.mid(0), survey.grid.bounds.mid(1));
    let c = plan::spout_column(&survey.grid, &tops, middle).ok_or_else(|| PluginError::Unsupported("no top found on the part for a direct gate".into()))?;
    let (u, v) = survey.grid.column(c);
    let start = tops[c].unwrap_or(survey.grid.bounds.max[2]) - OVERLAP;
    let top = blk.max[2];
    let r_top = o.sprue / 2.0;
    let r_bottom = r_top + (top - start) * 1.5f64.to_radians().tan();
    run("solid.cone", json!({
        "radius": r_bottom, "top_radius": r_top, "height": top + 1.0 - start, "base": f.world(u, v, start), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    let r = plan::round;
    Ok(Feed {
        sprue: (u, v),
        runner_v: None,
        reply: json!({"gate": "direct", "sprue_at": f.world(u, v, top).map(r), "sprue_diameter_top": r(2.0 * r_top), "sprue_diameter_bottom": r(2.0 * r_bottom)}),
    })
}

/// Two straight channels across each insert along u, one cooling-hole diameter (at least 8 mm)
/// clear of the part's top and bottom, and clear of the sprue; the v of each line.
fn cooling(mold: &str, o: &Options, d: f64, bounds: &Bounds, blk: &Bounds, feed: &Feed, notes: &mut Vec<String>) -> Result<Vec<f64>, PluginError> {
    let f = o.frame;
    let gap = d.max(8.0);
    let above = bounds.max[2] + gap;
    let below = bounds.min[2] - gap;
    let room = d / 2.0 + 2.0;
    if above > blk.max[2] - room || below < blk.min[2] + room {
        let need = gap + d / 2.0 + 2.0;
        notes.push(format!("no cooling channels: the wall leaves no room above and below the part; make it at least {} mm", plan::round(need.ceil())));
        return Ok(Vec::new());
    }
    // Along u, above and below the part, either side of the sprue's line (they need not be over
    // the part, only near it), inside the block and clear of the corner bolt holes.
    let w = bounds.size(1);
    let sprue_r = o.sprue.max(o.runner) / 2.0 + 1.0;
    let off = (w / 4.0).max(sprue_r + d / 2.0 + 1.6);
    let edge = d / 2.0 + 2.0;
    let bolt_lines = [bounds.min[1] - o.wall / 2.0, bounds.max[1] + o.wall / 2.0];
    let bolt_r = o.bolts.map_or(0.0, |b| b / 2.0);
    let mut lines: Vec<f64> = vec![feed.sprue.1 - off, feed.sprue.1 + off];
    lines.retain(|&v| {
        v > blk.min[1] + edge && v < blk.max[1] - edge && bolt_lines.iter().all(|&b| o.bolts.is_none() || (v - b).abs() > bolt_r + d / 2.0 + 1.5)
    });
    if lines.is_empty() {
        notes.push("no cooling channels: no room for them beside the sprue inside the block; make the wall thicker".into());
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

/// Ejector pin holes from the bottom of the core insert up to the part's underside: where there
/// is part all round the pin, clear of the cooling channels and the runner, spread out.
fn ejector_holes(mold: &str, o: &Options, survey: &Survey, blk: &Bounds, cooling: &[f64], feed: &Feed) -> Result<Vec<usize>, PluginError> {
    if o.ejectors == 0 {
        return Ok(Vec::new());
    }
    let f = o.frame;
    let d = o.ejector_diameter;
    let bottoms = survey.bottoms();
    let clear_cooling = o.cooling.unwrap_or(0.0) / 2.0 + d / 2.0 + 1.5;
    let allowed: Vec<usize> = (0..survey.grid.columns())
        .filter(|&c| bottoms[c].is_some() && survey.solid_around(c, d / 2.0 + 1.0))
        // Under the part only, so never in the runner's way (it stops at the part's edge); but
        // clear of the cooling channels that cross under it, and of a direct sprue's line.
        .filter(|&c| {
            let (u, v) = survey.grid.column(c);
            cooling.iter().all(|&line| (v - line).abs() > clear_cooling)
                && (feed.runner_v.is_some() || ((u - feed.sprue.0).powi(2) + (v - feed.sprue.1).powi(2)).sqrt() > d)
        })
        .collect();
    let middle = (survey.grid.bounds.mid(0), survey.grid.bounds.mid(1));
    let picks = survey::spread(&survey.grid, &allowed, o.ejectors, middle);
    for &c in &picks {
        let (u, v) = survey.grid.column(c);
        let end = bottoms[c].unwrap_or(0.0) + OVERLAP;
        run("solid.cylinder", json!({
            "diameter": d, "height": end - (blk.min[2] - 1.0), "base": f.world(u, v, blk.min[2] - 1.0), "axis": f.axis_name(),
            "operation": "cut", "targets": [mold]
        }))?;
    }
    Ok(picks)
}

/// Splits the block along a parting surface that follows the outline: builds the solid above it
/// (a loft through each ray's section, and a pin at the middle), keeps the block's material
/// inside it as the cavity insert and the rest as the core. (cavity, core) names.
fn split_follow(mold: &str, f: Frame, outline: &Outline, blk: &Bounds) -> Result<(String, String), PluginError> {
    let far = (blk.size(0).hypot(blk.size(1))) / 2.0 + blk.size(0).max(blk.size(1)) * 0.1 + 5.0;
    let top = blk.max[2] + 1.0;
    let (cu, cv) = outline.centre;
    let mut sketches: Vec<Value> = Vec::with_capacity(outline.sections.len());
    for (k, s) in outline.sections.iter().enumerate() {
        step(0.6 + 0.25 * k as f32 / outline.sections.len() as f32, "Building the parting surface")?;
        let reply = run("sketch.create", json!({
            "plane": {"origin": f.world(cu, cv, 0.0), "x_dir": f.world(s.angle.cos(), s.angle.sin(), 0.0), "y_dir": f.normal()},
            "name": format!("Parting section {}", k + 1)
        }))?;
        let id = reply["sketch"].clone();
        run("sketch.line", json!({"points": outline.section(k, far, top), "closed": true}))?;
        run("sketch.finish", json!({}))?;
        sketches.push(id);
    }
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
    let before: Vec<String> = names_now()?;
    // A working name, never a final one: SolidCraft misnames a body renamed to the name of one
    // that a join took away (it comes out "Body1"), and the slivers below can be named after it.
    let cavity = host::copy(mold, "Cavity side")?;
    run("solid.combine", json!({"target": cavity, "tools": [a], "operation": "intersect", "keep_tools": true}))?;
    host::cut(mold, &[&a])?;
    // Where the surface, read between two rays, crosses a corner of open space inside the part,
    // the split leaves a sliver of one insert under the part, cut off from the rest of it: it
    // belongs to the other insert, which is all round it. Give each sliver to the other insert.
    let pieces = run("inspect.measure", json!({"summary": true}))?;
    let new: Vec<(String, f64)> = pieces["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((b["name"].as_str()?.to_string(), b["volume_mm3"].as_f64().unwrap_or(0.0))))
        .filter(|(n, _)| !before.contains(n) || n == mold)
        .collect();
    let side = |prefix: &str| {
        let mut v: Vec<(String, f64)> = new.iter().filter(|(n, _)| n == prefix || n.starts_with(&format!("{prefix} ("))).cloned().collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    };
    let cavities = side(&cavity);
    let cores = side(mold);
    let (Some(main_cavity), Some(main_core)) = (cavities.first().map(|c| c.0.clone()), cores.first().map(|c| c.0.clone())) else {
        return Err(PluginError::Trap("the split left no core or no cavity insert".into()));
    };
    let cavity_slivers: Vec<&str> = cavities[1..].iter().map(|c| c.0.as_str()).collect();
    let core_slivers: Vec<&str> = cores[1..].iter().map(|c| c.0.as_str()).collect();
    if !cavity_slivers.is_empty() {
        run("solid.combine", json!({"target": main_core, "tools": cavity_slivers, "operation": "join", "touching": "one_body"}))?;
    }
    if !core_slivers.is_empty() {
        run("solid.combine", json!({"target": main_cavity, "tools": core_slivers, "operation": "join", "touching": "one_body"}))?;
    }
    let (cavity, mold) = (main_cavity, main_core);
    Ok((cavity, mold))
}

fn names_now() -> Result<Vec<String>, PluginError> {
    let m = run("inspect.measure", json!({"names_only": true}))?;
    Ok(m["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().or_else(|| b.as_str()).map(str::to_string)).collect())
}
