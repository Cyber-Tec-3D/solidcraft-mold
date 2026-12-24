//! A box to pour silicone around the part: the usual way to make a flexible mold. The part
//! stands on the box's floor (an open-faced mold: its base is the opening you pour resin into
//! later), or is held up on a stalk so the silicone surrounds it (cut it open after, the stalk's
//! hole is the pour hole). The reply says how much silicone to mix.
//!
//! The box is either **Square** (the default: a rectangular box round the part's bounding box) or
//! a **Projected prism**: the part's outline seen along the chosen **Face down** axis, grown by the
//! silicone thickness and extruded up, with the box wall outside it. Face down `-Z` is the plain
//! upright orientation; the other axes turn the box's floor and opening to that side without
//! moving the part.

use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::Columns;
use crate::outline;
use crate::plan;
use crate::ports::Direction;
use crate::pourbox::{BoxShape, Frame3};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    /// On the floor.
    Floor,
    /// Up on a stalk this tall.
    Stalk(f64),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub shape: BoxShape,
    pub face_down: Direction,
    pub gap: f64,
    pub wall: f64,
    pub floor: f64,
    pub stand: Stand,
    pub stalk_diameter: f64,
    pub halves: bool,
    pub density: f64,
    pub hide_part: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let gap = positive(p, "gap", 10.0)?;
        let stand = match p.get("stand").and_then(Value::as_str).unwrap_or("floor") {
            "floor" => Stand::Floor,
            "stalk" => Stand::Stalk(positive(p, "stalk_height", gap)?),
            other => return Err(invalid("stand", format!("`{other}` is not floor or stalk"))),
        };
        let shape_text = p.get("shape").and_then(Value::as_str).unwrap_or("square");
        let shape = BoxShape::parse(shape_text)
            .ok_or_else(|| invalid("shape", format!("`{shape_text}` is not square or prism")))?;
        let face_text = p.get("face_down").and_then(Value::as_str).unwrap_or("-Z");
        let face_down = Direction::parse(face_text)
            .ok_or_else(|| invalid("face_down", format!("`{face_text}` is not one of -X, +X, -Y, +Y, -Z, +Z")))?;
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            shape,
            face_down,
            gap,
            wall: positive(p, "box_wall", 2.5)?,
            floor: positive(p, "floor", 3.0)?,
            stand,
            stalk_diameter: positive(p, "stalk_diameter", 6.0)?,
            halves: flag(p, "halves", false),
            density: num(p, "density", 1.1).clamp(0.5, 3.0),
            hide_part: flag(p, "hide_part", false),
        })
    }
}

/// One prism body from closed loops in the box frame, each extruded from local `w0` upward by
/// `height`. Pieces take the same body name (SolidCraft numbers the later ones), are joined into the
/// first, and their sketches are removed with the first body's history; the first piece is already
/// named what the result should be called.
fn prism_body(f: Frame3, loops: &[Vec<(f64, f64)>], w0: f64, height: f64, name: &str) -> Result<String, PluginError> {
    let mut bodies: Vec<String> = Vec::with_capacity(loops.len());
    for (k, ring) in loops.iter().enumerate() {
        let reply = run("sketch.create", json!({
            "plane": {"origin": f.world(0.0, 0.0, w0), "x_dir": f.u, "y_dir": f.v},
            "name": format!("{name} sketch {}", k + 1)
        }))?;
        let id = reply["sketch"].clone();
        let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
        run("sketch.line", json!({"points": points, "closed": true}))?;
        run("sketch.finish", json!({}))?;
        let made = run("solid.extrude", json!({"sketch": id, "distance": height, "operation": "new", "body_name": name}))?;
        bodies.push(host::created(&made, "solid.extrude")?);
    }
    let first = bodies
        .first()
        .cloned()
        .ok_or_else(|| PluginError::Unsupported("the part has no projected outline to build a prism box from".into()))?;
    if bodies.len() > 1 {
        run("solid.combine", json!({"target": first, "tools": &bodies[1..], "operation": "join", "touching": "one_body"}))?;
    }
    // A plugin's sketches can't be hidden, so the prism's sketch history goes with the build.
    run("body.remove_history", json!({"body": first}))?;
    Ok(first)
}

