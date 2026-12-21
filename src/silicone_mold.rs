//! The silicone mold: a rigid mother mold that hugs the part with a layer of silicone between
//! them, so a flexible mold takes a fraction of the silicone a pour box does.
//!
//! 1. read the part and find the parting plane (the casting mold's choices);
//! 2. box the part in (the silicone layer, then the rigid wall) and cut the part out of the block
//!    with the layer as an offset: the mother mold's cavity is the part grown by the layer;
//! 3. the silicone is what is between: the cavity less the part, a body of its own (its volume
//!    says how much to mix);
//! 4. pour from the top: a pour hole and vents through the mother mold, or an open top;
//! 5. split the mother mold on the parting plane and add registration keys.
//!
//! The mother mold is the box less the offset part, built by SolidCraft's own offset, so the part
//! must be a clean solid the kernel can offset.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::injection::free_ways;
use crate::invalid;
use crate::layout::{self, Way};
use crate::mesh::Columns;
use crate::plan::{self, Bounds, Frame, Parting, Side};
use crate::survey::Survey;
use serde_json::{Value, json};

const GRID: usize = 32;
/// Columns across the part when looking for where to pour and vent.
const POUR_GRID: usize = 20;
/// How far a pour hole or vent starts inside the cavity, so it opens into it.
const INTO_CAVITY: f64 = 1.0;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";
const SILICONE_COLOUR: &str = "#9aa5b1";
const DOOR_COLOUR: &str = "#6fbf73";
const LID_COLOUR: &str = "#c58af9";
/// The lid's plate, and how far its lip reaches down into the opening, mm.
const LID_PLATE: f64 = 3.0;
const LID_LIP: f64 = 2.0;

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    /// The silicone layer's thickness, mm.
    pub silicone: f64,
    /// The mother mold's wall outside the layer, mm.
    pub shell: f64,
    pub frame: Frame,
    pub parting: Parting,
    pub parting_face: Option<(String, [f64; 3])>,
    /// No roof: the mold stands open above the part, to pour into.
    pub open_top: bool,
    /// With an open top: a lid that closes it after the pour.
    pub lid: bool,
    pub pour: f64,
    pub vents: usize,
    pub vent_diameter: f64,
    pub keys: Option<(f64, f64)>,
    /// A removable piece for each place the mother mold would lock on the part.
    pub doors: bool,
    /// The most pieces in all (the two halves and the doors).
    pub max_pieces: usize,
    /// The gap round a door in its pocket, mm, so a printed door still slides.
    pub door_gap: f64,
    pub density: f64,
    pub hide_part: bool,
    pub lay_out: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let silicone = num(p, "silicone_wall", 5.0);
        if !(3.0..=10.0).contains(&silicone) {
            return Err(invalid("silicone_wall", "must be between 3 and 10 mm"));
        }
        let shell = num(p, "shell_wall", 10.0);
        if !(shell.is_finite() && shell >= 3.0) {
            return Err(invalid("shell_wall", "must be at least 3 mm"));
        }
        let vents = p.get("vents").and_then(Value::as_u64).unwrap_or(2);
        if vents > 8 {
            return Err(invalid("vents", "at most 8"));
        }
        let (parting, parting_face) = casting::flat_parting(p, p.get("parting").and_then(Value::as_str).unwrap_or("widest"))?;
        let open_top = match p.get("top").and_then(Value::as_str).unwrap_or("closed") {
            "closed" => false,
            "open" => true,
            other => return Err(invalid("top", format!("`{other}` is not closed or open"))),
        };
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            silicone,
            shell,
            frame: casting::frame(p)?,
            parting,
            parting_face,
            open_top,
            lid: open_top && flag(p, "lid", false),
            pour: positive(p, "pour_diameter", 10.0)?,
            vents: vents as usize,
            vent_diameter: positive(p, "vent_diameter", 3.0)?,
            keys: casting::keys(p, true, 5.0, 0.2)?,
            doors: flag(p, "doors", true),
            max_pieces: p.get("max_pieces").and_then(Value::as_u64).unwrap_or(6).clamp(2, 8) as usize,
            door_gap: num(p, "door_gap", 0.3).clamp(0.0, 2.0),
            density: num(p, "density", 1.1).clamp(0.5, 3.0),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// A body's volume, mm³.
