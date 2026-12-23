//! The holder for inserts (#43): two plates made once in aluminum or steel, each with a pocket
//! the core or cavity insert drops into, so only the inserts (3D-printed, say) change from part to
//! part. An option of the injection mold, with a press frame (which sets the inserts' size).
//!
//! The A plate holds the cavity insert, the B plate the core insert; their faces stop `proud`
//! short of the parting, so the press clamps on the inserts and not on the plates. Each pocket has
//! a round relief at its corners, so a square insert seats in a pocket milled with a round cutter.
//! Each insert is held by two screws from the back of its plate. Guide pins join the plates, one
//! off the pattern so they close one way only; pry slots at the parting let them be parted. The
//! sprue, the press's seats, the bolts, the ejector pins and the cooling lines go on through the
//! plates.
//!
//! [`plan`] works from numbers alone (tested natively); [`make`] cuts it.

use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::plan::{Bounds, Frame};
use serde_json::{Value, json};

/// The holder's sizes, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The plates across (u, v); 0: the inserts and `wall` round them.
    pub length: f64,
    pub width: f64,
    /// Metal round the pocket when the size is worked out.
    pub wall: f64,
    /// Metal behind each insert.
    pub back: f64,
    /// How far the inserts stand out of the plates at the parting.
    pub proud: f64,
    /// The radius of the cutter the pockets are milled with (their corner reliefs).
    pub relief: f64,
    pub guide: f64,
    /// The screws' clearance hole; 0: none.
    pub screw: f64,
    /// Room round each insert in its pocket (a 3D-printed insert's tolerance, say).
    pub clearance: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub a: Bounds,
    pub b: Bounds,
    /// The pockets: the inserts' box grown by the clearance, each to its plate's parting face.
    pub pocket_a: Bounds,
    pub pocket_b: Bounds,
    pub reliefs: Vec<(f64, f64)>,
    /// Through both plates; the last is off the pattern.
    pub guides: Vec<(f64, f64)>,
    /// Pry slots at the parting, one each end along u.
    pub pry: Vec<Bounds>,
}

/// The two plates round the inserts' block `blk`, meeting at `level`.
pub fn plan(blk: &Bounds, level: f64, s: &Sizes) -> Result<Plan, String> {
    let need = 2.0 * (s.guide + 6.0);
    let (bu, bv) = (blk.size(0) + 2.0 * s.clearance, blk.size(1) + 2.0 * s.clearance);
    let length = if s.length > 0.0 { s.length } else { bu + 2.0 * s.wall };
    let width = if s.width > 0.0 { s.width } else { bv + 2.0 * s.wall };
    if length < bu + need || width < bv + need {
        return Err(format!(
            "the holder must be at least {} x {} mm round inserts of {} x {} mm, for its guide pins",
            (bu + need).ceil(),
            (bv + need).ceil(),
            round(blk.size(0)),
            round(blk.size(1))
        ));
    }
    if s.back < 3.0 {
        return Err("the holder needs at least 3 mm of metal behind each insert".into());
    }
    let (mu, mv) = (blk.mid(0), blk.mid(1));
    let (u0, u1, v0, v1) = (mu - length / 2.0, mu + length / 2.0, mv - width / 2.0, mv + width / 2.0);
    let b = |min: [f64; 3], max: [f64; 3]| Bounds { min, max };
    let c = s.clearance;
    let a = b([u0, v0, level + s.proud], [u1, v1, blk.max[2] + s.back]);
    let bp = b([u0, v0, blk.min[2] - s.back], [u1, v1, level - s.proud]);
    let pocket_a = b([blk.min[0] - c, blk.min[1] - c, level - 1.0], [blk.max[0] + c, blk.max[1] + c, blk.max[2]]);
    let pocket_b = b([blk.min[0] - c, blk.min[1] - c, blk.min[2]], [blk.max[0] + c, blk.max[1] + c, level + 1.0]);
    let p = pocket_a;
    let reliefs = vec![(p.min[0], p.min[1]), (p.max[0], p.min[1]), (p.max[0], p.max[1]), (p.min[0], p.max[1])];
    // The guide pins in the corners, halfway between the pocket and the plate's edge.
    let gu = ((length - bu) / 4.0).max(s.guide / 2.0 + 3.0);
    let gv = ((width - bv) / 4.0).max(s.guide / 2.0 + 3.0);
    let shift = (s.guide / 2.0 + 2.0).min(4.0).max(2.0);
    let guides = vec![(u0 + gu, v0 + gv), (u1 - gu, v0 + gv), (u1 - gu, v1 - gv), (u0 + gu + shift, v1 - gv)];
    // Pry slots: 12 mm wide, 3 mm in, 1.5 mm into each plate at the parting, mid each end.
    let (half, deep, high) = (6.0, 3.0, 1.5);
    let w0 = level - s.proud - high;
    let w1 = level + s.proud + high;
    let pry = vec![b([u0 - 1.0, mv - half, w0], [u0 + deep, mv + half, w1]), b([u1 - deep, mv - half, w0], [u1 + 1.0, mv + half, w1])];
    Ok(Plan { a, b: bp, pocket_a, pocket_b, reliefs, guides, pry })
}

