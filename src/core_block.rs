//! A changeable core (#43, step 3): the core insert in two, a fixed core and a core block that
//! drops into a pocket through it from the back, so a detail of the part (a text, a logo, a hole
//! or no hole) changes by swapping the core block, not the mold.
//!
//! The user picks a body whose box marks the region round the detail. The core block is the core
//! insert inside that region, from its back up to the parting (cut out of a copy of the finished
//! core, so the pins, the runner and everything else cut there come with it), with a flange at
//! its back that sits in a counterbore: the flange reaches further on its +u side, so the block
//! goes in one way only, and it bears on the plate behind, which holds it against the shot. The
//! fixed core gets the pocket and the counterbore, a little bigger by the clearance. Screws from
//! the back go into the block's tapping holes (with a holder, through the B plate).
//!
//! Variants: other bodies drawn where the part is, the same as it except in the region on the core
//! side. Each gets a core block of its own for the same pocket, made from the region's box less
//! the variant, with the pins and tapping holes cut again, and set out beside the mold.

use serde_json::{Value, json};

use crate::PluginError;
use crate::holder;
use crate::host::{self, run};
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL};

/// The flange's thickness, at the block's back.
pub const FLANGE_THICK: f64 = 3.0;

/// The least metal of the fixed core round the counterbore, to its edge.
pub const EDGE: f64 = 3.0;

/// The most variants, beside the first core block (host calls).
pub const MOST_VARIANTS: usize = 3;

/// Host calls for the first core block, its pocket, screws and checks, at most.
pub const CALLS: usize = 25;

/// Host calls for each variant, at most, beside its pins.
pub const CALLS_PER_VARIANT: usize = 21;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// Room round the block in its pocket, each side.
    pub clearance: f64,
    /// How far the flange reaches past the block (twice that on its +u side).
    pub flange: f64,
    /// Screw size; 0 for none.
    pub screw: f64,
}

/// The core block's parts, in the mold's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The block's region, from below its back to above the parting.
    pub block: Bounds,
    /// The flange, at its back.
    pub flange: Bounds,
    /// What is cut from the fixed core: the pocket through it and the counterbore at its back.
    pub pocket: Bounds,
    pub counterbore: Bounds,
    /// The screws' places (u, v), from the back.
    pub screws: Vec<(f64, f64)>,
}

/// The core block for `region` (its u and v), in the core insert `blk` (its back at `blk.min[2]`)
/// below a flat parting at `level`, with the part's lowest point in the region at `low`.
/// Refused: the field to point at, and what to do.
pub fn plan(region: &Bounds, blk: &Bounds, level: f64, low: f64, s: &Sizes) -> Result<Plan, (&'static str, String)> {
    let back = blk.min[2];
    if region.size(0) < 3.0 || region.size(1) < 3.0 {
        return Err(("core_region", "the core region is too small for a core block: give it at least 3 × 3 mm across".into()));
    }
    if low >= level {
        return Err(("core_region", "the part has nothing on the core side inside the core region: put the region round a detail below the parting".into()));
    }
    let mut flange = Bounds {
        min: [region.min[0] - s.flange, region.min[1] - s.flange, back - 1.0],
        max: [region.max[0] + 2.0 * s.flange, region.max[1] + s.flange, back + FLANGE_THICK],
    };
    let mut counterbore = flange.grown(s.clearance);
    counterbore.min[2] = back - 1.0;
    counterbore.max[2] = back + FLANGE_THICK;
    // Clear of the fixed core's edges.
    let short = [
        counterbore.min[0] - blk.min[0],
        blk.max[0] - counterbore.max[0],
        counterbore.min[1] - blk.min[1],
        blk.max[1] - counterbore.max[1],
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min);
    if short < EDGE {
        return Err((
            "core_region",
            format!(
                "the core block's flange comes within {} mm of the core insert's edge: it needs {EDGE} mm; make the region smaller or move it in by {} mm, or the flange smaller",
                plan::round(short.max(0.0)),
                plan::round((EDGE - short).ceil().max(1.0))
            ),
        ));
    }
    if level - back <= FLANGE_THICK + 1.0 {
        return Err(("wall", "the core insert is too thin under the parting for a core block with a flange".into()));
    }
    let block = Bounds { min: [region.min[0], region.min[1], back - 1.0], max: [region.max[0], region.max[1], level + 1.0] };
    let mut pocket = block.grown(s.clearance);
    pocket.min[2] = back - 1.0;
    pocket.max[2] = level + 1.0;
    flange.min[2] = back - 1.0;
    let screws = if s.screw > 0.0 { screw_places(region, s.screw) } else { Vec::new() };
    if !screws.is_empty() {
        let tip = back + holder::tap_depth(s.screw);
        if tip > low - MIN_MATERIAL {
            return Err((
                "core_screw_diameter",
                format!(
                    "the core block's {} mm screws go {} mm in from the back and would reach the part: make the wall {} mm thicker, or the screws smaller",
                    plan::round(s.screw),
                    plan::round(holder::tap_depth(s.screw)),
                    plan::round(((tip - (low - MIN_MATERIAL)) * 10.0).ceil() / 10.0)
                ),
            ));
        }
    }
    Ok(Plan { block, flange, pocket, counterbore, screws })
}

