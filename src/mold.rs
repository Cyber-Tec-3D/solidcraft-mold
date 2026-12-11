//! The casting mold, built with SolidCraft's commands from the layout [`crate::plan`] works out.

use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::{commands, control};
use crate::invalid;
use crate::plan::{self, Bounds, Frame, Grid, Parting};
use serde_json::{Value, json};

/// Columns sampled across the part, each way: 16 by 16 is 256 points, one host call per height.
const GRID: usize = 16;
/// Heights sampled along the pull direction to find the widest section.
const HEIGHTS: usize = 24;
/// Halvings that find each column's top between two sample heights.
const REFINE: usize = 7;
/// How far below a high point the spout and vents start, so they open into the cavity.
const OVERLAP: f64 = 0.2;
/// Room between the halves when they are laid out for printing.
const LAYOUT_GAP: f64 = 10.0;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";

/// What the dialog asks for.
#[derive(Clone, Debug)]
pub struct Options {
    pub body: Option<String>,
    pub frame: Frame,
    pub parting: Parting,
    pub wall: f64,
    pub shrink: f64,
    /// Diameter and clearance.
    pub keys: Option<(f64, f64)>,
    pub spout: Option<f64>,
    pub vents: usize,
    pub vent_diameter: f64,
    pub bolts: Option<f64>,
    pub hide_part: bool,
    pub lay_out: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let num = |k: &str, d: f64| p.get(k).and_then(Value::as_f64).unwrap_or(d);
        let flag = |k: &str, d: bool| p.get(k).and_then(Value::as_bool).unwrap_or(d);
        let positive = |k: &str, d: f64| {
            let x = num(k, d);
            if x.is_finite() && x > 0.0 { Ok(x) } else { Err(invalid(k, "must be more than 0")) }
        };
        let body = match p.get("body") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Array(items)) => match items.as_slice() {
                [] => None,
                [item] => Some(
                    item.get("name")
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                        .ok_or_else(|| invalid("body", "pick a body"))?
                        .to_string(),
                ),
                _ => return Err(invalid("body", "pick one body")),
            },
            Some(_) => return Err(invalid("body", "pick a body")),
        };
        let frame = match p.get("pull").and_then(Value::as_str).unwrap_or("Z") {
            "X" => Frame::new(0),
            "Y" => Frame::new(1),
            "Z" => Frame::new(2),
            other => return Err(invalid("pull", format!("`{other}` is not X, Y or Z"))),
        };
        let parting = match p.get("parting").and_then(Value::as_str).unwrap_or("widest") {
            "widest" => Parting::Widest,
            "middle" => Parting::Middle,
            "height" => Parting::Height(num("parting_height", 10.0)),
            other => return Err(invalid("parting", format!("`{other}` is not widest, middle or height"))),
        };
        let wall = positive("wall", 12.0)?;
        let shrink = num("shrink", 0.0);
        if !(0.0..=10.0).contains(&shrink) {
            return Err(invalid("shrink", "must be between 0 and 10 %"));
        }
        let keys = if flag("keys", true) {
            let clearance = num("key_clearance", 0.2);
            if !(0.0..=2.0).contains(&clearance) {
                return Err(invalid("key_clearance", "must be between 0 and 2 mm"));
            }
            Some((positive("key_diameter", 6.0)?, clearance))
        } else {
            None
        };
        let spout = if flag("spout", true) { Some(positive("spout_diameter", 8.0)?) } else { None };
        let vents = p.get("vents").and_then(Value::as_u64).unwrap_or(2);
        if vents > 8 {
            return Err(invalid("vents", "at most 8"));
        }
        let vent_diameter = positive("vent_diameter", 2.0)?;
        let bolts = if flag("bolts", true) { Some(positive("bolt_diameter", 3.4)?) } else { None };
        Ok(Options {
            body,
            frame,
            parting,
            wall,
            shrink,
            keys,
            spout,
            vents: vents as usize,
            vent_diameter,
            bolts,
            hide_part: flag("hide_part", true),
            lay_out: flag("lay_out", false),
        })
    }
}

fn run(command: &str, args: Value) -> Result<Value, PluginError> {
    let reply = commands::run(command, &args.to_string())?;
    serde_json::from_str(&reply).map_err(|e| PluginError::Trap(format!("{command} replied with something that is not JSON: {e}")))
}

fn step(fraction: f32, message: &str) -> Result<(), PluginError> {
    if control::cancelled() {
        return Err(PluginError::Cancelled);
    }
    control::progress(fraction, message);
    Ok(())
}

