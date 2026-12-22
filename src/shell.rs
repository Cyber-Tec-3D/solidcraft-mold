//! The shell mold for cold rotocasting: two thin halves round the outside of a part, that a
//! measured charge of resin is turned in by hand or machine until it has set on their walls. Only
//! the outside of the part counts, so there is no core, spout or runner.
//!
//! 1. fill the part's closed hollow, if it has one, and refuse a part open to the outside (a cup);
//! 2. find the parting plane (the widest section, or a height) and the undercuts;
//! 3. grow the part by the wall, join the flange plate at the parting plane, cut the part out;
//! 4. cut the bolt holes, split on the parting plane, refuse a half with the cavity still closed
//!    inside it, add the keys;
//! 5. estimate the charge from the outside's area and curvature, how thick the part is at each
//!    place, and the wall asked for.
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
/// Smooth-Cast 65D's specific gravity (g/cc), from Smooth-On's Technical Reference Chart, Urethane
/// Plastic. Smooth-On's Smooth-Cast 300 Series bulletin refers roto casting to that resin.
const DENSITY: f64 = 1.05;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub frame: Frame,
    pub parting: Parting,
    pub wall: f64,
    pub flange: f64,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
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

/// How far off (%) the charge is said to be, high or low: when it fills up to half of the part, and
/// when it fills more. Against exact distances on 25 parts, with walls of 0.5 to 5 mm, the most was
/// 8 % and 16 %. That is what was seen, not a bound that can be proved.
fn tolerance(resin: f64, volume: f64) -> u32 {
    if resin <= 0.5 * volume { 10 } else { 20 }
}

/// Points over the surface that [`charge`] measures the part's depth at.
const DEPTHS: usize = 1000;

/// About how much resin makes a wall `t` thick inside `mesh`, which holds `volume` (mm³): the layer
/// under a surface, A t - M t² + 4/3 pi t³, exact on a ball and a few percent high on sharp corners.
/// Each place's wall is no thicker than half the part there: a thin plate or rod fills from both
/// sides, and its layer must not be counted twice. The depth is measured straight in from points
/// spread evenly over the surface. None when no hollow is left, or next to none: the layer fills the
/// part, or the wall is past the most the layer comes to and fills over 0.9 of it (a judgement).
fn charge(mesh: &Mesh, volume: f64, t: f64) -> Option<f64> {
    let (area, curvature) = area_and_curvature(mesh);
    // The layer grows until the surface inside it has shrunk to nothing (its slope is 0), then falls.
    let root = curvature * curvature - 4.0 * PI * area;
    let first = if curvature > 0.0 && root >= 0.0 {
        (curvature - root.sqrt()) / (4.0 * PI)
    } else {
        f64::INFINITY
    };
    let layer = |t: f64| (area * t - curvature * t * t + 4.0 / 3.0 * PI * t.powi(3)).min(area * t);
    let (mut sum, mut seen, mut k) = (0.0, 0.0, 0);
    for corners in &mesh.triangles {
        let [a, b, c] = corners.map(|i| mesh.points[i]);
        let n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        seen += len / 2.0;
        while k < DEPTHS && (k as f64 + 0.5) * area < seen * DEPTHS as f64 {
            // The next point of an even spread (the R2 sequence), folded into the triangle.
            let (mut u, mut v) = (
                (k as f64 * 0.754877666).fract(),
                (k as f64 * 0.569840291).fract(),
            );
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            k += 1;
            let p = [0, 1, 2].map(|i| a[i] + u * (b[i] - a[i]) + v * (c[i] - a[i]));
            let depth = way_out(mesh, p, n.map(|x| -x / len));
            sum += layer(t.min(depth / 2.0).min(first));
        }
    }
    let resin = sum / k.max(1) as f64;
    // Within rounding of the whole part is the whole part.
    let full = resin >= volume * (1.0 - 1e-6) || (t >= first && resin > 0.9 * volume);
    (resin > 0.0 && !full).then_some(resin)
}