/// Two screws in opposite corners of the region, in from its sides by the tapping hole and the
/// least metal; one in its middle when the region is too small for two.
pub fn screw_places(region: &Bounds, d: f64) -> Vec<(f64, f64)> {
    let e = 0.4 * d + MIN_MATERIAL;
    if region.size(0) >= 4.0 * e && region.size(1) >= 2.0 * e + 0.8 * d {
        vec![(region.min[0] + e, region.min[1] + e), (region.max[0] - e, region.max[1] - e)]
    } else if region.size(0) >= 2.0 * e && region.size(1) >= 2.0 * e {
        vec![(region.mid(0), region.mid(1))]
    } else {
        Vec::new()
    }
}

/// The part's lowest point inside the region (u and v), sampled down its columns; None if no
/// column there goes through the part.
pub fn lowest_in(local: &Mesh, region: &Bounds) -> Option<f64> {
    let cols = Columns::new(local);
    let mut low: Option<f64> = None;
    for i in 0..7 {
        for j in 0..7 {
            let u = region.min[0] + region.size(0) * (i as f64 + 0.5) / 7.0;
            let v = region.min[1] + region.size(1) * (j as f64 + 0.5) / 7.0;
            for (w0, _) in cols.runs(u, v) {
                low = Some(low.map_or(w0, |l: f64| l.min(w0)));
            }
        }
    }
    low
}

/// Whether two boxes overlap across (u and v).
pub fn overlaps(a: &Bounds, b: &Bounds) -> bool {
    a.min[0] < b.max[0] && b.min[0] < a.max[0] && a.min[1] < b.max[1] && b.min[1] < a.max[1]
}

/// Whether a round hole of diameter `d` at (u, v) meets the box `b`, seen along the pull.
fn meets(b: &Bounds, (u, v): (f64, f64), d: f64) -> bool {
    let (x, y) = (u - u.clamp(b.min[0], b.max[0]), v - v.clamp(b.min[1], b.max[1]));
    x * x + y * y < d * d / 4.0
}

/// A world box from a local one.
fn world_box(f: Frame, b: &Bounds) -> ([f64; 3], [f64; 3]) {
    let (c0, c1) = (f.world(b.min[0], b.min[1], b.min[2]), f.world(b.max[0], b.max[1], b.max[2]));
    ([0, 1, 2].map(|i| c0[i].min(c1[i])), [0, 1, 2].map(|i| c0[i].max(c1[i])))
}

/// The cutter for a block: its region and its flange, one body.
/// From `bottom` (below the back, to cut from the core; at it, for a variant) to `top`.
fn cutter(f: Frame, p: &Plan, bottom: f64, top: f64) -> Result<String, PluginError> {
    let mut b = p.block;
    b.min[2] = bottom;
    b.max[2] = top;
    let (a0, a1) = world_box(f, &b);
    let body = host::block(a0, a1, "Core block cutter")?;
    let mut fl = p.flange;
    fl.min[2] = bottom;
    let (f0, f1) = world_box(f, &fl);
    let flange = host::block(f0, f1, "Core block flange")?;
    run("solid.combine", json!({"target": body, "tools": [flange], "operation": "join"}))?;
    Ok(body)
}

/// What the run needs to make the core block and its variants.
pub struct Ctx<'a> {
    pub f: Frame,
    pub plan: &'a Plan,
    pub level: f64,
    pub core: &'a str,
    /// The drawn part, and where its cavity was grown about and by how much.
    pub part: &'a str,
    pub centre: [f64; 3],
    pub factor: f64,
    /// Ejector pins (u, v) and their diameter, which go through the block.
    pub pins: &'a [(f64, f64)],
    pub pin_d: f64,
    pub screw: f64,
    /// Where variant blocks are set out: from this u on, at the block's v.
    pub beside: f64,
}

