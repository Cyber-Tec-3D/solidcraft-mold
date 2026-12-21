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
use crate::mesh::{Columns, Mesh};
use crate::outline;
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
const INSERT_COLOUR: &str = "#e5c07b";
const SUPPORT_COLOUR: &str = "#e06c75";
/// The most retention pegs one run makes: each takes 2 to 4 host calls.
const MAX_PEGS: usize = 12;
/// The lid's plate, and how far its lip reaches down into the opening, mm.
const LID_PLATE: f64 = 3.0;
const LID_LIP: f64 = 2.0;
/// How far inside an exposed face the silicone's box ends, mm.
const EXPOSED_HAIR: f64 = 0.01;

/// How the silicone layer is built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Method {
    /// The offset when the part looks like one it will take, else the outline.
    Auto,
    /// SolidCraft's exact offset of the part: smooth, but it refuses a part with tiny curved faces.
    Offset,
    /// A stack of thin slabs grown from the part's mesh: any part, but in steps.
    Outline,
}

/// How a retention peg locks into the silicone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PegLock {
    Ribs,
    Head,
    Both,
}

/// The secondary parting: a second plane that cuts the halves into more pieces.
#[derive(Clone, Debug)]
pub enum Second {
    None,
    /// The plane through a picked flat face of the part.
    Face(Value),
    /// A plane square to a world axis, this far from the part's low side.
    Axis(usize, f64),
}

/// Which halves the secondary parting cuts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Splits {
    Top,
    Bottom,
    Both,
}

/// How many slabs the outline method stacks.
const SLABS: usize = 20;

