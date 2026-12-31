//! Pour holes and air vents, shared by the silicone mold (automatic and manual placement while
//! making the mold) and the stand-alone `mold-ports` entry that cuts them into existing bodies.
//!
//! A port is cut along one of the six world axes, inward from the pour side. `Direction` is the
//! way out toward that side: its `w` coordinate grows toward the pour side and its `u`, `v` are
//! the other two world axes.

use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::plan::Bounds;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A world axis and sign: the side pouring comes from, and the way a port runs outward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Direction {
    pub axis: usize,
    pub sign: f64,
}

impl Direction {
    pub const TOP: Direction = Direction { axis: 2, sign: 1.0 };

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "-X" => Direction { axis: 0, sign: -1.0 },
            "+X" => Direction { axis: 0, sign: 1.0 },
            "-Y" => Direction { axis: 1, sign: -1.0 },
            "+Y" => Direction { axis: 1, sign: 1.0 },
            "-Z" => Direction { axis: 2, sign: -1.0 },
            "+Z" => Direction { axis: 2, sign: 1.0 },
            _ => return None,
        })
    }

    /// The choice text: `+Z`, `-X`, ...
    pub fn label(self) -> String {
        format!("{}{}", if self.sign > 0.0 { "+" } else { "-" }, ["X", "Y", "Z"][self.axis])
    }

    pub fn as_side(self) -> (usize, f64) {
        (self.axis, self.sign)
    }

    /// The world unit vector toward the pour side.
    pub fn outward(self) -> [f64; 3] {
        let mut v = [0.0; 3];
        v[self.axis] = self.sign;
        v
    }

    /// The first world axis across the pour direction.
    pub fn u_axis(self) -> usize {
        (self.axis + 1) % 3
    }

    /// The second world axis across the pour direction.
    pub fn v_axis(self) -> usize {
        (self.axis + 2) % 3
    }

    /// (u, v, w) of a world point, with w growing toward the pour side.
    pub fn local(self, p: [f64; 3]) -> [f64; 3] {
        [p[self.u_axis()], p[self.v_axis()], self.sign * p[self.axis]]
    }

    /// The world point at (u, v, w).
    pub fn world(self, u: f64, v: f64, w: f64) -> [f64; 3] {
        let mut p = [0.0; 3];
        p[self.u_axis()] = u;
        p[self.v_axis()] = v;
        p[self.axis] = self.sign * w;
        p
    }

    /// A world mesh in these coordinates.
    pub fn local_mesh(self, mesh: &Mesh) -> Mesh {
        Mesh { points: mesh.points.iter().map(|&p| self.local(p)).collect(), triangles: mesh.triangles.clone(), shift: [0.0; 3] }
    }

}

/// Where a port ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// Down to the part surface under the point, stopping `margin` before it so it never cuts
    /// into the part.
    Part { margin: f64 },
    /// Through the chosen bodies' material, plus `extra` beyond the far side.
    Through { extra: f64 },
}

impl End {
    pub fn label(self) -> &'static str {
        match self {
            End::Part { .. } => "part",
            End::Through { .. } => "through",
        }
    }
}

/// Resolves picked points: a sketch point (`sketch_point` pick), a face's clicked point (`face`
/// pick, with its `point`), or a plain `[x, y, z]` for scripts. Returns world points.
pub fn resolve_picks(items: &[Value], field: &str) -> Result<Vec<[f64; 3]>, PluginError> {
    let mut sketches: HashMap<u64, Vec<(String, [f64; 3])>> = HashMap::new();
    let mut out = Vec::new();
    for item in items {
        if let Some(p) = host::triple(item) {
            out.push(p);
            continue;
        }
        if let Some(p) = host::triple(&item["point"]) {
            out.push(p);
            continue;
        }
        let (Some(sketch), Some(id)) = (item.get("sketch").and_then(Value::as_u64), item.get("id").and_then(Value::as_str)) else {
            return Err(invalid(field, "pick a sketch point or a face (or give a point [x, y, z])"));
        };
        let points = match sketches.entry(sketch) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let r = run("sketch.inspect", json!({"sketch": sketch}))?;
                let list: Vec<(String, [f64; 3])> = r["points"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| Some((p["id"].as_str()?.to_string(), host::triple(&p["world"])?)))
                    .collect();
                v.insert(list)
            }
        };
        let Some(p) = points.iter().find(|(k, _)| k == id).map(|(_, p)| *p) else {
            return Err(invalid(field, format!("the sketch has no point `{id}`")));
        };
        out.push(p);
    }
    Ok(out)
}

/// The radius of a pour hole's funnel mouth when the funnel is as deep as the hole is wide, as
/// [`cut_port`] cuts it wherever there is room: about the hole's own diameter.
pub fn funnel_mouth(diameter: f64) -> f64 {
    let r = diameter / 2.0;
    r + r * (diameter + 1.0) / diameter
}