/// The drawn place of a point in the mold: the cavity is the part grown about its middle.
fn drawn(c: &Ctx, p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| c.centre[i] + (p[i] - c.centre[i]) / c.factor)
}

/// Makes the first core block and cuts its pocket in the fixed core. Then each variant's block.
/// The core block's name, the variants' and the reply.
pub fn make(c: &Ctx, variants: &[String], notes: &mut Vec<String>) -> Result<(String, Vec<String>, Value), PluginError> {
    let f = c.f;
    let p = c.plan;
    // Variants first checked: each the same as the part but in the region below the parting.
    // Points over the part's box, outside that, must be in both or in neither.
    let (pmin, pmax) = host::solid_box(c.part).map(|(a, b, _)| (a, b))?;
    let changeable = |w: [f64; 3]| {
        let l = f.local(w);
        let r = &p.block;
        l[0] > r.min[0] && l[0] < r.max[0] && l[1] > r.min[1] && l[1] < r.max[1] && l[2] < c.level
    };
    let mut probes: Vec<[f64; 3]> = Vec::new();
    for i in 0..6 {
        for j in 0..6 {
            for k in 0..6 {
                let t = |x: usize, a: usize| pmin[a] + (pmax[a] - pmin[a]) * (x as f64 + 0.5) / 6.0;
                let w = [t(i, 0), t(j, 1), t(k, 2)];
                // Changeable in the mold's place of that point: the cavity is grown.
                let grown = [0, 1, 2].map(|a| c.centre[a] + (w[a] - c.centre[a]) * c.factor);
                if !changeable(grown) {
                    probes.push(w);
                }
            }
        }
    }
    let inside = |body: &str| -> Result<Vec<bool>, PluginError> {
        if probes.is_empty() {
            return Ok(Vec::new());
        }
        let reply = run("inspect.classify_points", json!({"body": body, "points": probes}))?;
        Ok(reply["results"].as_array().map(|r| r.iter().map(|x| x["class"] == "inside").collect()).unwrap_or_default())
    };
    if !variants.is_empty() {
        // The volume outside the changeable part of the region, of the part and of each variant:
        // copies less that box, measured, then removed (a cut that takes nothing only warns).
        let mut changeable_box = p.block;
        changeable_box.max[2] = c.level;
        let (g0, g1) = world_box(f, &changeable_box);
        let (d0, d1) = (drawn(c, g0), drawn(c, g1));
        let (b0, b1) = ([0, 1, 2].map(|i| d0[i].min(d1[i])), [0, 1, 2].map(|i| d0[i].max(d1[i])));
        let outside = |body: &str| -> Result<f64, PluginError> {
            let copy = host::copy(body, "Core variant check")?;
            let cut = host::block(b0, b1, "Core variant check box")?;
            host::cut(&copy, &[&cut])?;
            let (_, _, volume) = host::solid_box(&copy)?;
            run("solid.remove", json!({"bodies": [copy]}))?;
            Ok(volume)
        };
        let part_out = outside(c.part)?;
        for v in variants {
            let v_out = outside(v)?;
            if (v_out - part_out).abs() > 1e-3 * part_out.max(1.0) {
                return Err(crate::invalid(
                    "core_variants",
                    format!(
                        "`{v}` is not the part with only the core region changed: outside the region, or above the parting, it has {} mm³ where the part has {}; draw each variant where the part is, changed only inside the region and below the parting",
                        plan::round(v_out),
                        plan::round(part_out)
                    ),
                ));
            }
        }
        let part_in = inside(c.part)?;
        for v in variants {
            let v_in = inside(v)?;
            if let Some(at) = part_in.iter().zip(&v_in).position(|(a, b)| a != b) {
                let w = probes[at];
                return Err(crate::invalid(
                    "core_variants",
                    format!(
                        "`{v}` is not the part with only the core region changed: they differ at ({}, {}, {}); draw each variant where the part is, changed only inside the region and below the parting",
                        plan::round(w[0]),
                        plan::round(w[1]),
                        plan::round(w[2])
                    ),
                ));
            }
        }
    }
    // A witness line where the block's sides meet the part.
    let mut edge: Vec<[f64; 3]> = Vec::new();
    let r = &p.block;
    for t in 0..8 {
        let s = (t as f64 + 0.5) / 8.0;
        let (u, v) = (r.min[0] + r.size(0) * s, r.min[1] + r.size(1) * s);
        for (eu, ev) in [(u, r.min[1]), (u, r.max[1]), (r.min[0], v), (r.max[0], v)] {
            for h in [0.05, 0.3, 0.6] {
                edge.push(drawn(c, f.world(eu, ev, c.level - h * (c.level - r.min[2]))));
            }
        }
    }
    let reply = run("inspect.classify_points", json!({"body": c.part, "points": edge}))?;
    if reply["results"].as_array().is_some_and(|r| r.iter().any(|x| x["class"] == "inside")) {
        notes.push("the core block's sides cut through the part: they leave a fine line on it where the block meets the fixed core; put the region round the detail with a margin, or along an edge of the part".into());
    }

    // The first block: the finished core inside the region, with its flange.
    let cut_body = cutter(f, p, p.block.min[2], p.block.max[2])?;
    let block = host::copy(c.core, "Core block copy")?;
    run("solid.combine", json!({"target": block, "tools": [cut_body], "operation": "intersect"}))?;
    // The fixed core: the pocket through it and the counterbore at its back.
    let (a0, a1) = world_box(f, &p.pocket);
    let pocket = host::block(a0, a1, "Core block pocket")?;
    let (b0, b1) = world_box(f, &p.counterbore);
    let counter = host::block(b0, b1, "Core block counterbore")?;
    host::cut(c.core, &[&pocket, &counter])?;
    let back = p.flange.min[2] + 1.0;
    let taps = |body: &str| -> Result<(), PluginError> {
        for &(u, v) in &p.screws {
            run("solid.cylinder", json!({
                "diameter": 0.8 * c.screw, "height": holder::tap_depth(c.screw) + 1.0, "base": f.world(u, v, back - 1.0), "axis": f.axis_name(),
                "operation": "cut", "targets": [body]
            }))?;
        }
        Ok(())
    };
    taps(&block)?;
    let block = host::rename(&block, "Core block")?;
    host::colour(&block, BLOCK_COLOUR)?;

    // The variants: the region's box less each variant, the pins and tapping holes cut again (a
    // pin beside the block can still go through its flange, which reaches past it all round).
    let mut made: Vec<String> = Vec::new();
    let step_u = p.counterbore.size(0) + 10.0;
    for (i, v) in variants.iter().enumerate() {
        let body = cutter(f, p, p.block.min[2] + 1.0, c.level)?;
        let shape = host::copy(v, "Core variant")?;
        if c.factor != 1.0 {
            run("solid.scale", json!({"bodies": [shape], "factor": c.factor, "origin": c.centre}))?;
        }
        host::cut(&body, &[&shape])?;
        for &(u, w) in c.pins.iter().filter(|&&at| meets(&p.flange, at, c.pin_d)) {
            run("solid.cylinder", json!({
                "diameter": c.pin_d, "height": c.level + 1.0 - (back - 1.0), "base": f.world(u, w, back - 1.0), "axis": f.axis_name(),
                "operation": "cut", "targets": [body]
            }))?;
        }
        taps(&body)?;
        let du = c.beside + 10.0 + i as f64 * step_u - p.counterbore.min[0];
        run("solid.move", json!({"bodies": [body], "translate": f.world(du, 0.0, 0.0)}))?;
        let name = host::rename(&body, &format!("Core block {}", i + 2))?;
        host::colour(&name, BLOCK_COLOUR)?;
        made.push(name);
    }
    if !variants.is_empty() {
        notes.push(format!(
            "{} core blocks for one pocket: the first is in the mold, the others beside it; swap them from the back between runs",
            variants.len() + 1
        ));
    }
    if p.screws.is_empty() && c.screw > 0.0 {
        notes.push("the core region is too small for screws into the core block: it is held by the plate behind it".into());
    }
    let reply = json!({
        "block": block,
        "variants": made,
        "region_mm": [plan::round(p.block.size(0)), plan::round(p.block.size(1))],
        "pocket_mm": [plan::round(p.pocket.size(0)), plan::round(p.pocket.size(1))],
        "flange_mm": [plan::round(p.flange.size(0)), plan::round(p.flange.size(1)), FLANGE_THICK],
        "screws": p.screws.len(),
    });
    Ok((block, made, reply))
}