#[derive(Clone, Debug)]
pub struct Options {
    pub method: Method,
    pub body: Vec<String>,
    /// Faces of the part (index, or a point on them) that need solid support: the silicone over them
    /// is `support_thickness` thick and a backing insert holds its outside.
    pub support: Vec<Value>,
    /// The silicone's thickness over the supported faces, mm: more or less than the layer.
    pub support_thickness: f64,
    /// A backing insert over each supported face that lifts out of the mold and stays with the
    /// cured silicone.
    pub support_insert: bool,
    /// Retention pegs on the backing insert, sunk into the silicone, and how they lock.
    pub pegs: bool,
    pub peg_lock: PegLock,
    pub second: Second,
    pub second_splits: Splits,
    /// Faces of the part where the user wants a loose insert (to free a lock), and the way it
    /// comes out (world axis and sign), or `None` for the way the face points.
    pub insert_faces: Vec<Value>,
    pub insert_direction: Option<(usize, f64)>,
    /// The silicone layer's thickness, mm.
    pub silicone: f64,
    /// The mother mold's wall outside the layer, mm.
    pub shell: f64,
    pub frame: Frame,
    pub parting: Parting,
    pub parting_face: Option<(String, [f64; 3])>,
    /// No roof: the mold stands open above the part, to pour into.
    pub open_top: bool,
    /// A side of the part left exposed (world axis, sign): the mold stops at the part's face there,
    /// with no silicone or wall beyond it, so the part can be taken out and the silicone poured
    /// with that side up.
    pub exposed: Option<(usize, f64)>,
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
        let support_thickness = num(p, "support_thickness", silicone);
        if !(support_thickness.is_finite() && (1.0..=20.0).contains(&support_thickness)) {
            return Err(invalid("support_thickness", "must be between 1 and 20 mm"));
        }
        let peg_lock = match p.get("peg_lock").and_then(Value::as_str).unwrap_or("ribs") {
            "ribs" => PegLock::Ribs,
            "head" => PegLock::Head,
            "both" => PegLock::Both,
            other => return Err(invalid("peg_lock", format!("`{other}` is not ribs, head or both"))),
        };
        let insert_direction = match p.get("insert_direction").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => None,
            "-X" => Some((0, -1.0)),
            "+X" => Some((0, 1.0)),
            "-Y" => Some((1, -1.0)),
            "+Y" => Some((1, 1.0)),
            "-Z" => Some((2, -1.0)),
            "+Z" => Some((2, 1.0)),
            other => return Err(invalid("insert_direction", format!("`{other}` is not auto or one of -X, +X, -Y, +Y, -Z, +Z"))),
        };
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
        let method = match p.get("shell_method").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Method::Auto,
            "offset" => Method::Offset,
            "outline" => Method::Outline,
            other => return Err(invalid("shell_method", format!("`{other}` is not auto, offset or outline"))),
        };
        let max_pieces = p.get("max_pieces").and_then(Value::as_u64).unwrap_or(6);
        if !(2..=8).contains(&max_pieces) {
            return Err(invalid("max_pieces", "2 to 8"));
        }
        let exposed = match p.get("exposed_face").and_then(Value::as_str).unwrap_or("none") {
            "none" => None,
            "-X" => Some((0, -1.0)),
            "+X" => Some((0, 1.0)),
            "-Y" => Some((1, -1.0)),
            "+Y" => Some((1, 1.0)),
            "-Z" => Some((2, -1.0)),
            "+Z" => Some((2, 1.0)),
            other => return Err(invalid("exposed_face", format!("`{other}` is not none or one of -X, +X, -Y, +Y, -Z, +Z"))),
        };
        if exposed.is_some() && open_top {
            return Err(invalid("top", "an exposed face is the side the silicone is poured from: set Top to Closed"));
        }
        let second = match p.get("second_parting").and_then(Value::as_str).unwrap_or("none") {
            "none" => Second::None,
            "face" => match p.get("second_face").and_then(Value::as_array).and_then(|a| a.first()) {
                Some(item) => Second::Face(item.clone()),
                None => return Err(invalid("second_face", "pick the flat face the secondary parting runs through")),
            },
            "axis" => {
                let axis = match p.get("second_axis").and_then(Value::as_str).unwrap_or("Y") {
                    "X" => 0,
                    "Y" => 1,
                    "Z" => 2,
                    other => return Err(invalid("second_axis", format!("`{other}` is not X, Y or Z"))),
                };
                let position = num(p, "second_position", 10.0);
                if !(position.is_finite() && position >= 0.0) {
                    return Err(invalid("second_position", "must be 0 or more: how far from the part's low side"));
                }
                Second::Axis(axis, position)
            }
            other => return Err(invalid("second_parting", format!("`{other}` is not none, face or axis"))),
        };
        let second_splits = match p.get("second_splits").and_then(Value::as_str).unwrap_or("both") {
            "top" => Splits::Top,
            "bottom" => Splits::Bottom,
            "both" => Splits::Both,
            other => return Err(invalid("second_splits", format!("`{other}` is not top, bottom or both"))),
        };
        Ok(Options {
            second,
            second_splits,
            exposed,
            method,
            body: host::picked_bodies(p, "body")?,
            support: p.get("support_faces").and_then(Value::as_array).cloned().unwrap_or_default(),
            support_thickness,
            support_insert: flag(p, "support_insert", true),
            pegs: flag(p, "pegs", true),
            peg_lock,
            insert_faces: p.get("insert_faces").and_then(Value::as_array).cloned().unwrap_or_default(),
            insert_direction,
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
            max_pieces: max_pieces as usize,
            door_gap: num(p, "door_gap", 0.3).clamp(0.0, 2.0),
            density: num(p, "density", 1.1).clamp(0.5, 3.0),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// Whether SolidCraft's offset will take the part at this layer. A refused command ends the run, so
/// `Auto` has to look first: a part with faces that are neither planes nor the usual curves (made
/// from a mesh, say) is sent to the outline method, and so is one with a hollow curve (a hole, an
/// inside fillet) tighter than the layer, where the offset folds.
fn offset_will_work(o: &Options, part: &str) -> Result<bool, PluginError> {
    match o.method {
        Method::Offset => return Ok(true),
        Method::Outline => return Ok(false),
        Method::Auto => {}
    }
    let faces = run("model.faces", json!({"body": part}))?;
    let list = faces["faces"].as_array().cloned().unwrap_or_default();
    if list.iter().any(|f| f["surface_type"] == "other") {
        return Ok(false);
    }
    let mut probes: Vec<Value> = Vec::new();
    for f in &list {
        let (radius, centre, axis) = if let Some(r) = f["cylinder"]["radius"].as_f64() {
            (r, host::triple(&f["cylinder"]["origin"]), host::triple(&f["cylinder"]["axis"]))
        } else if let Some(r) = f["sphere"]["radius"].as_f64() {
            (r, host::triple(&f["sphere"]["center"]), None)
        } else {
            continue;
        };
        if radius >= o.silicone {
            continue;
        }
        let (Some(p), Some(c)) = (host::triple(&f["point"]), centre) else { continue };
        let mut radial = [0, 1, 2].map(|i| p[i] - c[i]);
        if let Some(a) = axis {
            let along: f64 = (0..3).map(|i| radial[i] * a[i]).sum();
            radial = [0, 1, 2].map(|i| radial[i] - along * a[i]);
        }
        let len = radial.iter().map(|x| x * x).sum::<f64>().sqrt();
        if len > 1e-9 && probes.len() < 250 {
            probes.push(json!([0, 1, 2].map(|i| p[i] + radial[i] / len * 0.3)));
        }
    }
    if probes.is_empty() {
        return Ok(true);
    }
    // A probe just off the face, away from its axis, that is inside the part means the part's
    // material is outside the curve: a hollow one.
    let r = run("inspect.classify_points", json!({"body": part, "points": probes}))?;
    let hollow = r["results"].as_array().into_iter().flatten().any(|x| x["class"] == "inside");
    Ok(!hollow)
}

/// The index in `list` (the part's faces from `model.faces`) of each picked face: by its `index`,
/// else the face whose own point is where the pick is.
fn pick_indices(items: &[Value], list: &[Value], field: &str) -> Result<Vec<usize>, PluginError> {
    let mut out: Vec<usize> = Vec::new();
    for item in items {
        let index = item["index"].as_u64().map(|i| i as usize).or_else(|| {
            let at = host::triple(&item["point"])?;
            list.iter().position(|f| host::triple(&f["point"]).is_some_and(|p| (0..3).all(|i| (p[i] - at[i]).abs() < 1e-3)))
        });
        match index {
            Some(i) if i < list.len() => {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
            _ => return Err(invalid(field, "pick faces of the part itself")),
        }
    }
    Ok(out)
}

/// The offset cut of the mother mold when the silicone over some faces is to be thicker or thinner
/// than the layer: the cut is made with a copy of the part whose picked faces are moved by the
/// difference (in for less, out for more), so the whole copy's offset by the layer leaves exactly
/// the support thickness over them.
fn cut_with_support(o: &Options, mold: &str, part: &str, list: &[Value], picked: &[usize]) -> Result<(), PluginError> {
    if picked.len() >= list.len() {
        return Err(invalid("support_faces", "leave some faces unpicked: those get the full layer"));
    }
    let points: Vec<[f64; 3]> = picked
        .iter()
        .map(|&i| host::triple(&list[i]["point"]).ok_or_else(|| PluginError::Trap(format!("face {i} has no point"))))
        .collect::<Result<_, _>>()?;
    let tool = host::copy(part, "Support tool")?;
    run("solid.offset_face", json!({"body": tool, "faces": points, "distance": o.support_thickness - o.silicone}))?;
    run("solid.combine", json!({"target": mold, "tools": [tool], "operation": "cut", "keep_tools": true, "offset": o.silicone, "offset_edges": "round"}))?;
    run("solid.remove", json!({"bodies": [tool]}))?;
    Ok(())
}

/// The two world axes across `axis`.
fn across(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

/// The world axis a direction mostly points along, and its sign.
fn axis_of(n: [f64; 3]) -> (usize, f64) {
    let a = (0..3).max_by(|&x, &y| n[x].abs().total_cmp(&n[y].abs())).unwrap_or(2);
    (a, if n[a] < 0.0 { -1.0 } else { 1.0 })
}

/// The way a face of the part points: its plane's outward normal, else from the part's middle to
/// the face's.
fn outward(face: &Value, centre: [f64; 3]) -> [f64; 3] {
    if let Some(n) = host::triple(&face["plane_normal"]) {
        return n;
    }
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    [0, 1, 2].map(|i| c[i] - centre[i])
}

/// The face's reach across `axis`: the mesh's points on its plane near its middle for a flat face,
/// else a square about its middle as big as its area. (low, high) in the two axes across.
fn footprint(mesh: &Mesh, face: &Value, centre: [f64; 3], axis: usize) -> ([f64; 2], [f64; 2]) {
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    let area = face["area"].as_f64().unwrap_or(1.0).max(1.0);
    let (b, d) = across(axis);
    let flat = host::triple(&face["plane_normal"]);
    let reach = 1.5 * area.sqrt() + 1.0;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut found = 0;
    if let Some(n) = flat {
        for p in &mesh.points {
            let off: f64 = (0..3).map(|i| (p[i] - c[i]) * n[i]).sum();
            if off.abs() < 0.08 && (p[b] - c[b]).hypot(p[d] - c[d]) <= reach {
                lo = [lo[0].min(p[b]), lo[1].min(p[d])];
                hi = [hi[0].max(p[b]), hi[1].max(p[d])];
                found += 1;
            }
        }
    }
    if found < 3 {
        let half = 0.6 * area.sqrt();
        return ([c[b] - half, c[d] - half], [c[b] + half, c[d] + half]);
    }
    (lo, hi)
}

/// A piece of the mother mold taken out as its own body: what lies in the box, with the mold cut
/// by the box grown by `gap`, so the piece slides in its pocket. The piece's (working) name.
fn cut_piece(mold: &str, lo: [f64; 3], hi: [f64; 3], gap: f64, name: &str) -> Result<String, PluginError> {
    let boxed = host::block(lo, hi, "Piece box")?;
    let piece = host::copy(mold, name)?;
    run("solid.combine", json!({"target": piece, "tools": [boxed], "operation": "intersect", "keep_tools": true}))?;
    run("solid.combine", json!({"target": mold, "tools": [boxed], "operation": "cut", "offset": gap}))?;
    Ok(piece)
}

/// A world box as a box in the frame's coordinates.
fn local_box(f: Frame, lo: [f64; 3], hi: [f64; 3]) -> Bounds {
    let (a, b) = (f.local(lo), f.local(hi));
    Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) }
}

/// Where retention pegs go on a face's footprint: a grid `3 d` apart, at least `d` in from its
/// edges, centred, at most `most` of them (every other point of the grid when there are more).
fn peg_points(lo: [f64; 2], hi: [f64; 2], d: f64, most: usize) -> Vec<(f64, f64)> {
    let (w, h) = (hi[0] - lo[0] - 2.0 * d, hi[1] - lo[1] - 2.0 * d);
    if w < 0.0 || h < 0.0 || most == 0 {
        return Vec::new();
    }
    let pitch = 3.0 * d;
    let (nx, ny) = ((w / pitch).floor() as usize + 1, (h / pitch).floor() as usize + 1);
    // Thin the grid evenly until it fits.
    let (mut stride_x, mut stride_y) = (1, 1);
    while nx.div_ceil(stride_x) * ny.div_ceil(stride_y) > most {
        if nx.div_ceil(stride_x) >= ny.div_ceil(stride_y) {
            stride_x += 1;
        } else {
            stride_y += 1;
        }
    }
    let mid = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    let mut out = Vec::new();
    for i in (0..nx).step_by(stride_x) {
        for j in (0..ny).step_by(stride_y) {
            let x = mid.0 + (i as f64 - (nx as f64 - 1.0) / 2.0) * pitch;
            let y = mid.1 + (j as f64 - (ny as f64 - 1.0) / 2.0) * pitch;
            out.push((x, y));
        }
    }
    out
}

/// Retention pegs on a backing insert: round pegs that stand from its silicone side into the
/// silicone, 2/3 of the silicone's thickness `t` long (so a third of it is left over their tips),
/// each locked with ribs, a flared head, or both. The face is at `plane` along `axis`, the insert
/// beyond it on `sign`'s side, the silicone between. How many pegs.
#[allow(clippy::too_many_arguments)]
fn add_pegs(insert: &str, axis: usize, sign: f64, plane: f64, lo: [f64; 2], hi: [f64; 2], t: f64, lock: PegLock) -> Result<usize, PluginError> {
    let length = 2.0 * t / 3.0;
    let d = (2.0 * length / 3.0).clamp(1.2, 6.0);
    let (b, c) = across(axis);
    let tip = plane + sign * (t - length);
    let base = plane + sign * (t + 0.6);
    let dir = {
        let mut v = [0.0; 3];
        v[axis] = sign;
        v
    };
    let at = |u: f64, v: f64, w: f64| {
        let mut p = [0.0; 3];
        p[axis] = w;
        p[b] = u;
        p[c] = v;
        p
    };
    let rib_h = 0.15 * d;
    let rib_t = (0.3 * d).max(0.4);
    let points = peg_points(lo, hi, d, MAX_PEGS);
    for &(u, v) in &points {
        run("solid.cylinder", json!({
            "diameter": d, "height": (base - tip).abs(), "base": at(u, v, tip), "axis": dir, "operation": "join", "targets": [insert]
        }))?;
        if matches!(lock, PegLock::Ribs | PegLock::Both) {
            for frac in [0.35, 0.7] {
                let centre = tip + sign * frac * length;
                run("solid.cylinder", json!({
                    "diameter": d + 2.0 * rib_h, "height": rib_t, "base": at(u, v, centre - sign * rib_t / 2.0), "axis": dir,
                    "operation": "join", "targets": [insert]
                }))?;
            }
        }
        if matches!(lock, PegLock::Head | PegLock::Both) {
            run("solid.cylinder", json!({
                "diameter": 1.8 * d, "height": 0.2 * length, "base": at(u, v, tip), "axis": dir, "operation": "join", "targets": [insert]
            }))?;
        }
    }
    Ok(points.len())
}

/// The grown part as a body, by the outline method: its slabs extruded and joined.
fn grown_by_outline(o: &Options, f: Frame, local: &Mesh, bounds: &Bounds) -> Result<String, PluginError> {
    let slabs = outline::slabs(local, bounds, o.silicone, SLABS);
    let mut bodies: Vec<String> = Vec::new();
    for (k, s) in slabs.iter().enumerate() {
        step(0.3 + 0.2 * k as f32 / slabs.len() as f32, "Growing the silicone layer")?;
        // Each slab but the last runs a little into the next, so they join across a face, not
        // along one; the last ends at the layer's top.
        let extra = if k + 1 < slabs.len() { 0.2 } else { 0.0 };
        for ring in &s.loops {
            let reply = run("sketch.create", json!({
                "plane": {"origin": f.world(0.0, 0.0, s.w0), "x_dir": f.world(1.0, 0.0, 0.0), "y_dir": f.world(0.0, 1.0, 0.0)},
                "name": format!("Layer {}", k + 1)
            }))?;
            let id = reply["sketch"].clone();
            let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
            run("sketch.line", json!({"points": points, "closed": true}))?;
            run("sketch.finish", json!({}))?;
            let made = run("solid.extrude", json!({"sketch": id, "distance": s.w1 - s.w0 + extra, "operation": "new", "body_name": "Layer"}))?;
            bodies.push(host::created(&made, "solid.extrude")?);
        }
    }
    let first = bodies.first().cloned().ok_or_else(|| PluginError::Unsupported("the part has no material to grow a layer round".into()))?;
    if bodies.len() > 1 {
        run("solid.combine", json!({"target": first, "tools": &bodies[1..], "operation": "join", "touching": "one_body"}))?;
    }
    // The slabs' sketches would clutter the design (and a plugin's sketches can't be hidden).
    run("body.remove_history", json!({"body": first}))?;
    Ok(first)
}

/// A body's volume, mm³.
fn volume(body: &str) -> Result<f64, PluginError> {
    let m = run("inspect.measure", json!({"bodies": [body], "summary": true}))?;
    m["bodies"][0]["volume_mm3"].as_f64().ok_or_else(|| PluginError::Trap(format!("`{body}` could not be measured")))
}

/// Where a pour hole or vent starts: just inside the silicone layer over `top`. Over a supported
/// face the layer is `support_thickness` thick; the hole still reaches the cavity and stays above
/// the part.
fn hole_start(o: &Options, top: f64, supported: bool) -> f64 {
    let layer = if supported { o.support_thickness } else { o.silicone };
    top + layer - INTO_CAVITY.min(0.5 * layer)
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
    let survey = Survey::new(&local, bounds, GRID);
    let parting = casting::flat_height(o.parting, &o.parting_face, f, &survey)?;
    let undercuts = survey.undercuts(|_, _| parting);

    // The layer's reach across the part: the exact offset grows by the silicone layer in every
    // direction; the outline grid reaches a little farther (its sampling reach and cell edge).
    step(0.3, "Making the mold")?;
    let by_offset = offset_will_work(o, part)?;
    // The part's faces, when any are picked (for supports and for inserts).
    let list: Vec<Value> = if o.support.is_empty() && o.insert_faces.is_empty() {
        Vec::new()
    } else {
        run("model.faces", json!({"body": part}))?["faces"].as_array().cloned().unwrap_or_default()
    };
    let support_idx = pick_indices(&o.support, &list, "support_faces")?;
    let insert_idx = pick_indices(&o.insert_faces, &list, "insert_faces")?;
    // More or less silicone over the supported faces needs the offset of part of the part.
    let thickness_changes = !support_idx.is_empty() && (o.support_thickness - o.silicone).abs() > 0.05;
    if thickness_changes && !by_offset {
        let reason = match o.method {
            Method::Outline => "a different silicone thickness over supported faces needs the exact offset: set Silicone layer built by to Exact offset, or set the support thickness to the layer",
            _ => "a different silicone thickness over supported faces needs the exact offset, and this part looks like the offset will refuse it: set the support thickness to the layer",
        };
        return Err(invalid("support_thickness", reason));
    }
    let extent_uv = if by_offset { o.silicone } else { outline::extent(&bounds, o.silicone) };
    let extent = |i: usize| if i == f.w { o.silicone } else { extent_uv };
    // The block, in world coordinates: the layer all round, then the wall; with an open top the
    // walls stand 2 mm above the silicone's fill line.
    let mut wmin = [0, 1, 2].map(|i| min[i] - extent(i) - o.shell);
    let mut wmax = [0, 1, 2].map(|i| max[i] + extent(i) + o.shell);
    let fill = max[2] + extent(2);
    if o.open_top {
        wmax[2] = fill + 2.0;
    }
    // The silicone's own box stops a hair inside an exposed face, so the part's face and the box's
    // never lie on each other (that fails booleans); the mold's block ends at the face itself.
    let (mut sil_min, mut sil_max) = (wmin, wmax);
    if let Some((a, s)) = o.exposed {
        if s < 0.0 {
            wmin[a] = min[a];
            sil_min[a] = min[a] + EXPOSED_HAIR;
        } else {
            wmax[a] = max[a];
            sil_max[a] = max[a] - EXPOSED_HAIR;
        }
    }
    let mold = host::block(wmin, wmax, "Mold")?;
    let silicone;
    if by_offset {
        if thickness_changes {
            cut_with_support(o, &mold, part, &list, &support_idx)?;
        } else {
            run("solid.combine", json!({"target": mold, "tools": [part], "operation": "cut", "keep_tools": true, "offset": o.silicone, "offset_edges": "round"}))?;
        }
        // The silicone: what the cavity holds beside the part.
        step(0.5, "Working out the silicone")?;
        silicone = host::block(sil_min, sil_max, "Silicone")?;
        run("solid.combine", json!({"target": silicone, "tools": [mold], "operation": "cut", "keep_tools": true}))?;
        run("solid.combine", json!({"target": silicone, "tools": [part], "operation": "cut", "keep_tools": true}))?;
    } else {
        let grown = grown_by_outline(o, f, &local, &bounds)?;
        run("solid.combine", json!({"target": mold, "tools": [grown], "operation": "cut", "keep_tools": true}))?;
        step(0.5, "Working out the silicone")?;
        if o.exposed.is_some() {
            // The grown part reaches past the exposed face: keep what is inside the block.
            let clip = host::block(sil_min, sil_max, "Silicone clip")?;
            run("solid.combine", json!({"target": grown, "tools": [clip], "operation": "intersect"}))?;
        }
        run("solid.combine", json!({"target": grown, "tools": [part], "operation": "cut", "keep_tools": true}))?;
        silicone = host::rename(&grown, "Silicone")?;
    }
    let silicone_mm3 = volume(&silicone)?;

    // Pouring is by gravity: down world Z.
    step(0.6, "Cutting the pour hole and vents")?;
    let pour = Frame::new(2);
    let mut notes: Vec<String> = Vec::new();
    let mut spout = Value::Null;
    let mut vents = 0;
    if o.exposed.is_some() {
        notes.push("poured through the exposed face: no pour hole or vents".into());
    } else if o.open_top {
        let opening = host::block(
            [min[0] - extent(0), min[1] - extent(1), fill],
            [max[0] + extent(0), max[1] + extent(1), wmax[2] + 1.0],
            "Opening",
        )?;
        host::cut(&mold, &[&opening])?;
    } else {
        let s = Survey::new(&mesh, Bounds { min, max }, POUR_GRID);
        let tops = s.tops();
        let middle = (s.grid.bounds.mid(0), s.grid.bounds.mid(1));
        let placed = match plan::spout_column(&s.grid, &tops, middle) {
            Some(c) => {
                let top_at = |(x, y): (f64, f64)| Columns::new(&mesh).runs(x, y).last().map(|r| r.1);
                let ((u, v), top) = plan::centred_spout(s.grid.column(c), tops[c], top_at(middle), middle);
                Some((u, v, top.unwrap_or(max[2])))
            }
            None => {
                notes.push("no pour hole: no high point was found".into());
                None
            }
        };
        let spacing = (o.pour / 2.0 + o.vent_diameter / 2.0 + 3.0).max(o.vent_diameter + 3.0);
        let vent_cols = plan::vent_columns(&s.grid, &tops, placed.map(|(u, v, _)| (u, v)), o.vents, spacing);
        // With faces supported, the silicone over them is thinner than the full layer: find the
        // high points with rigid mold just below the layer (inside the mold at mid-layer) and
        // start their holes lower, so a hole never stops short of the cavity.
        let mut spout_supported = false;
        let mut vent_supported = vec![false; vent_cols.len()];
        if thickness_changes && o.support_thickness < o.silicone {
            let mid = 0.5 * (o.support_thickness + o.silicone);
            let mut points: Vec<[f64; 3]> = Vec::new();
            if let Some((u, v, top)) = placed {
                points.push(pour.world(u, v, top + mid));
            }
            for &c in &vent_cols {
                let (u, v) = s.grid.column(c);
                points.push(pour.world(u, v, tops[c].unwrap_or(max[2]) + mid));
            }
            if !points.is_empty() {
                let r = run("inspect.classify_points", json!({"body": mold, "points": points}))?;
                let results = r["results"].as_array().cloned().unwrap_or_default();
                let inside = |k: usize| results.get(k).is_some_and(|x| x["class"] == "inside");
                if placed.is_some() {
                    spout_supported = inside(0);
                }
                let base = placed.is_some() as usize;
                for (k, flag) in vent_supported.iter_mut().enumerate() {
                    *flag = inside(base + k);
                }
            }
        }
        if let Some((u, v, top)) = placed {
            features::spout(&mold, pour, u, v, hole_start(o, top, spout_supported), wmax[2], o.pour)?;
            spout = json!({"at": pour.world(u, v, wmax[2]).map(plan::round), "diameter": o.pour});
        }
        for (k, &c) in vent_cols.iter().enumerate() {
            let (u, v) = s.grid.column(c);
            let top = tops[c].unwrap_or(max[2]);
            features::hole(&mold, pour, u, v, hole_start(o, top, vent_supported[k]), wmax[2], o.vent_diameter)?;
        }
        vents = vent_cols.len();
        if vents < o.vents {
            notes.push(format!("{vents} of {} vents: the part has no more high points far enough apart", o.vents));
        }
    }

    // Inserts cut out of the whole mold before it is split: a backing insert over each supported
    // face (with retention pegs, so it stays on the cured silicone) and the loose inserts the user
    // placed, each out along the way its face points, or the way chosen.
    let centre = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
    // The secondary parting's plane (origin, normal): through a picked flat face, or square to an
    // axis at a distance from the part's low side.
    let second_plane: Option<([f64; 3], [f64; 3])> = match &o.second {
        Second::None => None,
        Second::Axis(a, position) => {
            let mut origin = centre;
            origin[*a] = min[*a] + position;
            let mut normal = [0.0; 3];
            normal[*a] = 1.0;
            Some((origin, normal))
        }
        Second::Face(item) => {
            let faces = run("model.faces", json!({"body": part}))?["faces"].as_array().cloned().unwrap_or_default();
            let at = pick_indices(std::slice::from_ref(item), &faces, "second_face")?;
            let face = &faces[at[0]];
            let normal = host::triple(&face["plane_normal"]).ok_or_else(|| invalid("second_face", "pick a flat face"))?;
            let point = host::triple(&face["point"]).ok_or_else(|| PluginError::Trap("the face has no point".into()))?;
            Some((point, normal))
        }
    };
    let mut insert_list: Vec<Value> = Vec::new();
    let mut insert_boxes: Vec<Bounds> = Vec::new();
    let mut insert_bodies: Vec<String> = Vec::new();
    let backing: Vec<usize> = if o.support_insert { support_idx.clone() } else { Vec::new() };
    let jobs: Vec<(usize, bool)> = backing.iter().map(|&i| (i, true)).chain(insert_idx.iter().map(|&i| (i, false))).collect();
    for (k, &(idx, is_support)) in jobs.iter().enumerate() {
        step(0.7, "Cutting the inserts")?;
        let face = &list[idx];
        let c = host::triple(&face["centroid"]).unwrap_or(centre);
        let (a, s) = match (is_support, o.insert_direction) {
            (false, Some(d)) => d,
            _ => axis_of(outward(face, centre)),
        };
        let (b, d2) = across(a);
        let (flo, fhi) = footprint(&mesh, face, centre, a);
        let margin = extent_uv + o.door_gap;
        let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
        lo[b] = flo[0] - margin;
        hi[b] = fhi[0] + margin;
        lo[d2] = flo[1] - margin;
        hi[d2] = fhi[1] + margin;
        // The box starts at the silicone's outer side over the face (the face plus its thickness), so
        // the piece is the mold beyond the silicone and has no skirt up round the layer's rim.
        let thickness = if is_support { o.support_thickness } else { o.silicone };
        if s > 0.0 {
            lo[a] = c[a] + thickness;
            hi[a] = wmax[a] + 1.0;
        } else {
            lo[a] = wmin[a] - 1.0;
            hi[a] = c[a] - thickness;
        }
        let kind = if is_support { "Support insert" } else { "Placed insert" };
        let piece = cut_piece(&mold, lo, hi, o.door_gap, kind)?;
        let pegs = if is_support && o.pegs { add_pegs(&piece, a, s, c[a], flo, fhi, thickness, o.peg_lock)? } else { 0 };
        let piece = host::rename(&piece, &format!("{kind} {}", k + 1))?;
        host::colour(&piece, if is_support { SUPPORT_COLOUR } else { INSERT_COLOUR })?;
        insert_list.push(json!({
            "body": piece, "kind": kind.to_lowercase(), "face": idx,
            "comes_out": format!("{}{}", if s > 0.0 { "+" } else { "-" }, ["X", "Y", "Z"][a]),
            "silicone_mm": thickness, "pegs": pegs
        }));
        insert_boxes.push(local_box(f, lo, hi));
        insert_bodies.push(piece);
    }

    step(0.75, "Splitting the mold")?;
    let (ba, bb) = (f.local(wmin), f.local(wmax));
    let blk = Bounds {
        min: [0, 1, 2].map(|i| ba[i].min(bb[i])),
        max: [0, 1, 2].map(|i| ba[i].max(bb[i])),
    };
    let inner = Bounds {
        min: [bounds.min[0] - extent_uv, bounds.min[1] - extent_uv, bounds.min[2] - o.silicone],
        max: [bounds.max[0] + extent_uv, bounds.max[1] + extent_uv, bounds.max[2] + o.silicone],
    };
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));
    // With a face exposed along the pull and the parting at (or past) that face, one half would be
    // empty: the mold is a single piece, open on that side.
    let at_face = o.exposed.is_some_and(|(a, s)| a == f.w && if s < 0.0 { parting <= bounds.min[2] + 0.5 } else { parting >= bounds.max[2] - 0.5 });
    let (top, bottom): (String, Option<String>) = if at_face {
        notes.push("the parting is at the exposed face, so the mold is one piece".into());
        (host::rename(&mold, "Mold")?, None)
    } else {
        let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, parting), "normal": f.normal()}}))?;
        let other = host::created(&reply, "solid.split_body")?;
        let boxes = host::boxes(&[&mold, &other])?;
        let (top, bottom) = if f.local(boxes[0].0)[2] > f.local(boxes[1].0)[2] { (mold, other) } else { (other, mold) };
        (host::rename(&top, "Mold top")?, Some(host::rename(&bottom, "Mold bottom")?))
    };

    // Doors: where the mother mold would lock on the part, a piece that pulls out sideways.
    let mut door_list: Vec<Value> = Vec::new();
    let mut door_boxes: Vec<Bounds> = insert_boxes.clone();
    let mut top_doors: Vec<String> = Vec::new();
    let pieces_used = 2 + insert_bodies.len();
    if o.doors && o.max_pieces > pieces_used {
        step(0.8, "Cutting the doors")?;
        let locked: Vec<(plan::Undercut, f64, f64)> = undercuts
            .iter()
            .map(|u| {
                let (w0, w1) = Survey::gap(&survey.runs[u.column], u.height, u.top);
                (*u, w0, w1)
            })
            .collect();
        let regions = layout::trapped(&survey.grid, &locked, o.max_pieces - pieces_used);
        let tol = 1e-3 * survey.grid.bounds.size(2).max(1.0);
        let cell = (survey.grid.bounds.size(0) / survey.grid.n as f64, survey.grid.bounds.size(1) / survey.grid.n as f64);
        let reach = (0.02 * survey.grid.bounds.size(2)).max(0.5);
        for t in &regions {
            let b = &t.bounds;
            let near = f.world(b.mid(0), b.mid(1), b.mid(2)).map(plan::round);
            let travel = |w: &Way| if w.sign > 0.0 { blk.max[w.axis] - b.max[w.axis] } else { b.min[w.axis] - blk.min[w.axis] };
            let Some(way) = free_ways(&local, b, tol).into_iter().min_by(|x, y| travel(x).total_cmp(&travel(y))) else {
                // No way out sideways: a loose insert that comes out through the parting plane, if
                // nothing of the part is between the locked region and that plane.
                let along = t.members.iter().all(|&m| {
                    let (u, w0, w1) = locked[m];
                    if u.top { w0 - parting < 0.3 } else { parting - w1 < 0.3 }
                });
                if !along {
                    notes.push(format!("nothing frees the undercut near {near:?}: it cannot go sideways, and the part is in the way along the opening"));
                    continue;
                }
                let margin = 0.5 * cell.0.max(cell.1) + extent_uv;
                let mut lo = [b.min[0] - margin, b.min[1] - margin, 0.0];
                let mut hi = [b.max[0] + margin, b.max[1] + margin, 0.0];
                if t.top {
                    lo[2] = parting;
                    hi[2] = b.max[2];
                } else {
                    lo[2] = b.min[2];
                    hi[2] = parting;
                }
                let (p, q) = (f.world(lo[0], lo[1], lo[2]), f.world(hi[0], hi[1], hi[2]));
                let (wl, wh) = ([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])));
                let half = if t.top { &top } else { bottom.as_ref().unwrap_or(&top) };
                let piece = cut_piece(half, wl, wh, o.door_gap, "Loose insert")?;
                let piece = host::rename(&piece, &format!("Insert {}", door_list.len() + 1))?;
                host::colour(&piece, INSERT_COLOUR)?;
                door_list.push(json!({
                    "body": piece, "kind": "loose insert", "pulls": format!("{}{}", if t.top { "-" } else { "+" }, f.axis_name()),
                    "near": near, "locks_mm3": plan::round(t.volume), "in": if t.top { "top half" } else { "bottom half" }
                }));
                door_boxes.push(Bounds { min: lo, max: hi });
                if t.top {
                    top_doors.push(piece);
                }
                continue;
            };
            // The door's box: the region and the silicone layer round it, out through the wall.
            let (a, c) = (way.axis, 1 - way.axis);
            let across = if c == 0 { cell.0 } else { cell.1 } / 2.0 + extent_uv;
            let mut lo = [b.min[0], b.min[1], b.min[2] - reach - o.silicone];
            let mut hi = [b.max[0], b.max[1], b.max[2] + reach + o.silicone];
            lo[c] -= across;
            hi[c] += across;
            if way.sign > 0.0 {
                lo[a] -= extent_uv;
                hi[a] = blk.max[a] + 1.0;
            } else {
                lo[a] = blk.min[a] - 1.0;
                hi[a] += extent_uv;
            }
            let (p, q) = (f.world(lo[0], lo[1], lo[2]), f.world(hi[0], hi[1], hi[2]));
            let boxed = host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), "Door box")?;
            let half = if t.top { &top } else { bottom.as_ref().unwrap_or(&top) };
            let door = host::copy(half, "Door")?;
            run("solid.combine", json!({"target": door, "tools": [boxed], "operation": "intersect", "keep_tools": true}))?;
            run("solid.combine", json!({"target": half, "tools": [boxed], "operation": "cut", "offset": o.door_gap}))?;
            let door = host::rename(&door, &format!("Door {}", door_list.len() + 1))?;
            host::colour(&door, DOOR_COLOUR)?;
            let sign = if way.sign > 0.0 { "+" } else { "-" };
            door_list.push(json!({"body": door, "kind": "door", "pulls": format!("{sign}{}", if a == 0 { "u" } else { "v" }), "near": near, "locks_mm3": plan::round(t.volume), "in": if t.top { "top half" } else { "bottom half" }}));
            door_boxes.push(Bounds { min: lo, max: hi });
            if t.top {
                top_doors.push(door);
            }
        }
    }

    if let (Some((d, clearance)), Some(bottom)) = (o.keys, bottom.as_ref()) {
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
        features::keys(&top, bottom, f, &key_at, |_, _| parting, d, clearance)?;
    }

    // A lid for an open top: a plate over the whole block with a lip that fits the opening.
    let mut lid: Option<String> = None;
    if o.lid {
        step(0.95, "Making the lid")?;
        let gap = o.door_gap.max(0.2);
        let plate = host::block([wmin[0], wmin[1], wmax[2]], [wmax[0], wmax[1], wmax[2] + LID_PLATE], "Lid")?;
        let lip_lo = [min[0] - extent(0) + gap, min[1] - extent(1) + gap, wmax[2] - LID_LIP];
        let lip_hi = [max[0] + extent(0) - gap, max[1] + extent(1) - gap, wmax[2] + 0.5];
        run("solid.box", json!({
            "length": lip_hi[0] - lip_lo[0], "width": lip_hi[1] - lip_lo[1], "height": lip_hi[2] - lip_lo[2], "corner": lip_lo,
            "operation": "join", "targets": [plate]
        }))?;
        let name = host::rename(&plate, "Lid")?;
        host::colour(&name, LID_COLOUR)?;
        lid = Some(name);
    }

    // The secondary parting cuts the chosen halves in two along its plane; a half it misses is left
    // as it is (a split that takes nothing ends the run, so it is checked first).
    let mut second_list: Vec<Value> = Vec::new();
    let mut extra_pieces: Vec<String> = Vec::new();
    let mut top_extra: Vec<String> = Vec::new();
    if let Some((origin, normal)) = second_plane {
        step(0.97, "Splitting on the secondary parting")?;
        let mut halves: Vec<(&String, bool)> = Vec::new();
        if o.second_splits != Splits::Bottom {
            halves.push((&top, true));
        }
        if o.second_splits != Splits::Top
            && let Some(b) = bottom.as_ref()
        {
            halves.push((b, false));
        }
        for (half, is_top) in halves {
            let boxes = host::boxes(&[half.as_str()])?;
            let (lo, hi) = boxes[0];
            let side = |p: [f64; 3]| -> f64 { (0..3).map(|i| (p[i] - origin[i]) * normal[i]).sum() };
            let corners = (0..8).map(|k| side([0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] })));
            let (dmin, dmax) = corners.fold((f64::INFINITY, f64::NEG_INFINITY), |a, d| (a.0.min(d), a.1.max(d)));
            if !(dmin < -0.3 && dmax > 0.3) {
                notes.push(format!("the secondary parting misses `{half}`: it was not split"));
                continue;
            }
            let reply = run("solid.split_body", json!({"body": half, "plane": {"origin": origin, "normal": normal}}))?;
            let other = host::created(&reply, "solid.split_body")?;
            let other = host::rename(&other, &format!("{half} 2"))?;
            host::colour(&other, if is_top { TOP_COLOUR } else { BOTTOM_COLOUR })?;
            let there = host::boxes(&[other.as_str()])?;
            let mid = [0, 1, 2].map(|i| (there[0].0[i] + there[0].1[i]) / 2.0);
            let sign = if side(mid) >= 0.0 { 1.0 } else { -1.0 };
            second_list.push(json!({"body": other, "from": half, "slides": normal.map(|x| plan::round(x * sign))}));
            if is_top {
                top_extra.push(other.clone());
            }
            extra_pieces.push(other);
        }
    }

    host::colour(&top, TOP_COLOUR)?;
    if let Some(b) = &bottom {
        host::colour(b, BOTTOM_COLOUR)?;
    }
    run("appearance.assign", json!({"bodies": [silicone], "color": SILICONE_COLOUR, "opacity": 0.55}))?;
    if o.hide_part {
        host::hide(&[part])?;
    }
    let mut made: Vec<&str> = vec![&top, &silicone];
    made.extend(bottom.as_deref());
    made.extend(door_list.iter().filter_map(|d| d["body"].as_str()));
    made.extend(insert_bodies.iter().map(String::as_str));
    made.extend(lid.as_deref());
    made.extend(extra_pieces.iter().map(String::as_str));
    if o.lay_out && bottom.is_some() {
        let mut moving: Vec<&str> = vec![&top];
        moving.extend(top_doors.iter().map(String::as_str));
        moving.extend(top_extra.iter().map(String::as_str));
        features::lay_out_bodies(&moving, f, &blk, parting)?;
    }
    // Specks the kernel leaves where cuts meet are not pieces of the mold: take them away.
    let specks = host::specks(&before, layout::DEBRIS_MM3, &made)?;
    if !specks.is_empty() {
        notes.push(format!("{} speck{} of under {} mm³ left by the cuts removed", specks.len(), if specks.len() == 1 { "" } else { "s" }, layout::DEBRIS_MM3));
    }
    step(1.0, "Done")?;
    host::reveal(&made)?;

    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    notes.extend(undercut_note);
    let r = plan::round;
    let ml = silicone_mm3 / 1000.0;
    Ok(json!({
        "summary": format!(
            "Made {}{} round {part}, with a {} mm silicone layer ({} ml, about {} g to mix){}.",
            top, bottom.as_ref().map(|b| format!(" and {b}")).unwrap_or_default(),
            r(o.silicone), r(ml), (ml * o.density * 1.1).ceil(),
            o.exposed.map(|(a, s)| format!(", the part's {}{} face exposed", if s < 0.0 { "-" } else { "+" }, ["X", "Y", "Z"][a])).unwrap_or_default()
        ),
        "part": part,
        "halves": {"top": top, "bottom": bottom},
        "exposed_face": o.exposed.map(|(a, s)| format!("{}{}", if s < 0.0 { "-" } else { "+" }, ["X", "Y", "Z"][a])),
        "shell_method": if by_offset { "offset" } else { "outline" },
        "silicone": {"body": silicone, "layer_mm": o.silicone, "ml": r(ml), "g": (ml * o.density).round(), "mix_g": (ml * o.density * 1.1).ceil()},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": f.world(r(uc), r(vc), r(parting)).map(r), "normal": f.normal()},
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "top": if o.open_top { "open" } else { "closed" },
        "pour_hole": spout,
        "vents": vents,
        "doors": door_list,
        "inserts": insert_list,
        "secondary_parting": second_plane.map(|(origin, normal)| json!({"plane": {"origin": origin.map(plan::round), "normal": normal.map(plan::round)}, "pieces": second_list})),
        "lid": lid,
        "undercuts": undercut_reply,
        "notes": notes,
        "host_calls": host::calls(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_is_its_biggest_axis_and_sign() {
        assert_eq!(axis_of([0.1, -0.2, -0.9]), (2, -1.0));
        assert_eq!(axis_of([0.0, 1.0, 0.1]), (1, 1.0));
        assert_eq!(axis_of([-0.7, 0.2, 0.1]), (0, -1.0));
    }

    #[test]
    fn the_axes_across_an_axis_are_the_other_two() {
        assert_eq!(across(0), (1, 2));
        assert_eq!(across(2), (0, 1));
    }

    #[test]
    fn pegs_sit_on_a_grid_inside_the_face_and_never_exceed_the_most() {
        // A 30 x 20 face, 2 mm pegs: pitch 6, edges kept 2 mm clear.
        let pts = peg_points([0.0, 0.0], [30.0, 20.0], 2.0, 100);
        assert!(!pts.is_empty());
        for &(x, y) in &pts {
            assert!(x >= 2.0 - 1e-9 && x <= 28.0 + 1e-9 && y >= 2.0 - 1e-9 && y <= 18.0 + 1e-9, "({x}, {y})");
        }
        // Centred: the middle of the points is the middle of the face.
        let (cx, cy) = (pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64, pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64);
        assert!((cx - 15.0).abs() < 1e-9 && (cy - 10.0).abs() < 1e-9);
        // The cap thins the grid.
        let few = peg_points([0.0, 0.0], [30.0, 20.0], 2.0, 4);
        assert!(!few.is_empty() && few.len() <= 4);
        // A face too small for even one peg gets none.
        assert!(peg_points([0.0, 0.0], [3.0, 3.0], 2.0, 12).is_empty());
    }

    #[test]
    fn a_world_box_is_the_same_box_in_the_frame() {
        let b = local_box(Frame::new(0), [1.0, 2.0, 3.0], [4.0, 6.0, 9.0]);
        // Frame along X: u is Y, v is Z, w is X.
        assert_eq!((b.min, b.max), ([2.0, 3.0, 1.0], [6.0, 9.0, 4.0]));
    }
}
