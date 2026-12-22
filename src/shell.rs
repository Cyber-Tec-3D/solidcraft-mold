//! The shell mold for cold rotocasting: two thin halves round the outside of a part, that a
//! measured charge of resin is turned in by hand or machine until it has set on their walls. Only
//! the outside of the part counts, so there is no core, spout or runner.
//!
//! 1. fill the part's closed hollow, if it has one, and refuse a part open to the outside (a cup);
//! 2. find the parting plane (the widest section, or a height) and the undercuts;
//! 3. grow the part by the wall, join the flange plate at the parting plane, cut the part out;
//! 4. cut the bolt holes and the vent, split on the parting plane, add the keys;
//! 5. estimate the charge from the outside's area and curvature, and the wall asked for.
//!
//! The growing is `solid.combine`'s own tool offset: the part, grown by the wall, is cut from a
//! block, which leaves the outside of the shell as a hole; a second block, cut by the first, is
//! that hole as a solid. `solid.shell` and `solid.offset_face` refuse many rounded parts.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL, Parting, Side};
use crate::survey::Survey;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::f64::consts::PI;

/// Columns each way when looking for the widest section and undercuts.
const GRID: usize = 32;
/// Slices [`casting::flat_height`] looks for the widest section in.
const SLICES: f64 = 48.0;
/// Points each way when looking for a hollow open to the outside.
const OPEN_GRID: usize = 24;
/// A part is open when its enclosed air is more than this share of itself and that air.
const OPEN_SHARE: f64 = 1.0 / 3.0;
/// How far the vent reaches into the cavity, so it opens into it.
const OVERLAP: f64 = 0.2;
/// Smooth-Cast 65D's specific gravity (g/cc), from Smooth-On's Technical Reference Chart, Urethane
/// Plastic. Smooth-On's Smooth-Cast 300 Series bulletin refers roto casting to that resin.
const DENSITY: f64 = 1.05;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vent {
    /// From the part's middle, along world X, Y and Z; the one along the pull is not used.
    pub offset: [f64; 3],
    pub diameter: f64,
    /// In the top half (else the bottom).
    pub top: bool,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub frame: Frame,
    pub parting: Parting,
    pub wall: f64,
    pub flange: f64,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
    pub vent: Option<Vent>,
    pub part_wall: f64,
    pub density: f64,
    pub draft: f64,
    pub show_draft: bool,
    pub hide_part: bool,
    pub lay_out: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let parting = match p.get("parting").and_then(Value::as_str).unwrap_or("widest") {
            choice @ ("widest" | "height") => casting::flat_parting(p, choice)?.0,
            other => {
                return Err(invalid(
                    "parting",
                    format!("`{other}` is not widest or height"),
                ));
            }
        };
        let vent = if flag(p, "vent", false) {
            Some(Vent {
                offset: ["vent_x", "vent_y", "vent_z"].map(|k| num(p, k, 0.0)),
                diameter: positive(p, "vent_diameter", 3.0)?,
                top: match p.get("vent_half").and_then(Value::as_str).unwrap_or("top") {
                    "top" => true,
                    "bottom" => false,
                    other => {
                        return Err(invalid(
                            "vent_half",
                            format!("`{other}` is not top or bottom"),
                        ));
                    }
                },
            })
        } else {
            None
        };
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            frame: casting::frame(p)?,
            parting,
            wall: positive(p, "wall", 4.0)?,
            flange: positive(p, "flange", 12.0)?,
            keys: casting::keys(p, true, 6.0, 0.2)?,
            bolts: if flag(p, "bolts", true) {
                Some(positive(p, "bolt_diameter", 3.4)?)
            } else {
                None
            },
            vent,
            part_wall: positive(p, "part_wall", 2.0)?,
            density: positive(p, "density", DENSITY)?,
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// How thick each half's flange is: the shell's wall, or more where the keys' sockets need it.
fn flange_thickness(wall: f64, keys: Option<(f64, f64)>) -> f64 {
    wall.max(keys.map_or(0.0, |(d, clearance)| d / 2.0 + clearance + MIN_MATERIAL))
}

/// Checks the keys' sockets stay clear of the bolt holes at the corners; the error says how wide
/// the flange must be. Along each side of `shell` the two are half that side and half the flange
/// apart.
fn check_keys_clear_bolts(
    shell: &Bounds,
    flange: f64,
    keys: Option<(f64, f64)>,
    bolts: Option<f64>,
) -> Result<(), String> {
    let (Some((d, clearance)), Some(bolt)) = (keys, bolts) else {
        return Ok(());
    };
    let apart = d / 2.0 + clearance + bolt / 2.0 + MIN_MATERIAL;
    let need = 2.0 * apart - shell.size(0).min(shell.size(1));
    if flange + 1e-9 < need {
        return Err(format!(
            "on a {} mm flange the alignment keys run into the bolt holes: make the flange at least {} mm, or make them smaller",
            plan::round(flange),
            plan::round(need)
        ));
    }
    Ok(())
}

/// An amount of resin as people read it: to a tenth, and a small one to two figures, so it does
/// not read 0. It is always less than `most`, what the cavity holds, as a full cavity leaves no
/// hollow: where rounding would reach that, more figures are given, and at last it is rounded down.
fn amount(x: f64, most: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let figures = (1 - x.log10().floor() as i32).max(1);
    let to = |n: i32, round: fn(f64) -> f64| round(x * 10f64.powi(n)) / 10f64.powi(n);
    // A cavity's volume is measured: one a hair over 6 cm³ is 6 cm³.
    let most = most * (1.0 - 1e-6);
    (figures..figures + 3)
        .map(|n| to(n, f64::round))
        .find(|&rounded| rounded < most)
        .unwrap_or_else(|| to(figures + 2, f64::floor))
}

/// The widest height, or the part's middle when it is within half a slice of it: on a round part
/// facets can make the slice next to the middle one read a column wider.
fn near_middle(height: f64, bounds: &Bounds) -> f64 {
    let middle = bounds.mid(2);
    if (height - middle).abs() <= 0.501 * bounds.size(2) / SLICES {
        middle
    } else {
        height
    }
}

/// The share of enclosed air in what a part and that air fill together. Air is enclosed when at
/// least 4 of the 6 ways out along the axes run into the part: inside a cup 5 do, in a tube 4, in
/// a corner or a channel at most 3.
fn open_share(mesh: &Mesh, min: [f64; 3], max: [f64; 3]) -> f64 {
    let n = OPEN_GRID;
    let at = |i: usize, k: usize| min[i] + (k as f64 + 0.5) / n as f64 * (max[i] - min[i]);
    // Per point: ways blocked, and how many of the 3 lines through it find it in material.
    let mut blocked = vec![0u8; n * n * n];
    let mut inside = vec![0u8; n * n * n];
    for w in 0..3 {
        let f = Frame::new(w);
        let local = mesh.local(f);
        let columns = Columns::new(&local);
        let (iu, iv) = ((w + 1) % 3, (w + 2) % 3);
        for a in 0..n {
            for b in 0..n {
                let runs = columns.runs(at(iu, a), at(iv, b));
                for c in 0..n {
                    let h = at(w, c);
                    let mut k = [0; 3];
                    (k[iu], k[iv], k[w]) = (a, b, c);
                    let i = (k[0] * n + k[1]) * n + k[2];
                    if runs.iter().any(|r| r.0 <= h && h <= r.1) {
                        inside[i] += 1;
                    } else {
                        blocked[i] += u8::from(runs.iter().any(|r| r.1 < h))
                            + u8::from(runs.iter().any(|r| r.0 > h));
                    }
                }
            }
        }
    }
    let material = inside.iter().filter(|&&x| x >= 2).count();
    let enclosed = inside
        .iter()
        .zip(&blocked)
        .filter(|&(&i, &b)| i < 2 && b >= 4)
        .count();
    enclosed as f64 / (material + enclosed).max(1) as f64
}

/// A closed mesh's area, and the integral of its mean curvature: over its edges, half the length
/// times the angle the surface turns there (outward turns count up, inward ones down).
fn area_and_curvature(mesh: &Mesh) -> (f64, f64) {
    let point = |i: usize| mesh.points[i];
    let mut area = 0.0;
    let mut edges: HashMap<(usize, usize), [f64; 3]> = HashMap::new();
    let mut curvature = 0.0;
    for t in &mesh.triangles {
        let [a, b, c] = t.map(point);
        let n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        if len == 0.0 {
            continue;
        }
        area += len / 2.0;
        let n = n.map(|x| x / len);
        for k in 0..3 {
            let (i, j, far) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            match edges.remove(&(i.min(j), i.max(j))) {
                None => {
                    edges.insert((i.min(j), i.max(j)), n);
                }
                Some(m) => {
                    let along = sub(point(j), point(i));
                    let x = cross(m, n);
                    let turn = dot(x, x).sqrt().atan2(dot(m, n));
                    // Outward when this triangle's far corner lies behind the other one's plane.
                    let sign = if dot(sub(point(far), point(i)), m) <= 0.0 {
                        1.0
                    } else {
                        -1.0
                    };
                    curvature += sign * turn * dot(along, along).sqrt() / 2.0;
                }
            }
        }
    }
    (area, curvature)
}

/// About how much resin makes a wall `t` thick inside an outside of this area, curvature and
/// volume (mm³): the layer under a surface, A t - M t² + 4/3 pi t³. Exact on a ball; a few percent
/// high on sharp corners. None when the wall is more than the part can hold: the layer comes to
/// nothing, or it, or a thinner wall's, fills the whole part.
fn charge(area: f64, curvature: f64, volume: f64, t: f64) -> Option<f64> {
    let layer = |t: f64| (area * t - curvature * t * t + 4.0 / 3.0 * PI * t.powi(3)).min(area * t);
    // The layer grows until the surface inside it has shrunk to nothing (its slope is 0), then
    // falls, so a wall past that is judged by the most the layer came to.
    let root = curvature * curvature - 4.0 * PI * area;
    let most = if curvature > 0.0 && root >= 0.0 {
        t.min((curvature - root.sqrt()) / (4.0 * PI))
    } else {
        t
    };
    (layer(t) > 0.0 && layer(most) < volume).then(|| layer(t))
}

/// The heights at which any of a mesh in the frame lies inside the upright cylinder of radius `r`
/// round (u, v), as runs from low to high. Between two runs the cylinder's whole width is clear of
/// the surface. Worked out from the triangles themselves, not at points, so nothing slips through.
fn surface_heights(local: &Mesh, u: f64, v: f64, r: f64) -> Vec<(f64, f64)> {
    let r = r - 1e-9;
    let mut spans: Vec<(f64, f64)> = local
        .triangles
        .iter()
        .filter_map(|t| {
            let p = t.map(|i| {
                let q = local.points[i];
                [q[0] - u, q[1] - v, q[2]]
            });
            triangle_heights(&p, r)
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut runs: Vec<(f64, f64)> = Vec::new();
    for (low, high) in spans {
        match runs.last_mut() {
            Some(last) if low <= last.1 + 1e-6 => last.1 = last.1.max(high),
            _ => runs.push((low, high)),
        }
    }
    runs
}

/// The lowest and highest place of a triangle within `r` of the upright axis through 0, if any of
/// it is. What the cylinder cuts out of it is lowest and highest at one of the triangle's corners,
/// where an edge crosses the circle, or where the circle is farthest along the triangle's slope.
fn triangle_heights(p: &[[f64; 3]; 3], r: f64) -> Option<(f64, f64)> {
    let mut heights: Vec<f64> = p
        .iter()
        .filter(|q| q[0].hypot(q[1]) < r)
        .map(|q| q[2])
        .collect();
    for i in 0..3 {
        let (a, b) = (p[i], p[(i + 1) % 3]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        // Along the edge from its nearest point to the axis: half the chord the circle cuts of it.
        let middle = -(a[0] * d[0] + a[1] * d[1]) / len2;
        let off = (a[0] + middle * d[0]).hypot(a[1] + middle * d[1]);
        if len2 == 0.0 || off >= r {
            continue;
        }
        let half = ((r * r - off * off) / len2).sqrt();
        for f in [middle - half, middle + half] {
            if (0.0..=1.0).contains(&f) {
                heights.push(a[2] + f * (b[2] - a[2]));
            }
        }
    }
    // Upright triangles have no slope seen from above: their edges say it all.
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    if n[2].abs() > 1e-12 {
        let slope = [-n[0] / n[2], -n[1] / n[2]];
        let steep = slope[0].hypot(slope[1]);
        let ways = if steep > 0.0 {
            vec![r / steep, -r / steep]
        } else {
            vec![0.0]
        };
        for k in ways {
            let (x, y) = (k * slope[0], k * slope[1]);
            let side = |a: [f64; 3], b: [f64; 3]| {
                ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) * n[2].signum()
            };
            if (0..3).all(|i| side(p[i], p[(i + 1) % 3]) >= 0.0) {
                heights.push(p[0][2] + slope[0] * (x - p[0][0]) + slope[1] * (y - p[0][1]));
            }
        }
    }
    let low = heights.iter().copied().fold(f64::INFINITY, f64::min);
    let high = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (low <= high).then_some((low, high))
}

/// Where the vent starts: just inside the first place, from outside, where its whole circle is in
/// the cavity. `local` is the part's outside in the frame, (u, v) the vent's middle.
fn vent_start(local: &Mesh, u: f64, v: f64, vent: &Vent, parting: f64) -> Result<f64, String> {
    let columns = Columns::new(local);
    let middle = columns.runs(u, v);
    let heights = surface_heights(local, u, v, vent.diameter / 2.0);
    // Between two runs of heights with the surface in the vent, it is all in the part or all out.
    let mut gaps: Vec<(f64, f64)> = heights.windows(2).map(|w| (w[0].1, w[1].0)).collect();
    if vent.top {
        gaps.reverse();
    }
    let in_part = |&(low, high): &(f64, f64)| {
        let h = (low + high) / 2.0;
        middle.iter().any(|r| r.0 < h && h < r.1)
    };
    let clear: Vec<(f64, f64)> = gaps.iter().copied().filter(in_part).collect();
    let (half, other) = if vent.top {
        ("top", "bottom")
    } else {
        ("bottom", "top")
    };
    let &(low, high) = clear.first().ok_or(
        "some of the vent is not over the part there: move it toward the part's middle, or make it smaller",
    )?;
    // Open air before that: the vent has then cut the walls round another piece of the part.
    if !gaps.first().is_some_and(in_part) {
        return Err("the vent would go through open air between two pieces of the part and cut more than one wall of the shell: move it so that all of it is over one piece, or make it smaller".into());
    }
    let reach = if vent.top { high } else { low };
    if (vent.top && reach < parting - 1e-6) || (!vent.top && reach > parting + 1e-6) {
        return Err(format!(
            "the part does not reach into the {half} half under the whole vent: move the vent toward the part's middle, make it smaller, or put it in the other half"
        ));
    }
    let start = if vent.top {
        reach - OVERLAP
    } else {
        reach + OVERLAP
    };
    if start < low - 1e-6 || start > high + 1e-6 {
        // Past the parting plane it may only run through the cavity, not the other half's wall.
        let past = if vent.top {
            parting - start
        } else {
            start - parting
        };
        return Err(if past > 1e-6 {
            format!(
                "the part is so shallow in the {half} half there that the vent would cut into the {other} half: move the vent toward the part's middle, or make it smaller"
            )
        } else {
            "the part is so thin there that the vent would cut into the shell on its other side: move the vent toward the part's middle, or make it smaller".into()
        });
    }
    Ok(start)
}

/// The heights of a thin slice of the vent just inside its end, reaching to the parting plane where
/// the vent runs past it: all of this has to be in the cavity. It stops short of the plane and of
/// the vent's end, which can lie on the cavity's own faces.
fn vent_slice(start: f64, parting: f64, top: bool) -> (f64, f64) {
    let up = if top { 1.0 } else { -1.0 };
    let near = start + up * 0.01;
    let far = up * (up * near + 0.02).max(up * parting - 0.01);
    (near.min(far), near.max(far))
}

/// Refuses a vent that is not wholly in the cavity where it opens, on SolidCraft's exact faces: the
/// triangles [`vent_start`] reads cut the corners of a curved wall.
fn check_vent_opens(
    cavity: &str,
    f: Frame,
    (u, v): (f64, f64),
    (low, high): (f64, f64),
    diameter: f64,
) -> Result<(), PluginError> {
    let reply = run(
        "solid.cylinder",
        json!({"diameter": diameter, "height": high - low, "base": f.world(u, v, low), "axis": f.axis_name(), "body_name": "Shell vent check"}),
    )?;
    let slice = host::created(&reply, "solid.cylinder")?;
    let reply = run(
        "inspect.interference",
        json!({"bodies": [slice], "against": [cavity]}),
    )?;
    run("solid.remove", json!({"bodies": [slice]}))?;
    let whole = PI * diameter * diameter / 4.0 * (high - low);
    if share_inside(&reply, whole).map_err(PluginError::Trap)? < 1.0 - 1e-5 {
        return Err(invalid(
            "vent",
            "the vent runs into the shell's wall beside the part there: move it away from the part's edge, or make it smaller",
        ));
    }
    Ok(())
}

/// How much of a body of volume `whole` overlaps, from `inspect.interference`'s reply. A pair it
/// could not check is no answer.
fn share_inside(reply: &Value, whole: f64) -> Result<f64, String> {
    if let Some(u) = reply["unchecked"].as_array().and_then(|u| u.first()) {
        return Err(format!(
            "the vent could not be checked against the part: {}",
            u["reason"].as_str().unwrap_or("no reason given")
        ));
    }
    let pairs = reply["interferences"]
        .as_array()
        .ok_or("inspect.interference gave no list of overlaps")?;
    Ok(pairs
        .iter()
        .filter_map(|p| p["volume_mm3"].as_f64())
        .sum::<f64>()
        / whole)
}

/// A block round `min`..`max` less `tool` grown by `grow`: what is outside the tool. Pieces the
/// cut leaves inside (a closed hollow's plug) are removed. The tool stays. `part` is the picked
/// body, for the refusal when something lies loose in its hollow.
fn outside(
    part: &str,
    tool: &str,
    grow: f64,
    min: [f64; 3],
    max: [f64; 3],
) -> Result<String, PluginError> {
    let m = grow + 2.0;
    let around = host::block(min.map(|x| x - m), max.map(|x| x + m), "Shell surround")?;
    let mut args =
        json!({"target": around, "tools": [tool], "operation": "cut", "keep_tools": true});
    if grow > 0.0 {
        args["offset"] = json!(grow);
        args["offset_edges"] = json!("round");
    }
    let reply = run("solid.combine", args)?;
    let mut pieces = vec![around];
    pieces.extend(
        reply["created_bodies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string),
    );
    if pieces.len() == 1 {
        return Ok(pieces.remove(0));
    }
    // The outer piece is as big as the block; the rest lie inside the tool.
    let sizes = host::boxes(&pieces.iter().map(String::as_str).collect::<Vec<_>>())?;
    let width = |k: usize| sizes[k].1[0] - sizes[k].0[0];
    let outer = (0..pieces.len())
        .max_by(|&a, &b| width(a).total_cmp(&width(b)))
        .unwrap_or(0);
    let outer = pieces.remove(outer);
    // A hollow's plug is a plain solid, unless something lies loose in the hollow.
    if surfaces(&pieces)? > 1 {
        return Err(PluginError::Unsupported(format!(
            "`{part}` has a separate piece loose inside its closed hollow, and a shell mold makes one hollow part: take that piece out, or mold it on its own"
        )));
    }
    run("solid.remove", json!({"bodies": pieces}))?;
    Ok(outer)
}

/// The tool of [`outside`] as one solid without hollows, grown: a smaller block less what is
/// outside. `part` is the picked body, for the refusal when it is in several pieces.
fn solid_of(
    part: &str,
    tool: &str,
    grow: f64,
    min: [f64; 3],
    max: [f64; 3],
    name: &str,
) -> Result<String, PluginError> {
    let around = outside(part, tool, grow, min, max)?;
    let m = grow + 1.0;
    let solid = host::block(min.map(|x| x - m), max.map(|x| x + m), name)?;
    let reply = run(
        "solid.combine",
        json!({"target": solid, "tools": [around], "operation": "cut"}),
    )?;
    if reply["created_bodies"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        return Err(PluginError::Unsupported(format!(
            "`{part}` is in separate pieces, and a shell mold makes one hollow part: join them, or mold one piece at a time"
        )));
    }
    Ok(solid)
}

/// The most closed surfaces that bound any of these bodies: 1 for a plain solid, 2 for one with a
/// closed hollow (or in two pieces).
fn surfaces(bodies: &[String]) -> Result<u64, PluginError> {
    let m = run("inspect.measure", json!({"bodies": bodies}))?;
    let bodies = m["bodies"].as_array().into_iter().flatten();
    Ok(bodies
        .filter_map(|b| b["kernel"]["shells"].as_u64())
        .max()
        .unwrap_or(1))
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    let r = plan::round;
    plan::check_wall(o.flange, o.keys, o.bolts).map_err(|e| {
        invalid(
            "flange",
            e.replace("thin", "narrow").replace("wall", "flange"),
        )
    })?;
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];

    step(0.0, "Reading the part")?;
    let (min, max, _) = host::solid_box(part)?;
    let smallest = (0..3)
        .map(|i| max[i] - min[i])
        .fold(f64::INFINITY, f64::min);
    if 2.0 * o.part_wall >= smallest {
        return Err(invalid(
            "part_wall",
            format!(
                "a {} mm wall leaves no hollow in a part {} mm across: make it less than {} mm",
                r(o.part_wall),
                r(smallest),
                r(smallest / 2.0)
            ),
        ));
    }
    let bounds = Bounds {
        min: f.local(min),
        max: f.local(max),
    };
    let shell = bounds.grown(o.wall);
    check_keys_clear_bolts(&shell, o.flange, o.keys, o.bolts).map_err(|e| invalid("flange", e))?;
    let hollow = surfaces(&parts)? > 1;
    let cavity = if hollow {
        solid_of(part, part, 0.0, min, max, "Shell cavity")?
    } else {
        host::copy(part, "Shell cavity")?
    };
    let (_, _, volume) = host::solid_box(&cavity)?;
    let mesh = host::part_mesh(&cavity, min, max)?;
    if open_share(&mesh, min, max) > OPEN_SHARE {
        return Err(PluginError::Unsupported(format!(
            "`{part}` is open: its inside reaches the outside, like a cup or a tube. Rotocasting forms only the outside of a closed part, so close the opening first, or fill the inside"
        )));
    }
    let (area, curvature) = area_and_curvature(&mesh);
    let resin = charge(area, curvature, volume, o.part_wall).ok_or_else(|| {
        invalid(
            "part_wall",
            format!(
                "by the estimate, the resin for a {} mm finished wall would fill the whole part and leave no hollow: make the finished wall thinner",
                r(o.part_wall)
            ),
        )
    })? / 1000.0;

    step(0.2, "Finding the parting plane")?;
    let local = mesh.local(f);
    let survey = Survey::new(&local, bounds, GRID);
    let parting = match o.parting {
        Parting::Widest => {
            near_middle(casting::flat_height(o.parting, &None, f, &survey)?, &bounds)
        }
        _ => casting::flat_height(o.parting, &None, f, &survey)?,
    };
    let undercuts = survey.undercuts(|_, _| parting);
    let vent = match &o.vent {
        Some(v) => {
            let mid = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0 + v.offset[i]);
            let [a, b, _] = f.local(mid);
            let start = vent_start(&local, a, b, v, parting).map_err(|e| invalid("vent", e))?;
            check_vent_opens(
                &cavity,
                f,
                (a, b),
                vent_slice(start, parting, v.top),
                v.diameter,
            )?;
            Some((a, b, start, v))
        }
        None => None,
    };

    step(0.3, "Growing the part by the wall")?;
    let mold = solid_of(part, &cavity, o.wall, min, max, "Shell mold")?;

    step(0.5, "Adding the flange")?;
    let thick = flange_thickness(o.wall, o.keys);
    let plate = Bounds {
        min: [
            shell.min[0] - o.flange,
            shell.min[1] - o.flange,
            parting - thick,
        ],
        max: [
            shell.max[0] + o.flange,
            shell.max[1] + o.flange,
            parting + thick,
        ],
    };
    let corner = |b: &[f64; 3]| f.world(b[0], b[1], b[2]);
    let flange = host::block(corner(&plate.min), corner(&plate.max), "Shell flange")?;
    run(
        "solid.combine",
        json!({"target": mold, "tools": [flange], "operation": "join"}),
    )?;
    host::cut(&mold, &[&cavity])?;
    let all = Bounds {
        min: [plate.min[0], plate.min[1], plate.min[2].min(shell.min[2])],
        max: [plate.max[0], plate.max[1], plate.max[2].max(shell.max[2])],
    };

    step(0.65, "Cutting the bolt holes and the vent")?;
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&mold, f, &shell, &all, o.flange, d)?,
        None => 0,
    };
    let vent_reply = match vent {
        Some((u, v, start, vent)) => {
            // `features::hole` runs 1 mm past the end it is given.
            let (from, to) = if vent.top {
                (start, all.max[2])
            } else {
                (all.min[2] - 1.0, start - 1.0)
            };
            let before = host::body_count()?;
            features::hole(&mold, f, u, v, from, to, vent.diameter)?;
            if host::body_count()? != before {
                return Err(invalid(
                    "vent",
                    "the vent would cut a loose piece off the shell there: move it, or make it smaller",
                ));
            }
            json!({"half": if vent.top { "top" } else { "bottom" }, "at": f.world(u, v, start).map(r), "diameter": vent.diameter})
        }
        None => Value::Null,
    };

    step(0.75, "Splitting the shell")?;
    let origin = f.world(bounds.mid(0), bounds.mid(1), parting);
    let reply = run(
        "solid.split_body",
        json!({"body": mold, "plane": {"origin": origin, "normal": f.normal()}}),
    )?;
    let other = host::created(&reply, "solid.split_body")?;
    if reply["created_bodies"]
        .as_array()
        .is_some_and(|a| a.len() > 1)
    {
        return Err(PluginError::Unsupported(format!(
            "the shell round `{part}` does not come apart in two halves on this plane: try another parting height or Opens along"
        )));
    }
    let b = host::boxes(&[&mold, &other])?;
    let (top, bottom) = if f.local(b[0].0)[2] > f.local(b[1].0)[2] {
        (mold, other)
    } else {
        (other, mold)
    };
    let top = host::rename(&top, "Shell top")?;
    let bottom = host::rename(&bottom, "Shell bottom")?;

    let mut keys = 0;
    if let Some((d, clearance)) = o.keys {
        step(0.85, "Adding the alignment keys")?;
        let at = plan::key_positions(&shell, o.flange, Side::High);
        features::keys(&top, &bottom, f, &at, |_, _| parting, d, clearance)?;
        keys = at.len();
    }

    host::colour(&top, TOP_COLOUR)?;
    host::colour(&bottom, BOTTOM_COLOUR)?;
    if o.hide_part {
        host::hide(&[part])?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    if o.lay_out {
        features::lay_out(&top, f, &all, parting)?;
    }
    step(1.0, "Done")?;
    host::reveal(&[&top, &bottom])?;

    let holds = volume / 1000.0;
    let volume_cm3 = amount(resin, holds);
    let weight_g = amount(resin * o.density, holds * o.density);
    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    let (draft_reply, draft_note) = features::draft_report(&mesh, f, o.draft);
    let mut notes = vec![format!(
        "the charge is an estimate, about {} cm³ ({} g) for a {} mm wall: it does not count what stays in the cup or leaks at the flange, and the wall comes out uneven. Try one part and weigh it",
        volume_cm3,
        weight_g,
        r(o.part_wall)
    )];
    notes.extend(undercut_note);
    notes.extend(draft_note);
    let size = corner(&all.max);
    let base = corner(&all.min);
    let size = [0, 1, 2].map(|i| r(size[i] - base[i]));
    Ok(json!({
        "summary": format!(
            "Made {top} and {bottom}, a {} mm shell round {part}, {} x {} x {} mm with its flange, opening along {}. Charge about {} cm³ ({} g) of resin (an estimate).",
            r(o.wall), size[0], size[1], size[2], f.axis_name(), volume_cm3, weight_g
        ),
        "part": part,
        "halves": {"top": top, "bottom": bottom},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": origin.map(r), "normal": f.normal()},
        "hollow_filled": hollow,
        "size_mm": size,
        "wall_mm": r(o.wall),
        "flange_mm": {"width": r(o.flange), "thickness_each_half": r(thick)},
        "keys": keys,
        "bolt_holes": bolt_holes,
        "vent": vent_reply,
        "charge": {
            "estimate": true, "wall_mm": r(o.part_wall), "density_g_cm3": o.density,
            "volume_cm3": volume_cm3, "weight_g": weight_g
        },
        "undercuts": undercut_reply,
        "draft": draft_reply,
        "host_calls": host::calls(),
        "notes": notes,
    }))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;
    use std::f64::consts::TAU;

    fn near(a: f64, b: f64, tolerance: f64) {
        assert!((a - b).abs() <= tolerance, "{a} is not {b}");
    }

    /// A ball of radius `r` as `n` slices of `2 n` triangles pairs, closed, its corners shared.
    fn ball(r: f64, n: usize) -> Mesh {
        let m = 2 * n;
        let mut points = vec![[0.0, 0.0, -r]];
        for i in 1..n {
            let a = PI * i as f64 / n as f64;
            points.extend((0..m).map(|j| {
                let b = TAU * j as f64 / m as f64;
                [r * a.sin() * b.cos(), r * a.sin() * b.sin(), -r * a.cos()]
            }));
        }
        points.push([0.0, 0.0, r]);
        let last = points.len() - 1;
        let at = |i: usize, j: usize| {
            if i == 0 {
                0
            } else if i == n {
                last
            } else {
                1 + (i - 1) * m + j % m
            }
        };
        let mut triangles = Vec::new();
        for i in 0..n {
            for j in 0..m {
                if i > 0 {
                    triangles.push([at(i, j), at(i, j + 1), at(i + 1, j)]);
                }
                if i + 1 < n {
                    triangles.push([at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)]);
                }
            }
        }
        Mesh { points, triangles }
    }

    #[test]
    fn a_boxs_charge_is_its_layer_worked_out_by_hand() {
        let m = cuboid([0.0, 0.0, 0.0], [20.0, 30.0, 40.0]);
        let (area, curvature) = area_and_curvature(&m);
        // 2 (20 x 30 + 30 x 40 + 40 x 20) = 5200; 12 edges, 360 mm in all, each turning 90 degrees.
        near(area, 5200.0, 1e-9);
        near(curvature, 360.0 * PI / 2.0 / 2.0, 1e-9);
        // 2 mm: 24000 - 16 x 26 x 36 = 9024 mm³. The estimate is a little over, never under.
        let c = charge(area, curvature, 24000.0, 2.0).unwrap();
        near(c, 10400.0 - 90.0 * PI * 4.0 + 32.0 / 3.0 * PI, 1e-6);
        assert!(c > 9024.0 && c < 9024.0 * 1.04, "{c}");
    }

    #[test]
    fn a_balls_charge_is_the_ball_less_a_smaller_one() {
        let (area, curvature) = area_and_curvature(&ball(25.0, 48));
        let whole = 4.0 / 3.0 * PI * 25f64.powi(3);
        // 4/3 pi (25³ - 22³) = 4.18879 x 4977 = 20847.6 mm³.
        let by_hand = whole - 4.0 / 3.0 * PI * 22f64.powi(3);
        near(by_hand, 20847.6, 0.1);
        near(
            charge(area, curvature, whole, 3.0).unwrap(),
            by_hand,
            0.01 * by_hand,
        );
    }

    #[test]
    fn a_wall_a_bar_cannot_hold_has_no_charge() {
        // 100 x 4 x 4 mm: no wall of 2 mm or more leaves a hollow. The layer's formula alone gives
        // less than the bar's 1600 mm³ at 4 mm, and less than nothing at 6 mm.
        let (area, curvature) = area_and_curvature(&cuboid([0.0; 3], [100.0, 4.0, 4.0]));
        for t in [2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0] {
            assert_eq!(charge(area, curvature, 1600.0, t), None, "{t} mm");
        }
        // 1 mm: 1600 - 98 x 2 x 2 = 1208 mm³.
        let c = charge(area, curvature, 1600.0, 1.0).unwrap();
        assert!(c > 1208.0 && c < 1208.0 * 1.1, "{c}");
    }

    #[test]
    fn an_inside_corner_turns_the_other_way() {
        // Two boxes side by side on shared corners would hide the edge; one L-shaped prism has it:
        // 10 deep, a 20 x 20 square less its 10 x 10 corner.
        let outline = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 10.0],
            [10.0, 10.0],
            [10.0, 20.0],
            [0.0, 20.0],
        ];
        let points = [0.0, 10.0]
            .iter()
            .flat_map(|&z| outline.iter().map(move |p| [p[0], p[1], z]))
            .collect();
        let mut triangles = vec![
            [0, 2, 1],
            [0, 3, 2],
            [0, 4, 3],
            [0, 5, 4],
            [6, 7, 8],
            [6, 8, 9],
            [6, 9, 10],
            [6, 10, 11],
        ];
        for i in 0..6 {
            let j = (i + 1) % 6;
            triangles.extend([[i, j, j + 6], [i, j + 6, i + 6]]);
        }
        let (area, curvature) = area_and_curvature(&Mesh { points, triangles });
        // 2 x 300 + 80 x 10; edges out: 2 x 80 + 5 x 10 mm, in: 10 mm.
        near(area, 1400.0, 1e-9);
        near(curvature, (210.0 - 10.0) * PI / 4.0, 1e-9);
    }

    /// A box with walls `t` thick round a hollow open at the top: floor and four walls.
    fn cup(t: f64) -> Mesh {
        let b = |a, b| cuboid(a, b);
        Mesh::merged(&[
            b([0.0, 0.0, 0.0], [40.0, 40.0, t]),
            b([0.0, 0.0, t], [t, 40.0, 30.0]),
            b([40.0 - t, 0.0, t], [40.0, 40.0, 30.0]),
            b([t, 0.0, t], [40.0 - t, t, 30.0]),
            b([t, 40.0 - t, t], [40.0 - t, 40.0, 30.0]),
        ])
    }

    #[test]
    fn a_cup_and_a_tube_are_open_and_a_box_or_an_l_is_not() {
        let share = |m: &Mesh| {
            let (a, b) = m.bounds();
            open_share(m, a, b)
        };
        assert!(share(&cup(2.0)) > 0.7);
        // The tube: the cup without its floor.
        let whole = cup(2.0);
        let tube = Mesh {
            points: whole.points[8..].to_vec(),
            triangles: whole.triangles[12..]
                .iter()
                .map(|t| t.map(|i| i - 8))
                .collect(),
        };
        assert!(share(&tube) > 0.7);
        assert_eq!(share(&cuboid([0.0; 3], [40.0, 40.0, 30.0])), 0.0);
        let l = Mesh::merged(&[
            cuboid([0.0; 3], [40.0, 40.0, 5.0]),
            cuboid([0.0, 0.0, 5.0], [5.0, 40.0, 30.0]),
        ]);
        assert_eq!(share(&l), 0.0);
        // A shallow pocket in a thick block is part of its outside.
        assert!(share(&cup(12.0)) < OPEN_SHARE);
    }

    #[test]
    fn the_flange_holds_the_keys_sockets() {
        assert_eq!(flange_thickness(4.0, None), 4.0);
        near(flange_thickness(4.0, Some((6.0, 0.2))), 4.7, 1e-9);
        assert_eq!(flange_thickness(8.0, Some((6.0, 0.2))), 8.0);
    }

    #[test]
    fn keys_that_would_run_into_the_bolt_holes_are_refused() {
        // The 30 x 20 x 10 block along X with a 1 mm wall: 22 x 12 mm across.
        let shell = Bounds {
            min: [-1.0; 3],
            max: [21.0, 11.0, 31.0],
        };
        let check = |flange, keys, bolts| check_keys_clear_bolts(&shell, flange, keys, bolts);
        // A 9.5 mm socket, a 9.5 mm hole and 1.5 mm between: 20.5 mm apart, so (12 + 29) / 2.
        let (keys, bolts) = (Some((18.6, 0.2)), Some(19.0));
        let e = check(22.0, keys, bolts).unwrap_err();
        assert!(e.contains("make the flange at least 29 mm"), "{e}");
        assert!(check(28.9, keys, bolts).is_err());
        assert!(check(29.0, keys, bolts).is_ok());
        assert!(check(22.0, None, bolts).is_ok() && check(22.0, keys, None).is_ok());
        // The layout agrees: at that width the nearest key and hole are 20.5 mm apart.
        let nearest = plan::key_positions(&shell, 29.0, Side::High)
            .iter()
            .flat_map(|k| {
                plan::bolt_positions(&shell, 29.0)
                    .into_iter()
                    .map(move |b| (k.0 - b.0).hypot(k.1 - b.1))
            })
            .fold(f64::INFINITY, f64::min);
        near(nearest, 20.5, 1e-9);
    }

    #[test]
    fn a_small_charge_does_not_read_zero() {
        let amount = |x| amount(x, f64::INFINITY);
        assert_eq!(amount(0.02815), 0.028);
        assert_eq!(amount(0.0296), 0.03);
        assert_eq!(amount(0.449), 0.45);
        assert_eq!(amount(1.26), 1.3);
        assert_eq!(amount(123.44), 123.4);
        assert_eq!(amount(0.0), 0.0);
    }

    #[test]
    fn a_rounded_charge_is_always_less_than_the_cavity_holds() {
        // The 10.6 x 10 x 10 mm bar with a 2.65 mm wall: 1.0564 of its 1.06 cm³, not 1.1.
        let (area, curvature) = area_and_curvature(&cuboid([0.0; 3], [10.6, 10.0, 10.0]));
        let c = charge(area, curvature, 1060.0, 2.65).unwrap() / 1000.0;
        near(c, 1.0564, 1e-4);
        assert_eq!(amount(c, 1.06), 1.056);
        assert_eq!(amount(c, 1.0595), 1.056);
        assert_eq!(amount(c, 1.1), 1.06);
        assert_eq!(amount(c, 1.2), 1.1);
        // The block with a 3.9 mm wall: 5.961 of its 6 cm³, however its volume is measured.
        for most in [5.9999999, 6.0, 6.0000001] {
            assert_eq!(amount(5.9614, most), 5.96);
        }
    }

    #[test]
    fn a_charge_leaves_a_hollow_at_every_size_wall_and_density() {
        let mut given = 0;
        for size in [[1.0; 3], [3.3, 2.7, 9.1], [30.0, 20.0, 10.0], [100.0, 4.0, 4.0], [333.0, 250.0, 90.0]] {
            let (area, curvature) = area_and_curvature(&cuboid([0.0; 3], size));
            let volume = size[0] * size[1] * size[2];
            let widest = size.iter().copied().fold(f64::INFINITY, f64::min) / 2.0;
            // The thickest wall that still leaves a hollow, by halving, and walls up to a hair of it.
            let (mut low, mut high) = (0.0, widest);
            for _ in 0..60 {
                let t = (low + high) / 2.0;
                if charge(area, curvature, volume, t).is_some() { low = t } else { high = t }
            }
            let near_limit = (1..12).map(|k| low * (1.0 - 10f64.powi(-k)));
            for t in (1..400).map(|k| widest * k as f64 / 400.0).chain(near_limit).chain([low]) {
                let Some(layer) = charge(area, curvature, volume, t) else { continue };
                for density in [0.013, 0.9, 1.0, 1.05, 1.1, 7.7] {
                    let (x, most) = (layer / 1000.0 * density, volume / 1000.0 * density);
                    let shown = amount(x, most);
                    assert!(shown > 0.0 && shown < most, "{size:?} {t} mm: {shown} of {most}");
                    assert!((shown / x - 1.0).abs() < 0.051, "{size:?} {t} mm: {shown} for {x}");
                    given += 1;
                }
            }
        }
        assert!(given > 5000, "{given}");
    }

    #[test]
    fn a_widest_height_within_half_a_slice_of_the_middle_is_the_middle() {
        let b = Bounds {
            min: [0.0; 3],
            max: [10.0, 10.0, 48.0],
        };
        assert_eq!(near_middle(24.5, &b), 24.0);
        assert_eq!(near_middle(25.5, &b), 25.5);
        assert_eq!(near_middle(0.0, &b), 0.0);
    }

    #[test]
    fn the_vent_opens_into_the_cavity_or_is_refused() {
        // A 40 x 40 x 10 slab with a 10 x 10 x 20 post on its middle, parted at 10.
        let m = Mesh::merged(&[
            cuboid([0.0; 3], [40.0, 40.0, 10.0]),
            cuboid([15.0, 15.0, 10.0], [25.0, 25.0, 30.0]),
        ]);
        let vent = |top, diameter| Vent {
            offset: [0.0; 3],
            diameter,
            top,
        };
        near(
            vent_start(&m, 20.0, 20.0, &vent(true, 3.0), 10.0).unwrap(),
            29.8,
            1e-9,
        );
        near(
            vent_start(&m, 20.0, 20.0, &vent(false, 3.0), 10.0).unwrap(),
            0.2,
            1e-9,
        );
        // Wider than the post: down to the slab beside it.
        near(
            vent_start(&m, 20.0, 20.0, &vent(true, 14.0), 10.0).unwrap(),
            9.8,
            1e-9,
        );
        // Half off the part; and over the slab when only the post is in the top half.
        assert!(
            vent_start(&m, 39.5, 20.0, &vent(true, 3.0), 10.0)
                .unwrap_err()
                .contains("not over the part")
        );
        assert!(
            vent_start(&m, 5.0, 20.0, &vent(true, 3.0), 20.0)
                .unwrap_err()
                .contains("does not reach into the top half")
        );
    }

    #[test]
    fn a_vent_never_cuts_into_the_other_half() {
        // 0.1 mm of a 40 x 40 slab stands above the parting, 10 mm of it below: the overlap ends in
        // the cavity. With nothing below, it would end in the bottom half's wall.
        let slab = |low, high| cuboid([0.0, 0.0, low], [40.0, 40.0, high]);
        let start = |m: &Mesh, top| {
            let vent = Vent {
                offset: [0.0; 3],
                diameter: 3.0,
                top,
            };
            vent_start(m, 20.0, 20.0, &vent, 0.0)
        };
        near(start(&slab(-10.0, 0.1), true).unwrap(), -0.1, 1e-9);
        near(start(&slab(-0.1, 10.0), false).unwrap(), 0.1, 1e-9);
        let e = start(&slab(0.0, 0.1), true).unwrap_err();
        assert!(e.contains("cut into the bottom half"), "{e}");
        let e = start(&slab(-0.1, 0.0), false).unwrap_err();
        assert!(e.contains("cut into the top half"), "{e}");
        // Deep enough in its own half, it needs nothing in the other.
        near(start(&slab(0.0, 0.2), true).unwrap(), 0.0, 1e-9);
    }

    #[test]
    fn a_vent_is_checked_all_round_and_not_only_at_points() {
        // The 30 x 20 x 10 block turned 15 degrees about its middle, parted 0.1 mm under its top. A
        // vent 2.25 mm off the middle along Y is 10 - 2.25 cos 15 = 7.827 mm from the long side, and
        // that place, at 105 degrees, lies between two of the points looked at (90 and 120).
        let (s, c) = 15f64.to_radians().sin_cos();
        let mut m = cuboid([-15.0, -10.0, 0.0], [15.0, 10.0, 10.0]);
        for p in &mut m.points {
            *p = [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]];
        }
        let start = |diameter, parting| {
            let vent = Vent {
                offset: [0.0; 3],
                diameter,
                top: true,
            };
            vent_start(&m, 0.0, 2.25, &vent, parting)
        };
        // It is the same with the parting far below, where the vent stays in the top half.
        for parting in [9.9, 5.0] {
            for diameter in [15.66, 16.0, 40.0] {
                let e = start(diameter, parting).unwrap_err();
                assert!(e.contains("not over the part"), "{e}");
            }
            near(start(15.65, parting).unwrap(), 9.8, 1e-9);
        }
    }

    #[test]
    fn a_vent_fits_up_to_the_side_whichever_way_the_part_is_turned() {
        // The same block at every angle: a vent on its middle fits up to 20 mm, its width.
        for degrees in 0..90 {
            let (s, c) = f64::from(degrees).to_radians().sin_cos();
            let mut m = cuboid([-15.0, -10.0, 0.0], [15.0, 10.0, 10.0]);
            for p in &mut m.points {
                *p = [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]];
            }
            for top in [true, false] {
                let start = |diameter| {
                    let vent = Vent {
                        offset: [0.0; 3],
                        diameter,
                        top,
                    };
                    vent_start(&m, 0.0, 0.0, &vent, 5.0)
                };
                near(start(19.9999).unwrap(), if top { 9.8 } else { 0.2 }, 1e-9);
                assert!(start(20.0001).is_err(), "{degrees} degrees");
            }
        }
    }

    #[test]
    fn a_vent_goes_past_a_recess_and_not_through_a_thin_part() {
        let vent = |diameter| Vent {
            offset: [0.0; 3],
            diameter,
            top: true,
        };
        // One surface with a pocket: 2 mm deep, 2 mm across, 1.25 mm off the middle.
        let slab = cuboid([-20.0, -20.0, 0.0], [20.0, 20.0, 10.0]);
        let mut pocket = cuboid([0.25, -1.0, 8.0], [2.25, 1.0, 10.0]);
        pocket.triangles.iter_mut().for_each(|t| t.swap(0, 1));
        let m = Mesh::merged(&[slab, pocket]);
        near(vent_start(&m, 0.0, 0.0, &vent(0.4), 5.0).unwrap(), 9.8, 1e-9);
        near(vent_start(&m, 0.0, 0.0, &vent(0.6), 5.0).unwrap(), 7.8, 1e-9);
        let e = vent_start(&m, 0.0, 0.0, &vent(0.6), 9.0).unwrap_err();
        assert!(e.contains("does not reach into the top half"), "{e}");
        // 0.1 mm thick, all of it well above the parting: the vent would cut the wall under it.
        let sheet = cuboid([-20.0, -20.0, 9.9], [20.0, 20.0, 10.0]);
        let e = vent_start(&sheet, 0.0, 0.0, &vent(3.0), 0.0).unwrap_err();
        assert!(e.contains("so thin there"), "{e}");
    }

    #[test]
    fn the_surfaces_heights_in_a_cylinder_are_exact() {
        let post = cuboid([3.0, -1.0, 0.0], [5.0, 1.0, 2.0]);
        assert_eq!(surface_heights(&post, 0.0, 0.0, 3.1), vec![(0.0, 2.0)]);
        assert_eq!(surface_heights(&post, 0.0, 0.0, 3.0), vec![]);
        // Wide faces over the axis, no edge near it.
        let slab = cuboid([-50.0, -50.0, 0.0], [50.0, 50.0, 2.0]);
        assert_eq!(surface_heights(&slab, 1.0, 2.0, 3.0), vec![(0.0, 0.0), (2.0, 2.0)]);
        // Against many points of each triangle: a ball, off its middle, and a slanted block.
        let mut block = cuboid([-15.0, -10.0, 0.0], [15.0, 10.0, 10.0]);
        for p in &mut block.points {
            *p = [p[0] * 0.8 - p[2] * 0.6, p[1], p[0] * 0.6 + p[2] * 0.8];
        }
        for (mesh, u, v, r) in [(ball(25.0, 8), 7.0, 3.0, 4.0), (block.clone(), 1.0, 2.0, 3.0), (block, 9.0, 8.0, 5.0)] {
            for t in &mesh.triangles {
                let p = t.map(|i| sub(mesh.points[i], [u, v, 0.0]));
                let n = 200;
                let mut seen: Option<(f64, f64)> = None;
                for i in 0..=n {
                    for j in 0..=n - i {
                        let (a, b) = (i as f64 / n as f64, j as f64 / n as f64);
                        let q = [0, 1, 2].map(|k| p[0][k] + a * (p[1][k] - p[0][k]) + b * (p[2][k] - p[0][k]));
                        if q[0].hypot(q[1]) < r {
                            let (low, high) = seen.unwrap_or((q[2], q[2]));
                            seen = Some((low.min(q[2]), high.max(q[2])));
                        }
                    }
                }
                match (triangle_heights(&p, r), seen) {
                    (Some(a), Some(b)) => {
                        assert!(a.0 <= b.0 + 1e-9 && a.1 >= b.1 - 1e-9, "{a:?} {b:?}");
                        assert!(b.0 - a.0 < 0.5 && a.1 - b.1 < 0.5, "{a:?} {b:?}");
                    }
                    (None, Some(b)) => panic!("missed {b:?}"),
                    // The points can miss a corner of a triangle that only just reaches in.
                    (a, None) => assert!(a.is_none_or(|a| a.1 - a.0 < 0.5), "{a:?}"),
                }
            }
        }
    }

    #[test]
    fn the_slice_checked_is_in_the_vent_and_ends_before_the_parting() {
        let close = |a: (f64, f64), b: (f64, f64)| {
            near(a.0, b.0, 1e-9);
            near(a.1, b.1, 1e-9);
        };
        close(vent_slice(9.8, 5.0, true), (9.81, 9.83));
        close(vent_slice(0.2, 5.0, false), (0.17, 0.19));
        // Past the parting plane, all the way to it: the vent runs through the cavity there.
        close(vent_slice(9.8, 9.95, true), (9.81, 9.94));
        close(vent_slice(0.2, 0.05, false), (0.06, 0.19));
    }

    #[test]
    fn an_unchecked_vent_is_not_a_clear_one() {
        let reply = json!({"interferences": [{"volume_mm3": 1.5}], "unchecked": []});
        assert_eq!(share_inside(&reply, 2.0), Ok(0.75));
        assert_eq!(share_inside(&json!({"interferences": [], "unchecked": []}), 2.0), Ok(0.0));
        assert!(share_inside(&json!({"interferences": [], "unchecked": [{"reason": "out of time"}]}), 2.0).is_err());
        assert!(share_inside(&json!({}), 2.0).is_err());
    }

    /// The bodies' whole volume a case in tests/ expects.
    fn expected(case: &str) -> f64 {
        let case: Value = serde_json::from_str(case).unwrap();
        case["expect"]["model"]["total"]["volume_mm3"]
            .as_f64()
            .unwrap()
    }

    /// The two cases without keys and holes, worked out by hand: the part, the layer round it
    /// (grown with round edges), and the flange outside that.
    #[test]
    fn the_cases_volumes_are_the_ones_worked_out_by_hand() {
        // The 30 x 20 x 10 block, 4 mm all round: six slabs, twelve quarter rounds, eight eighths of a ball.
        let layer = 2200.0 * 4.0 + PI * 16.0 * (30.0 + 20.0 + 10.0) + 4.0 / 3.0 * PI * 64.0;
        // The flange: 62 x 52, 4 mm each way from the middle, less the shell's 38 x 28 section with 4 mm corners.
        let flange = 8.0 * (62.0 * 52.0 - (38.0 * 28.0 - (4.0 - PI) * 16.0));
        near(
            expected(include_str!("../tests/shell-block-plain.json")),
            6000.0 + layer + flange,
            0.5,
        );

        // The float: a 25 mm radius, 80 mm long, its ends rounded by 18 mm. A rounded end is a disc
        // of 7 mm growing by a quarter circle: pi (7² x 18 + 2 x 7 x pi 18²/4 + 2/3 x 18³).
        let ended = |disc: f64, round: f64, radius: f64, straight: f64| {
            2.0 * PI
                * (disc * disc * round
                    + 2.0 * disc * PI * round * round / 4.0
                    + 2.0 / 3.0 * round.powi(3))
                + PI * radius * radius * straight
        };
        let part = ended(7.0, 18.0, 25.0, 44.0);
        near(part, 138750.0, 5.0);
        // Grown by 4 mm it is the same shape, 29 mm in radius with 22 mm rounds; its flange is 82 mm square.
        let grown = ended(7.0, 22.0, 29.0, 44.0);
        let flange = 8.0 * (82.0 * 82.0 - PI * 29.0 * 29.0);
        // The part itself stays in the design, and the shell is the grown shape less the part.
        near(
            expected(include_str!("../tests/shell-float-plain.json")),
            part + (grown - part) + flange,
            0.5,
        );
    }
}
