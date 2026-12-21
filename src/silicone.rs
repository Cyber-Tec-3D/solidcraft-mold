//! A box to pour silicone around the part: the usual way to make a flexible mold. The part
//! stands on the box's floor (an open-faced mold: its base is the opening you pour resin into
//! later), or is held up on a stalk so the silicone surrounds it (cut it open after, the stalk's
//! hole is the pour hole). The reply says how much silicone to mix.

use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::Columns;
use crate::plan;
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
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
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

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];
    step(0.0, "Reading the part")?;
    let (min, max, part_volume) = host::solid_box(part)?;
    let mesh = host::part_mesh(part, min, max)?;

    // Inside the box: the gap all round, and above; below, the floor's top is the part's base,
    // or the stalk's height under it.
    let lift = match o.stand {
        Stand::Floor => 0.0,
        Stand::Stalk(h) => h,
    };
    let inner_min = [min[0] - o.gap, min[1] - o.gap, min[2] - lift];
    let fill = max[2] + o.gap;
    let inner_max = [max[0] + o.gap, max[1] + o.gap, fill];
    let outer_min = [inner_min[0] - o.wall, inner_min[1] - o.wall, inner_min[2] - o.floor];
    // The walls stand 2 mm proud of the fill line, so it doesn't spill.
    let outer_max = [inner_max[0] + o.wall, inner_max[1] + o.wall, fill + 2.0];

    step(0.3, "Making the box")?;
    let pour_box = host::block(outer_min, outer_max, "Pour box")?;
    let inside = host::block(inner_min, [inner_max[0], inner_max[1], outer_max[2] + 1.0], "Pour box inside")?;
    host::cut(&pour_box, &[&inside])?;

    let mut stalk_volume = 0.0;
    if let Stand::Stalk(_) = o.stand {
        // Under the part's lowest point nearest its middle: a stalk from the floor up into it.
        let columns = Columns::new(&mesh);
        let n = 24;
        let (cx, cy) = ((min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0);
        let mut best: Option<(f64, f64, f64, f64)> = None;
        for i in 0..n {
            for j in 0..n {
                let x = min[0] + (i as f64 + 0.5) / n as f64 * (max[0] - min[0]);
                let y = min[1] + (j as f64 + 0.5) / n as f64 * (max[1] - min[1]);
                if let Some(&(lo, _)) = columns.runs(x, y).first() {
                    let key = (lo, ((x - cx).powi(2) + (y - cy).powi(2)).sqrt());
                    if best.is_none_or(|b| key.0 < b.2 - 1e-6 || ((key.0 - b.2).abs() <= 1e-6 && key.1 < b.3)) {
                        best = Some((x, y, key.0, key.1));
                    }
                }
            }
        }
        let (x, y, lo, _) = best.ok_or_else(|| PluginError::Unsupported(format!("`{part}` has no underside to stand on a stalk")))?;
        let height = lo - inner_min[2] + 0.5;
        run("solid.cylinder", json!({
            "diameter": o.stalk_diameter, "height": height + o.floor * 0.5, "base": [x, y, inner_min[2] - o.floor * 0.5],
            "operation": "join", "targets": [pour_box]
        }))?;
        stalk_volume = std::f64::consts::PI * (o.stalk_diameter / 2.0).powi(2) * (lo - inner_min[2]);
    }

    let mut bodies = vec![pour_box.clone()];
    if o.halves {
        // Two L-shaped halves, split across the middle of u, so the walls come off the cured
        // silicone.
        let reply = run("solid.split_body", json!({"body": pour_box, "plane": {"origin": [(min[0] + max[0]) / 2.0, 0.0, 0.0], "normal": [1, 0, 0]}}))?;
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

    // Silicone: the inside up to the fill line, less the part and the stalk.
    let inside_volume = (inner_max[0] - inner_min[0]) * (inner_max[1] - inner_min[1]) * (fill - inner_min[2]);
    let silicone = inside_volume - part_volume - stalk_volume;
    let ml = silicone / 1000.0;
    let r = plan::round;
    Ok(json!({
        "summary": format!(
            "Made {} round {part}, {} x {} x {} mm inside: mix about {} ml of silicone.",
            bodies.join(" and "), r(inner_max[0] - inner_min[0]), r(inner_max[1] - inner_min[1]), r(fill - inner_min[2]), (ml * 1.1).ceil()
        ),
        "part": part,
        "host_calls": host::calls(),
        "box": bodies,
        "inside_mm": [r(inner_max[0] - inner_min[0]), r(inner_max[1] - inner_min[1]), r(fill - inner_min[2])],
        "fill_to": r(fill),
        "silicone_ml": (ml * 10.0).round() / 10.0,
        "silicone_g": (ml * o.density).round(),
        "notes": [format!("mix about {} ml ({} g) of silicone, and pour it to {} mm above the part", (ml * 1.1).ceil(), (ml * o.density * 1.1).ceil(), r(o.gap))],
    }))
}