/// The core block's colour: the core's, a shade lighter, so it shows apart.
pub const BLOCK_COLOUR: &str = "#8FB4D8";

#[cfg(test)]
mod tests {
    use super::*;

    fn blk() -> Bounds {
        Bounds { min: [-60.0, -40.0, -20.0], max: [60.0, 40.0, 30.0] }
    }

    fn sizes() -> Sizes {
        Sizes { clearance: 0.05, flange: 3.0, screw: 3.0 }
    }

    fn region() -> Bounds {
        Bounds { min: [-10.0, -8.0, 0.0], max: [10.0, 8.0, 0.0] }
    }

    #[test]
    fn the_block_runs_from_the_back_to_the_parting_and_its_flange_goes_one_way() {
        let p = plan(&region(), &blk(), 5.0, -6.0, &sizes()).unwrap();
        assert_eq!((p.block.min[2], p.block.max[2]), (-21.0, 6.0));
        // Flange: 3 mm past the block, 6 on its +u side.
        assert_eq!((p.flange.min[0], p.flange.max[0]), (-13.0, 16.0));
        assert_eq!((p.flange.min[1], p.flange.max[1]), (-11.0, 11.0));
        assert_eq!(p.flange.max[2], -20.0 + FLANGE_THICK);
        // Pocket and counterbore: the clearance bigger.
        assert!((p.pocket.min[0] - -10.05).abs() < 1e-9 && (p.pocket.max[1] - 8.05).abs() < 1e-9);
        assert!((p.counterbore.max[0] - 16.05).abs() < 1e-9);
        assert_eq!(p.counterbore.max[2], p.flange.max[2]);
        assert_eq!(p.screws.len(), 2);
    }