/// The body the command made, by the name its reply gives it.
fn created(reply: &Value, command: &str) -> Result<String, PluginError> {
    reply["created_bodies"][0]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| PluginError::Trap(format!("{command} made no new body")))
}

fn triple(v: &Value) -> Option<[f64; 3]> {
    Some([v.get(0)?.as_f64()?, v.get(1)?.as_f64()?, v.get(2)?.as_f64()?])
}

/// The world box of each named body.
fn boxes(bodies: &[&str]) -> Result<Vec<([f64; 3], [f64; 3])>, PluginError> {
    let m = run("inspect.measure", json!({"bodies": bodies}))?;
    bodies
        .iter()
        .map(|name| {
            let b = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name);
            b.and_then(|b| Some((triple(&b["bbox"]["min"])?, triple(&b["bbox"]["max"])?)))
                .ok_or_else(|| PluginError::Trap(format!("`{name}` could not be measured")))
        })
        .collect()
}

/// Which of `points` are in the body's material (on its surface counts as in).
fn classify(body: &str, points: &[[f64; 3]]) -> Result<Vec<bool>, PluginError> {
    let mut out = Vec::with_capacity(points.len());
    for chunk in points.chunks(256) {
        let r = run("inspect.classify_points", json!({"body": body, "points": chunk}))?;
        let results = r["results"].as_array().ok_or_else(|| PluginError::Trap("inspect.classify_points gave no results".into()))?;
        out.extend(results.iter().map(|x| x["class"] != "outside"));
    }
    Ok(out)
}