/// The local (u, v) bounds of closed loops, for the reply's inside size.
fn loops_bounds(loops: &[Vec<(f64, f64)>]) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for &(u, v) in loops.iter().flatten() {
        lo[0] = lo[0].min(u);
        lo[1] = lo[1].min(v);
        hi[0] = hi[0].max(u);
        hi[1] = hi[1].max(v);
    }
    (lo[0].is_finite() && hi[0].is_finite()).then_some((lo, hi))
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];
    step(0.0, "Reading the part")?;
    let (min, max, part_volume) = host::solid_box(part)?;
    let mesh = host::part_mesh(part, min, max)?;

    // Build in a right-handed frame whose w runs up, away from the chosen face-down side. With the
    // default -Z down that is plain (X, Y, Z), so the square box comes out exactly as before.
    let f = Frame3::from_face_down(o.face_down);
    let bounds = f.local_bounds(min, max);
    let local_mesh = f.local_mesh(&mesh);

    // Inside the box: the gap all round, and above; below, the floor's top is the part's base,
    // or the stalk's height under it.
    let lift = match o.stand {
        Stand::Floor => 0.0,
        Stand::Stalk(h) => h,
    };
    let inner_bottom = bounds.min[2] - lift;
    let fill = bounds.max[2] + o.gap;
    let inner_min = [bounds.min[0] - o.gap, bounds.min[1] - o.gap, inner_bottom];
    let inner_max = [bounds.max[0] + o.gap, bounds.max[1] + o.gap, fill];
    let outer_min = [inner_min[0] - o.wall, inner_min[1] - o.wall, inner_bottom - o.floor];
    // The walls stand 2 mm proud of the fill line, so it doesn't spill.
    let outer_top = fill + 2.0;
    let outer_max = [inner_max[0] + o.wall, inner_max[1] + o.wall, outer_top];

    // The projected-prism outlines come from the part's shadow along w, grown by the silicone
    // thickness for the inside and further by the wall for the outside. Plan them before any edit
    // and refuse up front when their many pieces (a body with many separate solids) would not fit
    // the run's host-call budget.
    let prism = if o.shape == BoxShape::Prism {
        let (inside, outside) = outline::prism_box(&local_mesh, &bounds, o.gap, o.wall);
        if inside.is_empty() || outside.is_empty() {
            return Err(PluginError::Unsupported("the part has no material to project a prism box round".into()));
        }
        // Calls from here to the end, at most: the box step, both prism bodies (four calls a loop,
        // a join and a history clean-up each), cut, stalk, split, colours, hide, final step and
        // reveal.
        let joins = usize::from(inside.len() > 1) + usize::from(outside.len() > 1);
        let after = 1 + 4 * (inside.len() + outside.len()) + joins + 2 + 1 + 1 + 1 + 2 + 1 + 1 + 2;
        if host::calls() + after > 256 {
            return Err(PluginError::Unsupported(format!(
                "the projected prism needs about {after} host calls for its {} outlines, leaving too few of the 256 a run may make: choose Box shape Square, or simplify the part",
                inside.len() + outside.len()
            )));
        }
        Some((inside, outside))
    } else {
        None
    };

    step(0.3, "Making the box")?;
    let pour_box = match &prism {
        Some((inside, outside)) => {
            let outside_bottom = inner_bottom - o.floor;
            let box_body = prism_body(f, outside, outside_bottom, outer_top - outside_bottom, "Pour box")?;
            let cutter = prism_body(f, inside, inner_bottom, outer_top + 1.0 - inner_bottom, "Pour box cutter")?;
            host::cut(&box_body, &[&cutter])?;
            box_body
        }
        None => {
            let (omin, omax) = f.world_box(outer_min, outer_max);
            let pour_box = host::block(omin, omax, "Pour box")?;
            let (imin, imax) = f.world_box(inner_min, [inner_max[0], inner_max[1], outer_top + 1.0]);
            let inside = host::block(imin, imax, "Pour box inside")?;
            host::cut(&pour_box, &[&inside])?;
            pour_box
        }
    };

    let mut stalk_volume = 0.0;
    if let Stand::Stalk(_) = o.stand {
        // Under the part's lowest point nearest its middle: a stalk from the floor up into it.
        let columns = Columns::new(&local_mesh);
        let n = 24;
        let (cx, cy) = (bounds.mid(0), bounds.mid(1));
        let mut best: Option<(f64, f64, f64, f64)> = None;
        for i in 0..n {
            for j in 0..n {
                let x = bounds.min[0] + (i as f64 + 0.5) / n as f64 * bounds.size(0);
                let y = bounds.min[1] + (j as f64 + 0.5) / n as f64 * bounds.size(1);
                if let Some(&(lo, _)) = columns.runs(x, y).first() {
                    let key = (lo, ((x - cx).powi(2) + (y - cy).powi(2)).sqrt());
                    if best.is_none_or(|b| key.0 < b.2 - 1e-6 || ((key.0 - b.2).abs() <= 1e-6 && key.1 < b.3)) {
                        best = Some((x, y, key.0, key.1));
                    }
                }
            }
        }
        let (x, y, lo, _) = best.ok_or_else(|| PluginError::Unsupported(format!("`{part}` has no underside to stand on a stalk")))?;
        let height = lo - inner_bottom + 0.5;
        run("solid.cylinder", json!({
            "diameter": o.stalk_diameter,
            "height": height + o.floor * 0.5,
            "base": f.world(x, y, inner_bottom - o.floor * 0.5),
            "axis": f.w,
            "operation": "join",
            "targets": [pour_box]
        }))?;
        stalk_volume = std::f64::consts::PI * (o.stalk_diameter / 2.0).powi(2) * (lo - inner_bottom);
    }

    let mut bodies = vec![pour_box.clone()];
    if o.halves {
        // Two L-shaped halves, split across the middle of u, so the walls come off the cured
        // silicone.
        let reply = run("solid.split_body", json!({
            "body": pour_box,
            "plane": {"origin": f.world(bounds.mid(0), 0.0, 0.0), "normal": f.u}
        }))?;
        bodies.push(host::created(&reply, "solid.split_body")?);
    }
    for b in &bodies {
        host::colour(b, "#9aa5b1")?;
    }
    if o.hide_part {
        host::hide(&[part])?;
    }
    step(1.0, "Done")?;
    host::reveal(&bodies.iter().map(String::as_str).collect::<Vec<_>>())?;

    // Silicone: the inside up to the fill line, less the part and the stalk. For the projected
    // prism the inside is its traced outline (the cavity's exact footprint), not a rectangle.
    let (inside_volume, inside_dims) = match &prism {
        Some((inside, _)) => {
            let (lo, hi) = loops_bounds(inside).unwrap_or(([0.0; 2], [0.0; 2]));
            (
                outline::loops_area(inside) * (fill - inner_bottom),
                [hi[0] - lo[0], hi[1] - lo[1], fill - inner_bottom],
            )
        }
        None => (
            (inner_max[0] - inner_min[0]) * (inner_max[1] - inner_min[1]) * (fill - inner_bottom),
            [inner_max[0] - inner_min[0], inner_max[1] - inner_min[1], fill - inner_bottom],
        ),
    };
    let silicone = inside_volume - part_volume - stalk_volume;
    let ml = silicone / 1000.0;
    let r = plan::round;
    // The fill line's world coordinate on the up axis: +Z is the height for the default, -Z counts
    // downward when the top face is down, and X or Y give the coordinate along that side.
    let fill_to = f.w[o.face_down.axis] * fill;
    let shape_note = match o.shape {
        BoxShape::Square => String::new(),
        BoxShape::Prism => format!(", projected prism with face {} down", o.face_down.label()),
    };
    let mut notes = vec![format!("mix about {} ml ({} g) of silicone, and pour it to {} mm above the part", (ml * 1.1).ceil(), (ml * o.density * 1.1).ceil(), r(o.gap))];
    if o.shape == BoxShape::Prism {
        notes.push(format!(
            "the projected prism follows the part's outline seen along {} (face {} down), with the silicone thickness round it",
            ["X", "Y", "Z"][o.face_down.axis],
            o.face_down.label()
        ));
    }
    Ok(json!({
        "summary": format!(
            "Made {} round {part}, {} x {} x {} mm inside{shape_note}: mix about {} ml of silicone.",
            bodies.join(" and "), r(inside_dims[0]), r(inside_dims[1]), r(inside_dims[2]), (ml * 1.1).ceil()
        ),
        "part": part,
        "host_calls": host::calls(),
        "box": bodies,
        "shape": o.shape.key(),
        "face_down": o.face_down.label(),
        "silicone_thickness_mm": r(o.gap),
        "inside_mm": [r(inside_dims[0]), r(inside_dims[1]), r(inside_dims[2])],
        "fill_to": r(fill_to),
        "silicone_ml": (ml * 10.0).round() / 10.0,
        "silicone_g": (ml * o.density).round(),
        "notes": notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_read_the_shape_face_down_and_silicone_thickness() {
        let o = Options::read(&json!({"shape": "prism", "face_down": "+Y", "gap": 6})).unwrap();
        assert_eq!(o.shape, BoxShape::Prism);
        assert_eq!(o.face_down.label(), "+Y");
        assert_eq!(o.gap, 6.0);
        let d = Options::read(&json!({})).unwrap();
        assert_eq!(d.shape, BoxShape::Square);
        assert_eq!(d.face_down.label(), "-Z");
        assert_eq!(d.gap, 10.0);
        assert!(Options::read(&json!({"shape": "round"})).is_err());
        assert!(Options::read(&json!({"face_down": "up"})).is_err());
    }
}