fn volume(body: &str) -> Result<f64, PluginError> {
    let m = run("inspect.measure", json!({"bodies": [body], "summary": true}))?;
    m["bodies"][0]["volume_mm3"].as_f64().ok_or_else(|| PluginError::Trap(format!("`{body}` could not be measured")))
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    plan::check_wall(o.shell, o.keys, None).map_err(|e| invalid("shell_wall", e))?;
    let parts = host::parts(&o.body, false)?;
    let before = host::names()?;
    let part = &parts[0];
    step(0.0, "Reading the part")?;
    let (min, max, _) = host::solid_box(part)?;
    let mesh = host::part_mesh(part, min, max)?;

    // The part in the pull's frame.
    let (a, b) = (f.local(min), f.local(max));
    let bounds = Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) };
    step(0.15, "Finding the parting plane")?;
    let local = mesh.local(f);
    let survey = Survey::new(&local, bounds.clone(), GRID);
    let parting = casting::flat_height(o.parting, &o.parting_face, f, &survey)?;
    let undercuts = survey.undercuts(|_, _| parting);

    // The block, in world coordinates: the layer all round, then the wall; with an open top the
    // walls stand 2 mm above the silicone's fill line.
    let grow = o.silicone + o.shell;
    let wmin = min.map(|x| x - grow);
    let mut wmax = max.map(|x| x + grow);
    let fill = max[2] + o.silicone;
    if o.open_top {
        wmax[2] = fill + 2.0;
    }

    step(0.3, "Making the mold")?;
    let mold = host::block(wmin, wmax, "Mold")?;
    run("solid.combine", json!({"target": mold, "tools": [part], "operation": "cut", "keep_tools": true, "offset": o.silicone, "offset_edges": "round"}))?;

    // The silicone: what the cavity holds beside the part.
    step(0.5, "Working out the silicone")?;
    let silicone = host::block(wmin, wmax, "Silicone")?;
    run("solid.combine", json!({"target": silicone, "tools": [mold], "operation": "cut", "keep_tools": true}))?;
    run("solid.combine", json!({"target": silicone, "tools": [part], "operation": "cut", "keep_tools": true}))?;
    let silicone_mm3 = volume(&silicone)?;

    // Pouring is by gravity: down world Z.
    step(0.6, "Cutting the pour hole and vents")?;
    let pour = Frame::new(2);
    let mut notes: Vec<String> = Vec::new();
    let mut spout = Value::Null;
    let mut vents = 0;
    if o.open_top {
        let opening = host::block([min[0] - o.silicone, min[1] - o.silicone, max[2]], [max[0] + o.silicone, max[1] + o.silicone, wmax[2] + 1.0], "Opening")?;
        host::cut(&mold, &[&opening])?;
    } else {
        let s = Survey::new(&mesh, Bounds { min, max }, POUR_GRID);
        let tops = s.tops();
        let middle = (s.grid.bounds.mid(0), s.grid.bounds.mid(1));
        let mut spout_at = None;
        match plan::spout_column(&s.grid, &tops, middle) {
            Some(c) => {
                let top_at = |(x, y): (f64, f64)| Columns::new(&mesh).runs(x, y).last().map(|r| r.1);
                let ((u, v), top) = plan::centred_spout(s.grid.column(c), tops[c], top_at(middle), middle);
                features::spout(&mold, pour, u, v, top.unwrap_or(max[2]) + o.silicone - INTO_CAVITY, wmax[2], o.pour)?;
                spout = json!({"at": pour.world(u, v, wmax[2]).map(plan::round), "diameter": o.pour});
                spout_at = Some((u, v));
            }
            None => notes.push("no pour hole: no high point was found".into()),
        }
        let spacing = (o.pour / 2.0 + o.vent_diameter / 2.0 + 3.0).max(o.vent_diameter + 3.0);
        let vent_cols = plan::vent_columns(&s.grid, &tops, spout_at, o.vents, spacing);
        for &c in &vent_cols {
            let (u, v) = s.grid.column(c);
            features::hole(&mold, pour, u, v, tops[c].unwrap_or(max[2]) + o.silicone - INTO_CAVITY, wmax[2], o.vent_diameter)?;
        }
        vents = vent_cols.len();
        if vents < o.vents {
            notes.push(format!("{vents} of {} vents: the part has no more high points far enough apart", o.vents));
        }
    }

    step(0.75, "Splitting the mold")?;
    let inner = bounds.grown(o.silicone);
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));
    let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, parting), "normal": f.normal()}}))?;
    let other = host::created(&reply, "solid.split_body")?;
    let boxes = host::boxes(&[&mold, &other])?;
    let (top, bottom) = if f.local(boxes[0].0)[2] > f.local(boxes[1].0)[2] { (mold, other) } else { (other, mold) };
    let top = host::rename(&top, "Mold top")?;
    let bottom = host::rename(&bottom, "Mold bottom")?;

    // Doors: where the mother mold would lock on the part, a piece that pulls out sideways.
    let blk = inner.grown(o.shell);
    let mut door_list: Vec<Value> = Vec::new();
    let mut door_boxes: Vec<Bounds> = Vec::new();
    if o.doors && o.max_pieces > 2 {
        step(0.8, "Cutting the doors")?;
        let locked: Vec<(plan::Undercut, f64, f64)> = undercuts
            .iter()
            .map(|u| {
                let (w0, w1) = Survey::gap(&survey.runs[u.column], u.height, u.top);
                (*u, w0, w1)
            })
            .collect();
        let regions = layout::trapped(&survey.grid, &locked, o.max_pieces - 2);
        let tol = 1e-3 * survey.grid.bounds.size(2).max(1.0);
        let cell = (survey.grid.bounds.size(0) / survey.grid.n as f64, survey.grid.bounds.size(1) / survey.grid.n as f64);
        let reach = (0.02 * survey.grid.bounds.size(2)).max(0.5);
        for t in &regions {
            let b = &t.bounds;
            let near = f.world(b.mid(0), b.mid(1), b.mid(2)).map(plan::round);
            let travel = |w: &Way| if w.sign > 0.0 { blk.max[w.axis] - b.max[w.axis] } else { b.min[w.axis] - blk.min[w.axis] };
            let Some(way) = free_ways(&local, b, tol).into_iter().min_by(|x, y| travel(x).total_cmp(&travel(y))) else {
                notes.push(format!("no door frees the undercut near {near:?}: nothing pulls straight out of it sideways"));
                continue;
            };
            // The door's box: the region and the silicone layer round it, out through the wall.
            let (a, c) = (way.axis, 1 - way.axis);
            let across = if c == 0 { cell.0 } else { cell.1 } / 2.0 + o.silicone;
            let mut lo = [b.min[0], b.min[1], b.min[2] - reach - o.silicone];
            let mut hi = [b.max[0], b.max[1], b.max[2] + reach + o.silicone];
            lo[c] -= across;
            hi[c] += across;
            if way.sign > 0.0 {
                lo[a] -= o.silicone;
                hi[a] = blk.max[a] + 1.0;
            } else {
                lo[a] = blk.min[a] - 1.0;
                hi[a] += o.silicone;
            }
            let (p, q) = (f.world(lo[0], lo[1], lo[2]), f.world(hi[0], hi[1], hi[2]));
            let boxed = host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), "Door box")?;
            let half = if t.top { &top } else { &bottom };
            let door = host::copy(half, "Door")?;
            run("solid.combine", json!({"target": door, "tools": [boxed], "operation": "intersect", "keep_tools": true}))?;
            run("solid.combine", json!({"target": half, "tools": [boxed], "operation": "cut", "offset": o.door_gap}))?;
            let door = host::rename(&door, &format!("Door {}", door_list.len() + 1))?;
            host::colour(&door, DOOR_COLOUR)?;
            let sign = if way.sign > 0.0 { "+" } else { "-" };
            door_list.push(json!({"body": door, "pulls": format!("{sign}{}", if a == 0 { "u" } else { "v" }), "near": near, "locks_mm3": plan::round(t.volume), "in": if t.top { "top half" } else { "bottom half" }}));
            door_boxes.push(Bounds { min: lo, max: hi });
        }
    }

    if let Some((d, clearance)) = o.keys {
        step(0.9, "Adding the registration keys")?;
        let reach_key = d / 2.0 + clearance + 1.0;
        let before = plan::key_positions(&inner, o.shell, Side::High);
        let key_at: Vec<(f64, f64)> = before
            .iter()
            .copied()
            .filter(|&(u, v)| !door_boxes.iter().any(|x| u > x.min[0] - reach_key && u < x.max[0] + reach_key && v > x.min[1] - reach_key && v < x.max[1] + reach_key))
            .collect();
        if key_at.len() < before.len() {
            notes.push("a key left out where a door is".into());
        }
        features::keys(&top, &bottom, f, &key_at, |_, _| parting, d, clearance)?;
    }

    // A lid for an open top: a plate over the whole block with a lip that fits the opening.
    let mut lid: Option<String> = None;
    if o.lid {
        step(0.95, "Making the lid")?;
        let gap = o.door_gap.max(0.2);
        let plate = host::block([wmin[0], wmin[1], wmax[2]], [wmax[0], wmax[1], wmax[2] + LID_PLATE], "Lid")?;
        let lip_lo = [min[0] - o.silicone + gap, min[1] - o.silicone + gap, wmax[2] - LID_LIP];
        let lip_hi = [max[0] + o.silicone - gap, max[1] + o.silicone - gap, wmax[2] + 0.5];
        run("solid.box", json!({
            "length": lip_hi[0] - lip_lo[0], "width": lip_hi[1] - lip_lo[1], "height": lip_hi[2] - lip_lo[2], "corner": lip_lo,
            "operation": "join", "targets": [plate]
        }))?;
        let name = host::rename(&plate, "Lid")?;
        host::colour(&name, LID_COLOUR)?;
        lid = Some(name);
    }

    host::colour(&top, TOP_COLOUR)?;
    host::colour(&bottom, BOTTOM_COLOUR)?;
    run("appearance.assign", json!({"bodies": [silicone], "color": SILICONE_COLOUR, "opacity": 0.55}))?;
    if o.hide_part {
        host::hide(&[part])?;
    }
    if o.lay_out {
        features::lay_out(&top, f, &blk, parting)?;
    }
    // Specks the kernel leaves where cuts meet are not pieces of the mold: take them away.
    let specks = host::specks(&before, layout::DEBRIS_MM3)?;
    if !specks.is_empty() {
        notes.push(format!("{} speck{} of under {} mm³ left by the cuts removed", specks.len(), if specks.len() == 1 { "" } else { "s" }, layout::DEBRIS_MM3));
    }
    step(1.0, "Done")?;
    let mut made: Vec<&str> = vec![&top, &bottom, &silicone];
    made.extend(door_list.iter().filter_map(|d| d["body"].as_str()));
    made.extend(lid.as_deref());
    host::reveal(&made)?;

    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    notes.extend(undercut_note);
    let r = plan::round;
    let ml = silicone_mm3 / 1000.0;
    Ok(json!({
        "summary": format!(
            "Made {top} and {bottom} round {part}, with a {} mm silicone layer ({} ml, about {} g to mix).",
            r(o.silicone), r(ml), (ml * o.density * 1.1).ceil()
        ),
        "part": part,
        "halves": {"top": top, "bottom": bottom},
        "silicone": {"body": silicone, "layer_mm": o.silicone, "ml": r(ml), "g": (ml * o.density).round(), "mix_g": (ml * o.density * 1.1).ceil()},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": f.world(r(uc), r(vc), r(parting)).map(r), "normal": f.normal()},
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "top": if o.open_top { "open" } else { "closed" },
        "pour_hole": spout,
        "vents": vents,
        "doors": door_list,
        "lid": lid,
        "undercuts": undercut_reply,
        "notes": notes,
        "host_calls": host::calls(),
    }))
}