    #[test]
    fn a_pin_meets_the_flange_where_any_of_its_circle_does() {
        // The flange: u -13 to 16, v -11 to 11.
        let p = plan(&region(), &blk(), 5.0, -6.0, &sizes()).unwrap();
        for (at, hit) in [((0.0, 0.0), true), ((-12.0, 0.0), true), ((0.0, 12.4), true), ((0.0, 12.6), false), ((17.0, 12.0), true), ((17.1, 12.1), false)] {
            assert_eq!(meets(&p.flange, at, 3.0), hit, "{at:?}");
        }
    }

    #[test]
    fn a_region_near_the_edge_is_refused_with_how_far_to_move_it() {
        let r = Bounds { min: [40.0, -8.0, 0.0], max: [52.0, 8.0, 0.0] };
        let e = plan(&r, &blk(), 5.0, -6.0, &sizes()).unwrap_err();
        assert_eq!(e.0, "core_region");
        assert!(e.1.contains("move it in"), "{}", e.1);
    }

    #[test]
    fn screws_that_would_reach_the_part_are_refused() {
        // Back at -20; 4.5 mm screws tap 6.75 mm in, to -13.25; the part reaches down to -14, and
        // 1.5 mm must be left: 2.25 short.
        let s = Sizes { screw: 4.5, ..sizes() };
        let e = plan(&region(), &blk(), 5.0, -14.0, &s).unwrap_err();
        assert_eq!(e.0, "core_screw_diameter");
        assert!(e.1.contains("2.3 mm thicker"), "{}", e.1);
        // No screws: no such check.
        assert!(plan(&region(), &blk(), 5.0, -14.0, &Sizes { screw: 0.0, ..sizes() }).is_ok());
    }

    #[test]
    fn a_region_with_nothing_below_the_parting_is_refused() {
        assert_eq!(plan(&region(), &blk(), 5.0, 5.0, &sizes()).unwrap_err().0, "core_region");
    }

    #[test]
    fn screws_go_in_opposite_corners_or_in_the_middle() {
        let two = screw_places(&region(), 3.0);
        assert_eq!(two.len(), 2);
        assert!((two[0].0 - (-10.0 + 2.7)).abs() < 1e-9);
        let small = Bounds { min: [0.0, 0.0, 0.0], max: [6.0, 6.0, 0.0] };
        assert_eq!(screw_places(&small, 3.0), vec![(3.0, 3.0)]);
        let tiny = Bounds { min: [0.0, 0.0, 0.0], max: [4.0, 4.0, 0.0] };
        assert!(screw_places(&tiny, 3.0).is_empty());
    }
}