/// How far from `p`, a point on the surface, the ray along `way` leaves the part.
fn way_out(mesh: &Mesh, p: [f64; 3], way: [f64; 3]) -> f64 {
    let hit = |corners: &[usize; 3]| {
        let [a, b, c] = corners.map(|i| mesh.points[i]);
        let (e, g, s) = (sub(b, a), sub(c, a), sub(p, a));
        let h = cross(way, g);
        let det = dot(e, h);
        // Only a face the ray leaves by.
        if det >= -1e-12 {
            return None;
        }
        let q = cross(s, e);
        let (u, v) = (dot(s, h) / det, dot(way, q) / det);
        let d = dot(g, q) / det;
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && d > 1e-6).then_some(d)
    };
    mesh.triangles
        .iter()
        .filter_map(hit)
        .fold(f64::INFINITY, f64::min)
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
    Ok(surfaces_in(&run("inspect.measure", json!({"bodies": bodies}))?))
}

/// [`surfaces`], from a reply of `inspect.measure`.
fn surfaces_in(measured: &Value) -> u64 {
    let bodies = measured["bodies"].as_array().into_iter().flatten();
    bodies
        .filter_map(|b| b["kernel"]["shells"].as_u64())
        .max()
        .unwrap_or(1)
}

/// The whole surface area of the bodies in a reply of `inspect.measure`.
fn area_in(measured: &Value) -> Result<f64, PluginError> {
    measured["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| b["area_mm2"].as_f64())
        .sum::<Option<f64>>()
        .ok_or_else(|| PluginError::Trap("the shell's area could not be measured".into()))
}

/// How much of the cavity a split opens (mm²), from the finished halves: the flange's outline on
/// the parting plane, less the bolt holes and the halves' own section there. The split gave each
/// half that section as a new face, so it is half of what the area grew by.
fn opening(plate: &Bounds, holes: usize, hole: f64, before: f64, after: f64) -> f64 {
    plate.size(0) * plate.size(1)
        - holes as f64 * PI * hole * hole / 4.0
        - (after - before) / 2.0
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
    let resin = charge(&mesh, volume, o.part_wall).ok_or_else(|| {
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
    // A plane at the part's end opens the cavity only where the part has a flat face there: a base a
    // little tilted or crowned, or a raised mark under it, leaves the halves closed or nearly so.
    // The two limits, 90 % and 1 % of the widest section, are a judgement, not from a standard, and
    // are counted in columns of the grid, so they are coarse.
    let heights = plan::sample_heights(&bounds, SLICES as usize);
    let counts = survey.counts(&heights);
    let most = counts.iter().copied().max().unwrap_or(0);
    // The columns open just over the plane or just under it, whichever is more.
    let e = 1e-5 * bounds.size(2);
    let open = survey.counts(&[parting - e, parting + e]).into_iter().max().unwrap_or(0);
    let parting = if o.parting == Parting::Widest && 10 * open < 9 * most {
        // Not a flat face as wide as the part: the nearest of the widest slices.
        (0..heights.len())
            .filter(|&k| counts[k] == most)
            .map(|k| heights[k])
            .min_by(|a, b| (a - parting).abs().total_cmp(&(b - parting).abs()))
            .unwrap_or(parting)
    } else {
        parting
    };
    if o.parting != Parting::Widest && 100 * open < most {
        return Err(invalid(
            "parting_height",
            "at that height the parting plane only touches the part, so the mold would have no opening to pour the resin in: move it into the part, or use the widest section",
        ));
    }
    let undercuts = survey.undercuts(|_, _| parting);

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

    step(0.65, "Cutting the bolt holes")?;
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&mold, f, &shell, &all, o.flange, d)?,
        None => 0,
    };

    step(0.75, "Splitting the shell")?;
    let origin = f.world(bounds.mid(0), bounds.mid(1), parting);
    let before = area_in(&run("inspect.measure", json!({"bodies": [mold]}))?)?;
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
    // The finished halves, not the plan, say whether the cavity is open. A plane that meets only an
    // edge of the part leaves it as a closed hollow in one half. One that meets only a point does too,
    // but the hollow and the outside share that point and count as one surface, so the opening is
    // measured as well, against the same 1 % of the widest section as above.
    let measured = run("inspect.measure", json!({"bodies": [mold, other]}))?;
    let widest = most as f64 / (GRID * GRID) as f64 * bounds.size(0) * bounds.size(1);
    let opened = opening(
        &plate,
        bolt_holes,
        o.bolts.unwrap_or(0.0),
        before,
        area_in(&measured)?,
    );
    if surfaces_in(&measured) > 1 || opened < 0.01 * widest {
        return Err(PluginError::Unsupported(format!(
            "the split does not open the cavity: it stays closed, or nearly so, inside one half of the shell round `{part}`, so no resin could go in and no casting come out. Choose another parting height, further into the part, or the widest section"
        )));
    }
    let b = host::boxes_in(&measured, &[&mold, &other])?;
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
    let off = tolerance(resin, holds);
    let weight_g = amount(resin * o.density, holds * o.density);
    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    let (draft_reply, draft_note) = features::draft_report(&mesh, f, o.draft);
    let mut notes = vec![format!(
        "the charge is an estimate, not an exact amount: about {} cm³ ({} g) for an even {} mm wall, give or take about {} %. Places thinner than two walls come out solid, and that is counted. What stays in the cup or leaks at the flange is not, and the wall comes out uneven. Try one part and weigh it",
        volume_cm3,
        weight_g,
        r(o.part_wall),
        off
    )];
    notes.extend(undercut_note);
    notes.extend(draft_note);
    let size = corner(&all.max);
    let base = corner(&all.min);
    let size = [0, 1, 2].map(|i| r(size[i] - base[i]));
    Ok(json!({
        "summary": format!(
            "Made {top} and {bottom}, a {} mm shell round {part}, {} x {} x {} mm with its flange, opening along {}. Charge about {} cm³ ({} g) of resin (an estimate, give or take about {} %).",
            r(o.wall), size[0], size[1], size[2], f.axis_name(), volume_cm3, weight_g, off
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
        "charge": {
            "estimate": true, "tolerance_percent": off, "wall_mm": r(o.part_wall), "density_g_cm3": o.density,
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
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    #[test]
    fn a_boxs_charge_is_its_layer_worked_out_by_hand() {
        let m = cuboid([0.0, 0.0, 0.0], [20.0, 30.0, 40.0]);
        let (area, curvature) = area_and_curvature(&m);
        // 2 (20 x 30 + 30 x 40 + 40 x 20) = 5200; 12 edges, 360 mm in all, each turning 90 degrees.
        near(area, 5200.0, 1e-9);
        near(curvature, 360.0 * PI / 2.0 / 2.0, 1e-9);
        // 2 mm: 24000 - 16 x 26 x 36 = 9024 mm³. The estimate is a little over, never under.
        let c = charge(&m, 24000.0, 2.0).unwrap();
        near(c, 10400.0 - 90.0 * PI * 4.0 + 32.0 / 3.0 * PI, 1e-6);
        assert!(c > 9024.0 && c < 9024.0 * 1.04, "{c}");
    }

    #[test]
    fn a_balls_charge_is_the_ball_less_a_smaller_one() {
        let m = ball(25.0, 48);
        let whole = 4.0 / 3.0 * PI * 25f64.powi(3);
        // 4/3 pi (25³ - 22³) = 4.18879 x 4977 = 20847.6 mm³.
        let by_hand = whole - 4.0 / 3.0 * PI * 22f64.powi(3);
        near(by_hand, 20847.6, 0.1);
        near(
            charge(&m, whole, 3.0).unwrap(),
            by_hand,
            0.01 * by_hand,
        );
    }

    /// A block standing in the middle of a square plate, both from Z 0, as one closed surface.
    fn block_on_plate(plate: f64, thick: f64, block: f64, height: f64) -> Mesh {
        let (a, b) = ((plate - block) / 2.0, (plate + block) / 2.0);
        let square = |lo: f64, hi: f64, z: f64| [[lo, lo, z], [hi, lo, z], [hi, hi, z], [lo, hi, z]];
        // Four rings of four corners: the plate's bottom and top, the block's foot and top.
        let points = [
            square(0.0, plate, 0.0),
            square(0.0, plate, thick),
            square(a, b, thick),
            square(a, b, height),
        ]
        .concat();
        let mut triangles = vec![[0, 2, 1], [0, 3, 2], [12, 13, 14], [12, 14, 15]];
        for ring in 0..3 {
            for i in 0..4 {
                let (p, q) = (4 * ring + i, 4 * ring + (i + 1) % 4);
                triangles.extend([[p, q, q + 4], [p, q + 4, p + 4]]);
            }
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    /// A round rod of radius `r` along Z, closed, with `n` flat sides.
    fn rod(r: f64, length: f64, n: usize) -> Mesh {
        let mut points = vec![[0.0, 0.0, 0.0], [0.0, 0.0, length]];
        for i in 0..n {
            let a = TAU * i as f64 / n as f64;
            points.extend([0.0, length].map(|z| [r * a.cos(), r * a.sin(), z]));
        }
        let mut triangles = Vec::new();
        for i in 0..n {
            let (p, q) = (2 + 2 * i, 2 + 2 * ((i + 1) % n));
            triangles.extend([[0, q, p], [1, p + 1, q + 1], [p, q, q + 1], [p, q + 1, p + 1]]);
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    /// The solid less its hollow, by hand, for the default 2 mm wall and one more, within the
    /// tolerance that the reply gives.
    #[test]
    fn the_charge_is_near_the_volumes_worked_out_by_hand() {
        let round = |r: f64| 4.0 / 3.0 * PI * r.powi(3);
        let on_3 = block_on_plate(80.0, 3.0, 30.0, 30.0);
        let on_2 = block_on_plate(100.0, 2.0, 40.0, 40.0);
        let block = cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        for (name, mesh, volume, wall, by_hand) in [
            // The plate fills: 80 x 80 x 3 + 30 x 30 x 27 = 43500, less a hollow of 26 x 26 x 26 =
            // 17576. (The hollow is up to 0.3 mm wider at its foot, 9 mm³ in all, left out here.)
            ("block on a 3 mm plate", &on_3, 43500.0, 2.0, 25924.0),
            // 43500 - 24 x 24 x 24: the hollow starts at the plate's top.
            ("the same, 3 mm wall", &on_3, 43500.0, 3.0, 29676.0),
            // 100 x 100 x 2 + 40 x 40 x 38 = 80800, less 36 x 36 x 36 = 46656.
            ("cube on a 2 mm plate", &on_2, 80800.0, 2.0, 34144.0),
            // 6000 - 26 x 16 x 6.
            ("plain block", &block, 6000.0, 2.0, 3504.0),
            // 6000 - 24 x 14 x 4.
            ("the same, 3 mm wall", &block, 6000.0, 3.0, 4656.0),
            // 4/3 pi (15³ - 13³) = 4.18879 x 1178 = 4934.4: the 30 mm test part `ball`.
            ("ball", &ball(15.0, 48), round(15.0), 2.0, 4934.4),
        ] {
            let c = charge(mesh, volume, wall).unwrap_or_else(|| panic!("{name}: refused"));
            let off = 100.0 * (c / by_hand - 1.0);
            assert!(off.abs() <= f64::from(tolerance(c, volume)), "{name}: {c}, {off} % off");
            // Closer than the reply says, so that a change for the worse shows here.
            assert!(off.abs() <= 8.0, "{name}: {c}, {off} % off");
        }
    }

    #[test]
    fn a_thin_rod_that_fills_has_no_charge() {
        // 4 mm across: a 2 mm wall or more leaves no hollow in its 1257 mm³.
        let m = rod(2.0, 100.0, 96);
        let volume = PI * 4.0 * 100.0;
        for t in [2.0, 2.5, 3.0, 4.0] {
            assert_eq!(charge(&m, volume, t), None, "{t} mm");
        }
        // 1 mm: 1256.6 - pi x 1 x 98 = 948.8 mm³.
        let c = charge(&m, volume, 1.0).unwrap();
        near(c, 948.8, 0.02 * 948.8);
    }

    #[test]
    fn the_tolerance_grows_when_the_charge_fills_over_half() {
        assert_eq!((tolerance(1.0, 10.0), tolerance(5.0, 10.0), tolerance(5.1, 10.0)), (10, 10, 20));
    }

    #[test]
    fn a_wall_a_bar_cannot_hold_has_no_charge() {
        // 100 x 4 x 4 mm: no wall of 2 mm or more leaves a hollow. The layer's formula alone gives
        // less than the bar's 1600 mm³ at 4 mm, and less than nothing at 6 mm.
        let m = cuboid([0.0; 3], [100.0, 4.0, 4.0]);
        for t in [2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0] {
            assert_eq!(charge(&m, 1600.0, t), None, "{t} mm");
        }
        // 1 mm: 1600 - 98 x 2 x 2 = 1208 mm³.
        let c = charge(&m, 1600.0, 1.0).unwrap();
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
        let (area, curvature) = area_and_curvature(&Mesh { points, triangles, shift: [0.0; 3] });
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
            shift: [0.0; 3],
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
    fn the_opening_is_what_the_halves_own_section_leaves_of_the_flange() {
        // A 60 x 50 x 10 plate with four 4 mm holes round a 30 x 20 x 6 hollow, split at its middle.
        let plate = Bounds {
            min: [0.0, 0.0, 0.0],
            max: [60.0, 50.0, 10.0],
        };
        let holes = 4.0 * PI * 4.0;
        let outside = 2.0 * (3000.0 - holes) + 220.0 * 10.0 + 4.0 * PI * 4.0 * 10.0;
        let before = outside + 2.0 * 600.0 + 100.0 * 6.0;
        let section = 3000.0 - holes - 600.0;
        near(
            opening(&plate, 4, 4.0, before, before + 2.0 * section),
            600.0,
            1e-9,
        );
        // Split where the hollow is not met, the section is the whole plate less its holes.
        let section = 3000.0 - holes;
        near(
            opening(&plate, 4, 4.0, before, before + 2.0 * section),
            0.0,
            1e-9,
        );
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
        let m = cuboid([0.0; 3], [10.6, 10.0, 10.0]);
        let c = charge(&m, 1060.0, 2.65).unwrap() / 1000.0;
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
            let m = cuboid([0.0; 3], size);
            let volume = size[0] * size[1] * size[2];
            let widest = size.iter().copied().fold(f64::INFINITY, f64::min) / 2.0;
            // The thickest wall that still leaves a hollow, by halving, and walls up to a hair of it.
            let (mut low, mut high) = (0.0, widest);
            for _ in 0..60 {
                let t = (low + high) / 2.0;
                if charge(&m, volume, t).is_some() { low = t } else { high = t }
            }
            let near_limit = (1..12).map(|k| low * (1.0 - 10f64.powi(-k)));
            for t in (1..400).map(|k| widest * k as f64 / 400.0).chain(near_limit).chain([low]) {
                let Some(layer) = charge(&m, volume, t) else { continue };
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
        // Parted at its bottom or top face, the flange's half past the face goes round the rounded
        // layer there: a 4 mm slab, four quarter rounds and four eighths of a ball.
        let section = 38.0 * 28.0 - (4.0 - PI) * 16.0;
        let past = 600.0 * 4.0 + 100.0 * PI * 4.0 + 2.0 / 3.0 * PI * 64.0;
        let flange = 8.0 * 62.0 * 52.0 - 4.0 * section - past;
        for case in [
            include_str!("../tests/shell-block-at-its-bottom-face.json"),
            include_str!("../tests/shell-block-at-its-top-face.json"),
        ] {
            near(expected(case), 6000.0 + layer + flange, 0.5);
        }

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