/// The one cut used everywhere: a straight hole of `diameter` from `start_w` (its inner end) out
/// to `top_w + 1` on the pour side, in every target body; with `funnel`, a flare twice as wide at
/// the outer end, no deeper than 60% of the material it passes through.
#[allow(clippy::too_many_arguments)]
pub fn cut_port(targets: &[&str], dir: Direction, at: (f64, f64), start_w: f64, top_w: f64, diameter: f64, funnel: bool) -> Result<(), PluginError> {
    let (u, v) = at;
    let height = top_w + 1.0 - start_w;
    if !(height > 0.0 && diameter > 0.0) {
        return Err(PluginError::Trap("a port was asked to cut with no length or no width".into()));
    }
    run(
        "solid.cylinder",
        json!({"diameter": diameter, "height": height, "base": dir.world(u, v, start_w), "axis": dir.outward(), "operation": "cut", "targets": targets}),
    )?;
    if funnel {
        let depth = diameter.min(0.6 * (top_w - start_w).max(0.05));
        let r = diameter / 2.0;
        run(
            "solid.cone",
            json!({
                "radius": r, "top_radius": r + r * (depth + 1.0) / depth, "height": depth + 1.0,
                "base": dir.world(u, v, top_w - depth), "axis": dir.outward(), "operation": "cut", "targets": targets
            }),
        )?;
    }
    Ok(())
}

/// The outermost part surface under (u, v), in the pour direction's w, from a mesh already in
/// those coordinates. `None` when the line misses the part.
pub fn part_surface(part_local: &Mesh, at: (f64, f64)) -> Option<f64> {
    Columns::new(part_local).runs(at.0, at.1).last().map(|r| r.1)
}

/// World box corners as a box in the pour direction's coordinates.
pub fn port_bounds(dir: Direction, boxes: &[([f64; 3], [f64; 3])]) -> Bounds {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for &(lo, hi) in boxes {
        for k in 0..8 {
            let p = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] });
            let l = dir.local(p);
            for i in 0..3 {
                min[i] = min[i].min(l[i]);
                max[i] = max[i].max(l[i]);
            }
        }
    }
    Bounds { min, max }
}

/// The inner end (w) of a port for `end`: down to the part plus margin, or through the target
/// bodies' box plus `extra`. Also gives the pour-side top to cut from.
pub fn port_extent(end: End, dir: Direction, at: (f64, f64), part_local: Option<&Mesh>, targets: &[([f64; 3], [f64; 3])]) -> Result<(f64, f64), String> {
    let tb = port_bounds(dir, targets);
    let top = tb.max[2];
    match end {
        End::Part { margin } => {
            let Some(part) = part_local else {
                return Err("down to the part needs a part body picked".into());
            };
            let Some(surface) = part_surface(part, at) else {
                return Err(format!("the point ({:.2}, {:.2}) is not over the part: pick a point whose line along the pour direction meets the part", at.0, at.1));
            };
            Ok((surface + margin, top))
        }
        End::Through { extra } => Ok((tb.min[2] - extra, top)),
    }
}

/// `count` lines to drill at picked world points, converted to the pour direction's (u, v).
pub fn picked_columns(points: &[[f64; 3]], dir: Direction) -> Vec<(f64, f64)> {
    points.iter().map(|&p| {
        let l = dir.local(p);
        (l[0], l[1])
    }).collect()
}

#[derive(Clone, Debug)]
pub struct ManualOptions {
    pub bodies: Vec<String>,
    pub part: Option<String>,
    pub pour_at: Vec<Value>,
    pub vents_at: Vec<Value>,
    pub pour: f64,
    pub vent: f64,
    pub from: Direction,
    pub end: End,
}

impl ManualOptions {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        use crate::casting::{num, positive};
        let bodies = host::picked_bodies(p, "bodies")?;
        if bodies.is_empty() {
            return Err(invalid("bodies", "pick the mold bodies to cut the holes in"));
        }
        let part = host::picked_bodies(p, "part")?.into_iter().next();
        let from = match p.get("pour_from").and_then(Value::as_str) {
            None => Direction::TOP,
            Some(s) => Direction::parse(s).ok_or_else(|| invalid("pour_from", format!("`{s}` is not one of -X, +X, -Y, +Y, -Z, +Z")))?,
        };
        let depth = p.get("port_depth").and_then(Value::as_str).unwrap_or("part");
        let margin = num(p, "port_margin", 0.5);
        if !(margin.is_finite() && margin >= 0.05) {
            return Err(invalid("port_margin", "must be at least 0.05 mm"));
        }
        let end = match depth {
            "part" => {
                if part.is_none() {
                    return Err(invalid("part", "pick the part the holes should stop above, or set Depth to through the bodies"));
                }
                End::Part { margin }
            }
            "through" => End::Through { extra: 1.0 },
            other => return Err(invalid("port_depth", format!("`{other}` is not part or through"))),
        };
        let pour_at = p.get("pour_at").and_then(Value::as_array).cloned().unwrap_or_default();
        let vents_at = p.get("vents_at").and_then(Value::as_array).cloned().unwrap_or_default();
        if pour_at.len() > 8 {
            return Err(invalid("pour_at", "at most 8 pour points"));
        }
        if vents_at.len() > 16 {
            return Err(invalid("vents_at", "at most 16 vent points"));
        }
        if pour_at.is_empty() && vents_at.is_empty() {
            return Err(invalid("pour_at", "pick at least one pour point or vent point, on a sketch or a face"));
        }
        Ok(ManualOptions {
            bodies,
            part,
            pour_at,
            vents_at,
            pour: positive(p, "pour_diameter", 10.0)?,
            vent: positive(p, "vent_diameter", 3.0)?,
            from,
            end,
        })
    }
}