/// The part's body: the one picked, else the design's only body.
fn part(options: &Options) -> Result<String, PluginError> {
    if let Some(b) = &options.body {
        return Ok(b.clone());
    }
    let m = run("inspect.measure", json!({"names_only": true}))?;
    let names: Vec<String> = m["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().or_else(|| b.as_str()).map(str::to_string)).collect();
    match names.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(PluginError::Unsupported("the design has no body to make a mold of".into())),
        _ => Err(invalid("body", "the design has several bodies: pick the part to make a mold of")),
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
    let part = part(o)?;
    step(0.0, "Measuring the part")?;
    let measured = run("inspect.measure", json!({"bodies": [part]}))?;
    let body = measured["bodies"].as_array().and_then(|b| b.first()).ok_or_else(|| invalid("body", format!("there is no body `{part}`")))?;
    if body["closed"] != true || body["volume_mm3"].as_f64().is_none_or(|v| v <= 0.0) {
        return Err(PluginError::Unsupported(format!("`{part}` is not a closed solid, so it has no inside to cast: close it up (or thicken it) first")));
    }
    let (wmin, wmax) = (triple(&body["bbox"]["min"]), triple(&body["bbox"]["max"]));
    let (Some(wmin), Some(wmax)) = (wmin, wmax) else {
        return Err(PluginError::Trap(format!("`{part}` has no size")));
    };

    // 1. The cavity: a copy of the part, grown by the shrink allowance about its middle.
    let reply = run("solid.move", json!({"bodies": [part], "copy": true, "body_name": "Mold cavity"}))?;
    let cavity = created(&reply, "solid.move")?;
    let factor = 1.0 + o.shrink / 100.0;
    let centre = [0, 1, 2].map(|i| (wmin[i] + wmax[i]) / 2.0);
    if o.shrink > 0.0 {
        run("solid.scale", json!({"bodies": [cavity], "factor": factor, "origin": centre}))?;
    }
    let grown = |p: [f64; 3]| [0, 1, 2].map(|i| centre[i] + (p[i] - centre[i]) * factor);
    let bounds = Bounds::from_world(f, grown(wmin), grown(wmax));

    // 2. Sample the cavity: which columns hold material at each height.
    let grid = Grid { n: GRID, bounds };
    let heights = plan::sample_heights(&bounds, HEIGHTS);
    let mut inside = Vec::with_capacity(HEIGHTS);
    for (k, &h) in heights.iter().enumerate() {
        step(0.05 + 0.4 * k as f32 / HEIGHTS as f32, "Finding the parting plane")?;
        let points: Vec<[f64; 3]> = (0..grid.columns()).map(|c| grid.column(c)).map(|(u, v)| f.world(u, v, h)).collect();
        inside.push(classify(&cavity, &points)?);
    }
    let counts: Vec<usize> = inside.iter().map(|row| row.iter().filter(|x| **x).count()).collect();
    let parting = plan::parting_height(o.parting, &bounds, &heights, &counts).map_err(|e| invalid("parting_height", e))?;
    let undercuts = plan::undercuts(&inside, &heights, parting, grid.columns());

    // Each column's top, to within a slice / 2^REFINE: where the spout and vents start.
    let top_k = plan::top_samples(&inside, grid.columns());
    let mut tops: Vec<Option<f64>> = top_k.iter().map(|k| k.map(|k| heights[k])).collect();
    let mut above: Vec<f64> = top_k.iter().map(|k| k.map_or(0.0, |k| heights.get(k + 1).copied().unwrap_or(bounds.max[2] + 1e-3))).collect();
    let open: Vec<usize> = (0..grid.columns()).filter(|&c| tops[c].is_some()).collect();
    if o.spout.is_some() || o.vents > 0 {
        for r in 0..REFINE {
            step(0.45 + 0.1 * r as f32 / REFINE as f32, "Finding the part's high points")?;
            let mids: Vec<f64> = open.iter().map(|&c| (tops[c].unwrap_or(0.0) + above[c]) / 2.0).collect();
            let points: Vec<[f64; 3]> = open.iter().zip(&mids).map(|(&c, &m)| {
                let (u, v) = grid.column(c);
                f.world(u, v, m)
            }).collect();
            let hit = classify(&cavity, &points)?;
            for ((&c, &m), h) in open.iter().zip(&mids).zip(hit) {
                if h { tops[c] = Some(m) } else { above[c] = m }
            }
        }
    }

    // 3. The block, and the cavity cut out of it.
    step(0.6, "Cutting the cavity")?;
    let blk = plan::block(&bounds, o.wall);
    let (bmin, bmax) = (f.world(blk.min[0], blk.min[1], blk.min[2]), f.world(blk.max[0], blk.max[1], blk.max[2]));
    let reply = run(
        "solid.box",
        json!({
            "length": bmax[0] - bmin[0], "width": bmax[1] - bmin[1], "height": bmax[2] - bmin[2],
            "corner": bmin, "body_name": "Mold"
        }),
    )?;
    let mold = created(&reply, "solid.box")?;
    run("solid.combine", json!({"target": mold, "tools": [cavity], "operation": "cut"}))?;

    // 4. Spout, vents and bolt holes, before the split, so each is one cut.
    step(0.7, "Cutting the spout, vents and bolt holes")?;
    let axis = f.axis_name();
    let mut notes: Vec<String> = Vec::new();
    let middle = (bounds.mid(0), bounds.mid(1));
    let spout_at = o.spout.and_then(|_| plan::spout_column(&grid, &tops, middle));
    let mut spout_reply = Value::Null;
    if let (Some(d), Some(c)) = (o.spout, spout_at) {
        let (u, v) = grid.column(c);
        let start = tops[c].unwrap_or(bounds.max[2]) - OVERLAP;
        run("solid.cylinder", json!({
            "diameter": d, "height": blk.max[2] + 1.0 - start, "base": f.world(u, v, start), "axis": axis,
            "operation": "cut", "targets": [mold]
        }))?;
        // A funnel at the top, twice the spout's width, no deeper than 60% of the material above
        // the part, so it never reaches the cavity.
        let depth = d.min(0.6 * (blk.max[2] - start));
        let r = d / 2.0;
        run("solid.cone", json!({
            "radius": r, "top_radius": r + r * (depth + 1.0) / depth, "height": depth + 1.0,
            "base": f.world(u, v, blk.max[2] - depth), "axis": axis, "operation": "cut", "targets": [mold]
        }))?;
        spout_reply = json!({"at": f.world(u, v, blk.max[2]), "diameter": d});
    } else if o.spout.is_some() {
        notes.push("no spout: no high point was found on the part".into());
    }
    let spacing = o.spout.unwrap_or(0.0) / 2.0 + o.vent_diameter / 2.0 + 3.0;
    let vent_cols = plan::vent_columns(&grid, &tops, spout_at, o.vents, spacing.max(o.vent_diameter + 3.0));
    for &c in &vent_cols {
        let (u, v) = grid.column(c);
        let start = tops[c].unwrap_or(bounds.max[2]) - OVERLAP;
        run("solid.cylinder", json!({
            "diameter": o.vent_diameter, "height": blk.max[2] + 1.0 - start, "base": f.world(u, v, start), "axis": axis,
            "operation": "cut", "targets": [mold]
        }))?;
    }
    if vent_cols.len() < o.vents {
        notes.push(format!("{} of {} vents: the part has no more high points far enough apart", vent_cols.len(), o.vents));
    }
    let bolt_at = o.bolts.map(|_| plan::bolt_positions(&bounds, o.wall)).unwrap_or_default();
    if let Some(d) = o.bolts {
        for &(u, v) in &bolt_at {
            run("solid.cylinder", json!({
                "diameter": d, "height": blk.size(2) + 2.0, "base": f.world(u, v, blk.min[2] - 1.0), "axis": axis,
                "operation": "cut", "targets": [mold]
            }))?;
        }
    }

    // 5. Split on the parting plane; name the halves by which side they are on.
    step(0.8, "Splitting the mold")?;
    let (uc, vc) = middle;
    let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, parting), "normal": f.normal()}}))?;
    let other = created(&reply, "solid.split_body")?;
    let b = boxes(&[&mold, &other])?;
    let (mut top, mut bottom) = if f.local(b[0].0)[2] > f.local(b[1].0)[2] { (mold, other) } else { (other, mold) };
    top = rename(&top, "Mold top")?;
    bottom = rename(&bottom, "Mold bottom")?;

    // 6. Keys: a ball on the parting plane, joined to the bottom (half of it stands proud) and cut
    // from the top with the clearance.
    let key_at = o.keys.map(|_| plan::key_positions(&bounds, o.wall)).unwrap_or_default();
    if let Some((d, clearance)) = o.keys {
        step(0.9, "Adding the registration keys")?;
        for &(u, v) in &key_at {
            let c = f.world(u, v, parting);
            run("solid.sphere", json!({"diameter": d, "center": c, "operation": "join", "targets": [bottom]}))?;
            run("solid.sphere", json!({"diameter": d + 2.0 * clearance, "center": c, "operation": "cut", "targets": [top]}))?;
        }
    }

    run("appearance.assign", json!({"bodies": [top], "color": TOP_COLOUR}))?;
    run("appearance.assign", json!({"bodies": [bottom], "color": BOTTOM_COLOUR}))?;
    if o.hide_part {
        run("browser.visibility", json!({"visible": false, "items": [part]}))?;
    }
    if o.lay_out {
        // Turn the top half over about a line along u on the parting plane, so its parting face is
        // up, then set it beside the bottom half on the same base.
        let flipped_base = 2.0 * parting - blk.max[2];
        run("solid.move", json!({
            "bodies": [top], "axis": f.u_axis(), "angle": "180 deg", "origin": f.world(uc, vc, parting),
            "translate": f.world(blk.size(0) + LAYOUT_GAP, 0.0, blk.min[2] - flipped_base)
        }))?;
    }
    step(1.0, "Done")?;

    let r = plan::round;
    let undercut_reply: Vec<Value> = [false, true]
        .into_iter()
        .filter_map(|top| {
            let here: Vec<_> = undercuts.iter().filter(|x| x.top == top).collect();
            let first = here.first()?;
            let (u, v) = grid.column(first.column);
            Some(json!({"half": if top { "top" } else { "bottom" }, "near": f.world(u, v, first.height).map(r), "columns": here.len()}))
        })
        .collect();
    if !undercut_reply.is_empty() {
        notes.push(format!(
            "the part has undercuts ({}): a rigid casting would lock in the mold there. Cast in a flexible material, try another Opens along or parting plane, or split the part",
            undercut_reply.iter().map(|x| format!("{} half near {}", x["half"].as_str().unwrap_or(""), x["near"])).collect::<Vec<_>>().join("; ")
        ));
    }
    Ok(json!({
        "part": part,
        "halves": {"top": top, "bottom": bottom},
        "opens_along": axis,
        "parting_plane": {"origin": f.world(r(uc), r(vc), r(parting)).map(r), "normal": f.normal()},
        "block_mm": [r(bmax[0] - bmin[0]), r(bmax[1] - bmin[1]), r(bmax[2] - bmin[2])],
        "shrink_percent": o.shrink,
        "keys": key_at.len(),
        "spout": spout_reply,
        "vents": vent_cols.len(),
        "bolt_holes": bolt_at.len(),
        "undercuts": undercut_reply,
        "notes": notes,
    }))
}

/// Renames a body, and gives back the name it got (`Mold top (2)` if `Mold top` is taken).
fn rename(body: &str, name: &str) -> Result<String, PluginError> {
    // `bodies` (not `body`): a taken name then gets the next free one instead of being refused.
    let reply = run("body.rename", json!({"bodies": [body], "name": name}))?;
    Ok(reply["renamed"][0]["name"].as_str().or_else(|| reply["name"].as_str()).unwrap_or(name).to_string())
}