/// Where an insert's two screws go, from the back of its plate: one each side along v, else
/// each end along u, in from the insert's edge, clear of the part's region `keep_out` (with the
/// feed) and of the holes `avoid` ((u, v), diameter). None for a side with no room.
pub fn screws(blk: &Bounds, keep_out: &Bounds, d: f64, avoid: &[((f64, f64), f64)]) -> Vec<(f64, f64)> {
    let head = 1.65 * d;
    let clear = |(u, v): (f64, f64)| {
        let inside = u - head / 2.0 > blk.min[0] && u + head / 2.0 < blk.max[0] && v - head / 2.0 > blk.min[1] && v + head / 2.0 < blk.max[1];
        let g = keep_out.grown(d / 2.0 + 1.0);
        let off_part = !((g.min[0]..=g.max[0]).contains(&u) && (g.min[1]..=g.max[1]).contains(&v));
        inside && off_part && avoid.iter().all(|&((x, y), hole)| ((u - x).powi(2) + (v - y).powi(2)).sqrt() > (hole + head) / 2.0 + 1.0)
    };
    let (mu, mv) = (blk.mid(0), blk.mid(1));
    let (hu, hv) = (blk.size(0) / 2.0, blk.size(1) / 2.0);
    let along = |m: f64, h: f64| [0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75].map(|t| m + t * h);
    // In from each side: halfway between the insert's edge and the part, at least the head.
    let inset_v = [((keep_out.min[1] - blk.min[1]) / 2.0).max(head / 2.0 + 1.0), ((blk.max[1] - keep_out.max[1]) / 2.0).max(head / 2.0 + 1.0)];
    let inset_u = [((keep_out.min[0] - blk.min[0]) / 2.0).max(head / 2.0 + 1.0), ((blk.max[0] - keep_out.max[0]) / 2.0).max(head / 2.0 + 1.0)];
    let pick = |spots: Vec<(f64, f64)>| spots.into_iter().find(|&p| clear(p));
    let by_v = [pick(along(mu, hu).iter().map(|&u| (u, blk.min[1] + inset_v[0])).collect()), pick(along(mu, hu).iter().map(|&u| (u, blk.max[1] - inset_v[1])).collect())];
    if let [Some(a), Some(b)] = by_v {
        return vec![a, b];
    }
    let by_u = [pick(along(mv, hv).iter().map(|&v| (blk.min[0] + inset_u[0], v)).collect()), pick(along(mv, hv).iter().map(|&v| (blk.max[0] - inset_u[1], v)).collect())];
    match by_u {
        [Some(a), Some(b)] => vec![a, b],
        _ => by_v.into_iter().chain(by_u).flatten().take(2).collect(),
    }
}