/// The stand-alone entry `mold-ports`: cut pour holes (with a funnel) and air vents, straight
/// along `pour_from`, at picked sketch or face points, in any bodies the user picks. The depth is
/// either down to the picked part (leaving `port_margin` above it) or through the picked bodies'
/// material plus 1 mm. Uses the same [`cut_port`] as the mold tools.
pub fn make_manual(o: &ManualOptions) -> Result<Value, PluginError> {
    let dir = o.from;
    step(0.0, "Reading the bodies")?;
    let refs: Vec<&str> = o.bodies.iter().map(String::as_str).collect();
    let boxes = host::boxes(&refs)?;
    let part_label = o.part.clone();
    let part_local = match (&o.end, &part_label) {
        (End::Part { .. }, Some(part)) => {
            step(0.2, "Reading the part")?;
            let (min, max, _) = host::solid_box(part)?;
            let mesh = host::part_mesh(part, min, max)?;
            Some(dir.local_mesh(&mesh))
        }
        _ => None,
    };
    let pour_world = resolve_picks(&o.pour_at, "pour_at")?;
    let vent_world = resolve_picks(&o.vents_at, "vents_at")?;
    let pours = picked_columns(&pour_world, dir);
    let vents = picked_columns(&vent_world, dir);
    step(0.5, "Cutting the pour holes and vents")?;
    let mut holes = Vec::new();
    for &at in &pours {
        let (start, top) = port_extent(o.end, dir, at, part_local.as_ref(), &boxes).map_err(|e| invalid("pour_at", e))?;
        cut_port(&refs, dir, at, start, top, o.pour, true)?;
        holes.push(json!({"at": dir.world(at.0, at.1, top).map(crate::plan::round), "diameter": o.pour}));
    }
    for &at in &vents {
        let (start, top) = port_extent(o.end, dir, at, part_local.as_ref(), &boxes).map_err(|e| invalid("vents_at", e))?;
        cut_port(&refs, dir, at, start, top, o.vent, false)?;
    }
    step(0.9, "Framing the result")?;
    host::reveal(&refs)?;
    step(1.0, "Done")?;
    let r = crate::plan::round;
    let p = pours.len();
    let v = vents.len();
    let how = match o.end {
        End::Part { margin } => format!("stopping {} mm above `{}`", r(margin), part_label.clone().unwrap_or_default()),
        End::Through { .. } => "through the material plus 1 mm".to_string(),
    };
    let summary = format!(
        "Cut {} pour hole{} and {} vent{} in {}, {}.",
        p, if p == 1 { "" } else { "s" }, v, if v == 1 { "" } else { "s" }, refs.join(", "), how
    );
    Ok(json!({
        "summary": summary,
        "bodies": refs,
        "part": part_label,
        "from": dir.label(),
        "depth": o.end.label(),
        "pour_holes": holes,
        "vents": v,
        "vent_points": vents.iter().map(|&(u, v)| dir.world(u, v, 0.0)).collect::<Vec<_>>(),
        "host_calls": host::calls(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_round_trips_points_through_its_own_coordinates() {
        for s in ["-X", "+X", "-Y", "+Y", "-Z", "+Z"] {
            let d = Direction::parse(s).unwrap();
            assert_eq!(d.label(), s);
            let p = [1.5, -2.25, 3.75];
            let l = d.local(p);
            let back = d.world(l[0], l[1], l[2]);
            for i in 0..3 {
                assert!((back[i] - p[i]).abs() < 1e-12);
            }
            // w grows toward the pour side.
            let step_out = d.world(0.0, 0.0, 1.0);
            assert!(step_out[d.axis] * d.sign > 0.0);
        }
    }

    #[test]
    fn parsing_rejects_unknown_directions_and_depth_labels_are_distinct() {
        assert!(Direction::parse("Z").is_none());
        assert!(Direction::parse("+W").is_none());
        assert_eq!(End::Part { margin: 0.5 }.label(), "part");
        assert_eq!(End::Through { extra: 1.0 }.label(), "through");
    }
}