fn round(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// What goes on through the plates.
pub struct Through<'a> {
    pub sprue: (f64, f64),
    pub sprue_d: f64,
    /// The press's seats on the A plate's top: (diameter, depth).
    pub seats: &'a [(f64, f64)],
    pub bolts: &'a [(f64, f64)],
    pub bolt_d: f64,
    pub pins: &'a [(f64, f64)],
    pub pin_d: f64,
    /// Cooling lines: (v, w, diameter), along u.
    pub cooling: &'a [(f64, f64, f64)],
    /// The part and its feed, which the screws keep clear of.
    pub keep_out: Bounds,
}

/// The plastic in the sprue on through the holder's back, `back` mm above the insert, mm³: below
/// the deepest of the press's seats, where the nozzle meets it.
pub fn sprue_mm3(back: f64, d: f64, seats: &[(f64, f64)]) -> f64 {
    let deepest = seats.iter().map(|x| x.1).fold(0.0, f64::max);
    std::f64::consts::PI / 4.0 * d * d * (back - deepest).max(0.0)
}

/// Host calls [`make`] makes at most, beside the pins, bolts and cooling lines it carries on.
pub const CALLS: usize = 34;

/// The plates, cut: (A plate, B plate) names and the reply's `holder`.
pub fn make(f: Frame, blk: &Bounds, level: f64, s: &Sizes, t: &Through, cavity: &str, core: &str, notes: &mut Vec<String>) -> Result<(String, String, Value), PluginError> {
    let p = plan(blk, level, s).map_err(|e| crate::invalid("holder_length", e))?;
    let box_of = |b: &Bounds| {
        let (c0, c1) = (f.world(b.min[0], b.min[1], b.min[2]), f.world(b.max[0], b.max[1], b.max[2]));
        ([0, 1, 2].map(|i| c0[i].min(c1[i])), [0, 1, 2].map(|i| c0[i].max(c1[i])))
    };
    let (amin, amax) = box_of(&p.a);
    let a = host::block(amin, amax, "Holder A plate")?;
    let (bmin, bmax) = box_of(&p.b);
    let b = host::block(bmin, bmax, "Holder B plate")?;
    for (plate, pocket) in [(&a, &p.pocket_a), (&b, &p.pocket_b)] {
        let (min, max) = box_of(pocket);
        let cutter = host::block(min, max, "Holder pocket")?;
        host::cut(plate, &[&cutter])?;
    }
    let cyl = |d: f64, (u, v): (f64, f64), w0: f64, w1: f64, targets: Vec<&str>| {
        run("solid.cylinder", json!({"diameter": d, "height": w1 - w0, "base": f.world(u, v, w0), "axis": f.axis_name(), "operation": "cut", "targets": targets}))
    };
    let (bottom, top) = (p.b.min[2], p.a.max[2]);
    if s.relief > 0.0 {
        for &at in &p.reliefs {
            cyl(2.0 * s.relief, at, p.pocket_b.min[2], p.pocket_a.max[2], vec![&a, &b])?;
        }
    }
    for &at in &p.guides {
        cyl(s.guide, at, bottom - 1.0, top + 1.0, vec![&a, &b])?;
    }
    for pry in &p.pry {
        let (min, max) = box_of(pry);
        let cutter = host::block(min, max, "Holder pry slot")?;
        host::cut(&a, &[&cutter])?;
        let (min, max) = box_of(pry);
        let cutter = host::block(min, max, "Holder pry slot")?;
        host::cut(&b, &[&cutter])?;
    }
    // On through the plates: the sprue and the press's seats in the A plate; bolts through both;
    // ejector pins through the B plate; cooling lines through the side walls.
    cyl(t.sprue_d, t.sprue, blk.max[2] - 1.0, top + 1.0, vec![&a])?;
    for &(d, depth) in t.seats {
        if depth >= s.back {
            return Err(crate::invalid("holder_back", format!("the press's seat is {depth} mm deep: give the holder more than that behind the insert")));
        }
        cyl(d, t.sprue, top - depth, top + 1.0, vec![&a])?;
    }
    for &at in t.bolts {
        cyl(t.bolt_d, at, bottom - 1.0, top + 1.0, vec![&a, &b])?;
    }
    for &at in t.pins {
        cyl(t.pin_d, at, bottom - 1.0, blk.min[2] + 1.0, vec![&b])?;
    }
    for &(v, w, d) in t.cooling {
        let plate = if w > level { &a } else { &b };
        run("solid.cylinder", json!({
            "diameter": d, "height": p.a.size(0) + 2.0, "base": f.world(p.a.min[0] - 1.0, v, w), "axis": f.u_axis(), "operation": "cut", "targets": [plate]
        }))?;
    }
    // Two screws an insert, from the back of its plate: a clearance hole and counterbore in the
    // plate, a tapping hole 1.5 diameters into the insert.
    let mut screw_at: Vec<Vec<(f64, f64)>> = vec![Vec::new(), Vec::new()];
    if s.screw > 0.0 {
        let d = s.screw;
        let head = (1.65 * d * 10.0).round() / 10.0;
        let deep = ((d + 0.5) * 10.0).round() / 10.0;
        let mut common: Vec<((f64, f64), f64)> = t.bolts.iter().map(|&x| (x, t.bolt_d)).collect();
        common.extend(p.guides.iter().map(|&x| (x, s.guide)));
        for (k, (plate, insert)) in [(&a, cavity), (&b, core)].into_iter().enumerate() {
            let mut avoid = common.clone();
            if k == 0 {
                avoid.push((t.sprue, t.seats.iter().map(|x| x.0).fold(t.sprue_d, f64::max)));
            } else {
                avoid.extend(t.pins.iter().map(|&x| (x, t.pin_d)));
            }
            let at = screws(blk, &t.keep_out, d, &avoid);
            for &(u, v) in &at {
                let (face, into) = if k == 0 { (top, blk.max[2]) } else { (bottom, blk.min[2]) };
                let sign = if k == 0 { -1.0 } else { 1.0 };
                let (w0, w1) = (face.min(into), face.max(into));
                cyl(d, (u, v), w0 - 1.0, w1 + 0.5, vec![plate])?;
                let (c0, c1) = if k == 0 { (face - deep, face + 1.0) } else { (face - 1.0, face + deep) };
                cyl(head, (u, v), c0, c1, vec![plate])?;
                let tip = into + sign * 1.5 * d;
                let start = into - sign * 0.5;
                cyl(0.8 * d, (u, v), start.min(tip), start.max(tip), vec![insert])?;
                // Cooling lines the tapping hole would reach.
                if t.cooling.iter().any(|&(lv, lw, ld)| (lv - v).abs() < (ld + 0.8 * d) / 2.0 + 1.0 && (lw - (into + tip) / 2.0).abs() < 0.75 * d + ld / 2.0) {
                    notes.push(format!("a holder screw at ({}, {}) may break into a cooling line: check before tapping", round(u), round(v)));
                }
            }
            if at.len() < 2 {
                notes.push(format!("{} of 2 screws hold the {} insert in the holder: there is no more room clear of the part, pins and holes", at.len(), if k == 0 { "cavity" } else { "core" }));
            }
            screw_at[k] = at;
        }
    }
    let reply = json!({
        "plates": [a, b],
        "size_mm": [round(p.a.size(0)), round(p.a.size(1)), round(p.a.size(2) + p.b.size(2) + 2.0 * s.proud)],
        "pocket_mm": [round(p.pocket_a.size(0)), round(p.pocket_a.size(1))],
        "pocket_depth_mm": [round(p.pocket_a.max[2] - p.a.min[2]), round(p.b.max[2] - p.pocket_b.min[2])],
        "insert_proud_mm": s.proud,
        "guides": p.guides.len(),
        "screws": [screw_at[0].len(), screw_at[1].len()],
    });
    Ok((a, b, reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sprue_through_the_back_is_counted_below_the_seats() {
        // 4.5 mm across, 30 mm long: 477.1 mm³; a 8 mm deep seat leaves 22 mm of it.
        assert!((sprue_mm3(30.0, 4.5, &[]) - 477.129).abs() < 0.01);
        assert!((sprue_mm3(30.0, 4.5, &[(40.0, 5.0), (12.0, 8.0)]) - 349.895).abs() < 0.01);
    }

    fn sizes() -> Sizes {
        Sizes { length: 0.0, width: 0.0, wall: 15.0, back: 10.0, proud: 0.05, relief: 3.0, guide: 6.0, screw: 4.5, clearance: 0.0 }
    }

    fn blk() -> Bounds {
        Bounds { min: [-50.0, -40.0, -20.0], max: [50.0, 40.0, 25.0] }
    }

    #[test]
    fn the_plates_hold_the_inserts_with_the_wall_round_and_the_back_behind() {
        let p = plan(&blk(), 0.0, &sizes()).unwrap();
        assert_eq!(p.a, Bounds { min: [-65.0, -55.0, 0.05], max: [65.0, 55.0, 35.0] });
        assert_eq!(p.b, Bounds { min: [-65.0, -55.0, -30.0], max: [65.0, 55.0, -0.05] });
        // The pockets reach the inserts' backs and run out past the plates' parting faces.
        assert_eq!(p.pocket_a.max[2], 25.0);
        assert!(p.pocket_a.min[2] < p.a.min[2]);
        assert_eq!(p.pocket_b.min[2], -20.0);
        assert!(p.pocket_b.max[2] > p.b.max[2]);
        assert_eq!(p.reliefs, vec![(-50.0, -40.0), (50.0, -40.0), (50.0, 40.0), (-50.0, 40.0)]);
    }

    #[test]
    fn a_clearance_grows_the_pocket_and_a_given_size_is_kept() {
        let s = Sizes { clearance: 0.2, length: 150.0, width: 120.0, ..sizes() };
        let p = plan(&blk(), 0.0, &s).unwrap();
        assert_eq!((p.a.size(0), p.a.size(1)), (150.0, 120.0));
        assert!((p.pocket_a.size(0) - 100.4).abs() < 1e-9 && (p.pocket_a.size(1) - 80.4).abs() < 1e-9);
    }

    #[test]
    fn a_holder_too_small_for_its_guide_pins_is_refused_with_the_size_it_needs() {
        let s = Sizes { length: 110.0, width: 100.0, ..sizes() };
        let e = plan(&blk(), 0.0, &s).unwrap_err();
        assert!(e.contains("at least 124 x 104 mm"), "{e}");
    }

    #[test]
    fn the_guide_pins_are_off_the_pattern_and_clear_of_the_pocket() {
        let p = plan(&blk(), 0.0, &sizes()).unwrap();
        let g = &p.guides;
        assert_eq!(g.len(), 4);
        // Not a rectangle: the fourth is moved along u.
        assert_ne!(g[3].0, g[0].0);
        for &(u, v) in g {
            let outside = u.abs() > 50.0 + 3.0 || v.abs() > 40.0 + 3.0;
            assert!(outside, "({u}, {v}) is in the pocket");
            assert!(u.abs() < 65.0 - 3.0 && v.abs() < 55.0 - 3.0);
        }
    }

    #[test]
    fn screws_go_between_the_insert_edge_and_the_part_and_keep_clear_of_holes() {
        let keep = Bounds { min: [-30.0, -20.0, -5.0], max: [30.0, 20.0, 5.0] };
        let at = screws(&blk(), &keep, 4.5, &[]);
        assert_eq!(at, vec![(0.0, -30.0), (0.0, 30.0)]);
        // A hole where the first would go moves it along.
        let at = screws(&blk(), &keep, 4.5, &[((0.0, -30.0), 6.0)]);
        assert_eq!(at[0], (12.5, -30.0));
        // No room between the insert's edge and the part: none.
        let tight = Bounds { min: [-49.0, -39.0, -5.0], max: [49.0, 39.0, 5.0] };
        assert!(screws(&blk(), &tight, 4.5, &[]).is_empty());
    }
}
