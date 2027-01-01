//! The Silicone Mold's backing inserts: whether there is mold behind one to cut it from, and the
//! words for why not.

use super::curved::{PegAnchor, curved_patch};
use super::planes::{FacePlane, cross, dot, inside_outline, poly_area, raised_tolerance, unit};
use super::{Options, PegRootMode, SupportFootprint, SupportGeom, SupportStyle};
use super::{support_insert_footprint, support_layer};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::invalid;
use crate::keepout;
use crate::mesh::Mesh;
use crate::plan;
use serde_json::{Value, json};

/// The least share of a backing insert's place that must be mold (`backed`). Behind a 4 mm layer and
/// a 1.5 mm plate, a 3.5 mm rim round a tall boss keeps 1 % at most, in slivers; a 6 mm rim, or a
/// 2 mm rim round a 1 mm boss, keeps a third, in one piece.
const MIN_BACKED_SHARE: f64 = 0.15;
/// How many points of its place are looked at in the mold (a call takes up to 256).
const BACKING_POINTS: usize = 240;

/// Where a backing insert would be cut from, to be looked at in the mold before the cut.
pub(super) struct BackingProbe {
    /// Points spread evenly over the insert's footprint on the face, each with the way out of the
    /// part there and how far through the insert's depth to look (0 to 1).
    at: Vec<(PegAnchor, f64)>,
    /// Whether some of the part rises from the face, so that silicone can stand behind it.
    rises: bool,
}

/// The `k`th of an endless row of points that fill the unit cube evenly, whatever part of it is
/// looked at: a grid could miss a narrow rim or lie along it.
fn spread(k: usize) -> [f64; 3] {
    // The powers of the root of x^4 = x + 1.
    const STEP: f64 = 0.819_172_513_396_164_4;
    [STEP, STEP * STEP, STEP * STEP * STEP].map(|a| (0.5 + a * (k + 1) as f64).fract())
}

/// The rectangle round a flat face's outline. `lo` and `hi` of `SupportGeom` can be too small on a
/// face that is only a narrow rim (`plane_footprint`), so they serve only a face with no outline.
fn outline_box(g: &SupportGeom) -> ([f64; 2], [f64; 2]) {
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    (lo, hi)
}

/// Points over the footprint of a flat face's insert.
fn flat_backing_points(fp: &FacePlane, g: &SupportGeom, shape: SupportFootprint) -> Vec<(PegAnchor, f64)> {
    let (outline, _, _) = support_insert_footprint(g, shape);
    let (lo, hi) = outline_box(g);
    (0..20_000)
        .filter_map(|k| {
            let [a, b, w] = spread(k);
            let (u, v) = (lo[0] + a * (hi[0] - lo[0]), lo[1] + b * (hi[1] - lo[1]));
            inside_outline(&outline, u, v).then(|| ((fp.at(u, v), fp.n), w))
        })
        .take(BACKING_POINTS)
        .collect()
}

/// Points over a curved face, by its triangles' areas. None for a face whose triangles are not
/// known (`curved_patch`).
fn curved_backing_points(mesh: &Mesh, faces: usize, face: &Value) -> Option<Vec<(PegAnchor, f64)>> {
    let (_, _, patch) = curved_patch(mesh, faces, face, host::triple(&face["point"])?)?;
    let mut upto = Vec::with_capacity(patch.len());
    let mut total = 0.0;
    for &t in &patch {
        let [a, b, c] = mesh.triangles[t].map(|i| mesh.points[i]);
        let n = cross([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        let Some(out) = unit(n) else { continue };
        let area = dot(n, n).sqrt() / 2.0;
        total += area;
        upto.push((total, area, [a, b, c], out));
    }
    let points = (0..BACKING_POINTS).filter_map(|k| {
        let [s, y, w] = spread(k);
        let (end, area, [a, b, c], out) = *upto.get(upto.partition_point(|t| t.0 < s * total))?;
        let x = 1.0 - (end - s * total) / area;
        let (x, y) = if x + y > 1.0 { (1.0 - x, 1.0 - y) } else { (x, y) };
        Some((([0, 1, 2].map(|i| a[i] + x * (b[i] - a[i]) + y * (c[i] - a[i])), out), w))
    });
    Some(points.collect()).filter(|p: &Vec<_>| !p.is_empty())
}

/// Whether the mold is sure to be whole enough behind a flat supported face without looking:
/// nothing of the part rises past the face, no side of the mold is open, and all the pour and vent
/// holes side by side, however they run through the footprint, and the pockets of the inserts cut
/// before this one could not take too much of it. `pockets` is how far those can reach in from the
/// footprint's edge, or `None` when one of them can reach anywhere (`backing_probes`).
fn surely_backed(o: &Options, g: &SupportGeom, conformal: bool, rises: bool, pockets: Option<f64>) -> bool {
    let Some(pocket) = pockets else { return false };
    let Some((outer, holes)) = g.outline.split_first() else { return false };
    let rectangle = o.support_footprint == SupportFootprint::Plate && !conformal;
    if rises || rectangle || o.open_top || o.exposed.is_some() {
        return false;
    }
    let area = poly_area(outer).abs() - holes.iter().map(|h| poly_area(h).abs()).sum::<f64>();
    let (lo, hi) = outline_box(g);
    let across = (hi[0] - lo[0]).hypot(hi[1] - lo[1]);
    let ports = o.pour + o.vent_diameter * o.vents.max(o.vents_at.len()) as f64;
    let edge = |l: &[(f64, f64)]| (0..l.len()).map(|k| (l[k].0 - l[(k + 1) % l.len()].0).hypot(l[k].1 - l[(k + 1) % l.len()].1)).sum::<f64>();
    // A strip inside every edge, and the rounds a hole's corners add to it.
    let strips = pocket * g.outline.iter().map(|l| edge(l)).sum::<f64>() + std::f64::consts::PI * pocket * pocket * holes.len() as f64;
    ports * across + strips <= (1.0 - MIN_BACKED_SHARE) * area
}

/// The probe each supported face's backing insert needs, worked out before the first edit. None for
/// a face whose insert is sure to have mold behind it, whose insert is not cut from the mold
/// (thinner silicone on the way that follows the face, where it fills the cavity), or whose
/// triangles are not known (a free-form face).
///
/// Inserts are cut in the order the faces were picked, each taking its place from the mold. When
/// nothing of the part rises past either of two faces, what lies straight out from one never lies
/// straight out from the other (each such point has its own nearest point on the part's hull), so an
/// earlier insert takes at most the gap round its pocket from the edge of a later one's place.
/// Something rising from the earlier face, or an earlier face that is curved or has no outline,
/// leaves that open, and the later face is looked at.
pub(super) fn backing_probes(o: &Options, mesh: &Mesh, list: &[Value], support_idx: &[usize], support_geom: &[SupportGeom]) -> Vec<Option<BackingProbe>> {
    let conformal = support_geom.iter().any(|g| !g.is_flat());
    let from_mold = o.support_insert && !(conformal && o.support_offset < -0.05);
    let mut pockets = Some(0.0);
    support_idx
        .iter()
        .zip(support_geom)
        .map(|(&idx, g)| {
            if !from_mold {
                return None;
            }
            let Some(fp) = g.fp.as_ref() else {
                pockets = None;
                return Some(BackingProbe { at: curved_backing_points(mesh, list.len(), &list[idx])?, rises: true });
            };
            let rises = !keepout::above(mesh, fp.c, fp.n, fp.e1, fp.e2, raised_tolerance(mesh)).is_empty();
            let sure = surely_backed(o, g, conformal, rises, pockets);
            pockets = pockets.filter(|_| !rises && !g.outline.is_empty()).map(|_| o.door_gap);
            if sure {
                return None;
            }
            let shape = if conformal { SupportFootprint::Tight } else { o.support_footprint };
            Some(BackingProbe { at: flat_backing_points(fp, g, shape), rises })
        })
        .collect()
}

/// Whether enough of a backing insert's place is mold, with `inside` of the `probed` points through
/// `depth` mm in the mold: on average over the footprint, `MIN_BACKED_SHARE` of the depth, or of the
/// insert's usual thickness (`usual`) when the depth looked through is more: a block can run far out
/// through a deep mold, and an insert that follows its face is looked for from the face on. Where
/// nothing `rises` from the face it is the user's own holes that thin the insert (automatic ports
/// may pass through it), so any mold at all will do.
fn backed(inside: usize, probed: usize, depth: f64, usual: f64, rises: bool) -> bool {
    inside > 0 && (!rises || inside as f64 / probed as f64 * depth >= MIN_BACKED_SHARE * depth.min(usual))
}

/// How many of the points lie inside a body.
fn points_inside(body: &str, points: &[[f64; 3]]) -> Result<usize, PluginError> {
    let reply = run("inspect.classify_points", json!({"body": body, "points": points}))?;
    Ok(reply["results"].as_array().into_iter().flatten().filter(|r| r["class"] == "inside").count())
}

/// Looks at the mold where a backing insert is about to be cut from it, `depth` mm from the
/// silicone out, and refuses the run when too little is there: cutting nothing would end the run
/// inside SolidCraft, and what the silicone round a boss leaves can be an insert of slivers.
/// `earlier` are the backing inserts already cut, in the order of their faces, which come first.
pub(super) fn check_backing(o: &Options, mold: &str, probe: &BackingProbe, earlier: &[String], depth: f64, conformal: bool) -> Result<(), PluginError> {
    let layer = support_layer(o);
    // An insert that follows its face is cut from everything past the face.
    let (start, through, usual) = if conformal { (0.0, layer + depth, depth) } else { (layer, depth, o.shell) };
    let points: Vec<[f64; 3]> = probe.at.iter().map(|&((p, n), w)| [0, 1, 2].map(|i| p[i] + n[i] * (start + w * through))).collect();
    let inside = if points.is_empty() { 0 } else { points_inside(mold, &points)? };
    let enough = |inside: usize| backed(inside, points.len(), through, usual, probe.rises);
    if enough(inside) {
        return Ok(());
    }
    // The run is refused now; these calls only find out why. One that would pass the call limit
    // tells nothing, and the refusal then names no insert.
    let mut taken = Vec::with_capacity(earlier.len());
    for body in earlier.iter().filter(|_| !points.is_empty()) {
        taken.push(points_inside(body, &points).unwrap_or(0));
    }
    let cause = match takers(inside, &taken, enough) {
        Some(faces) => NoBacking::Inserts(faces),
        None if probe.rises => NoBacking::Silicone,
        None => NoBacking::Opening,
    };
    Err(no_backing_error(o, earlier.len() + 1, cause, conformal))
}

/// The supported faces, by number, whose inserts left too little mold behind the next one: `taken`
/// has how many of its points each took, in the order cut, and `inside` are still in the mold. One
/// alone when what it took would have been `enough`, else as many as it needs, the biggest first.
/// `None` when they did not take enough between them.
fn takers(inside: usize, taken: &[usize], enough: impl Fn(usize) -> bool) -> Option<Vec<usize>> {
    let mut by_size: Vec<usize> = (0..taken.len()).filter(|&k| taken[k] > 0).collect();
    by_size.sort_by_key(|&k| std::cmp::Reverse(taken[k]));
    let mut left = inside;
    let needed = by_size.iter().position(|&k| {
        left += taken[k];
        enough(left)
    })?;
    let mut faces: Vec<usize> = by_size[..=needed].iter().map(|k| k + 1).collect();
    faces.sort_unstable();
    Some(faces)
}

/// What leaves too little mold behind a supported face.
#[derive(Clone, Debug)]
enum NoBacking {
    /// The silicone round what rises from the face.
    Silicone,
    /// The inserts behind the supported faces of these numbers, cut before (`takers`).
    Inserts(Vec<usize>),
    /// A hole or an open side, as far as is known.
    Opening,
}

/// The refusal of a backing insert with too little mold behind supported face `number`. The block
/// reaches the wall past the silicone, so it is a way out where that silicone is the trouble; the
/// way that follows a face has no block.
fn no_backing_error(o: &Options, number: usize, cause: NoBacking, conformal: bool) -> PluginError {
    let why = match cause {
        NoBacking::Silicone => {
            let block = if conformal || o.support_style == SupportStyle::Block { "" } else { block_way(o) };
            format!("too little mold behind it for a backing insert: the silicone round what rises from the face fills the space behind it. Turn Backing insert off, {block}or pick another face")
        }
        NoBacking::Inserts(faces) => {
            let last = faces.len() - 1;
            let (whose, that, those) = if last == 0 {
                (format!("insert behind supported face {} takes", faces[0]), "that one", "that one")
            } else {
                let but_last: Vec<String> = faces[..last].iter().map(usize::to_string).collect();
                (format!("inserts behind supported faces {} and {} take", but_last.join(", "), faces[last]), "those", "them")
            };
            // Without the insert cut just before this one, this one finds the mold as it was. Without
            // an earlier one, those cut in between could take the same mold.
            let out = if faces == [number - 1] { "one of the two" } else { "this face" };
            format!(
                "too little mold behind it for a backing insert: the {whose} the space behind it. Leave {out} out of Faces needing solid support, or turn Backing insert off. Picking this face before {that} can also work, if enough mold is then left behind {those}"
            )
        }
        NoBacking::Opening => "no mold behind it for a backing insert: a hole, an open side or another insert takes the space behind it. Turn Backing insert off, or pick another face".into(),
    };
    invalid("support_faces", format!("supported face {number} has {why}"))
}

/// How to change a plate insert to a block, which takes no staked pegs.
fn block_way(o: &Options) -> &'static str {
    if o.pegs && o.peg_anchor == PegRootMode::Stake {
        "set Support insert style to Monolithic block and Peg root to Clamped inside the insert, "
    } else {
        "set Support insert style to Monolithic block, "
    }
}

/// Refuses, before any edit, a backing insert over a flat face on the exposed side, or on the open
/// top when what it is cut from does not reach past where it starts. On the exposed side there is no
/// silicone for an insert to back, with a floor or without: the floor lies against the face. On the
/// open top the mold ends at the opening, a full layer past the face, so only thinner silicone leaves
/// some.
pub(super) fn check_support_sides(o: &Options, support_geom: &[SupportGeom], min: [f64; 3], max: [f64; 3]) -> Result<(), PluginError> {
    if !o.support_insert {
        return Ok(());
    }
    let on = |g: &SupportGeom, (axis, sign): (usize, f64)| {
        let end = if sign > 0.0 { max[axis] } else { min[axis] };
        g.fp.is_some_and(|fp| fp.n[axis] * sign > 0.999 && (fp.c[axis] - end).abs() < 0.05)
    };
    for (k, g) in support_geom.iter().enumerate() {
        let (why, ways) = if o.exposed.is_some_and(|side| on(g, side)) {
            ("on the exposed side of the part, where there is no silicone over it for an insert to back".into(), "")
        } else if o.open_top && on(g, o.pour_from.as_side()) && o.support_offset >= -0.05 {
            (
                format!(
                    "on the open top, where the opening starts {} mm past the face, inside the {} mm of silicone over it, so there is no mold to cut a backing insert from",
                    plan::round(o.silicone),
                    plan::round(support_layer(o))
                ),
                "make Change in silicone over supported faces negative, ",
            )
        } else {
            continue;
        };
        return Err(invalid("support_faces", format!("supported face {} is {why}: turn Backing insert off, {ways}or pick another face", k + 1)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::support_geoms;
    use super::super::tests::box_part;
    use super::*;

    #[test]
    fn a_backing_insert_needs_a_share_of_its_place_to_be_mold() {
        // A 1.5 mm plate, from the measured shares: slivers round a 3.5 mm rim (0.6 %), then the
        // boundary, then a face under a 1 mm boss and a 6 mm rim (33 % and more).
        let plate = |inside: usize| backed(inside, 240, 1.5, 10.0, true);
        assert!(!plate(0) && !plate(2) && !plate(35));
        assert!(plate(36) && plate(80) && plate(240));
        // Nothing to look at is nothing to cut.
        assert!(!backed(0, 0, 1.5, 10.0, true));
        // One that follows its face is looked for from the face on, 8 mm for a 3 mm insert.
        assert!(backed(14, 240, 8.0, 3.0, true) && !backed(13, 240, 8.0, 3.0, true));
        // With nothing rising from the face, only a hole that takes all of it counts.
        assert!(backed(1, 240, 1.5, 10.0, false) && !backed(0, 240, 1.5, 10.0, false));
        // A block behind a tall boss runs 40 mm out, through silicone, to a 10 mm wall: it needs the
        // same 1.5 mm of it as one that is only as deep as the wall.
        assert!(backed(9, 240, 40.0, 10.0, true) && !backed(8, 240, 40.0, 10.0, true));
        assert!(backed(36, 240, 10.0, 10.0, true) && !backed(35, 240, 10.0, 10.0, true));
    }

    #[test]
    fn a_narrow_rim_is_looked_at_all_round_and_through_the_depth() {
        let fp = FacePlane { c: [30.0, 20.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let rect = |x: f64, y: f64| vec![(-x, -y), (x, -y), (x, y), (-x, y)];
        // As `plane_footprint` leaves a face whose corners are all far from its middle.
        let (lo, hi) = ([-11.8; 2], [11.8; 2]);
        let g = SupportGeom { fp: Some(fp), lo, hi, area: 1.0, outline: vec![rect(30.0, 20.0), rect(28.0, 18.0)], flatten: Vec::new() };
        let at = flat_backing_points(&fp, &g, SupportFootprint::Tight);
        assert_eq!(at.len(), BACKING_POINTS);
        let count = |on: &dyn Fn([f64; 3], f64) -> bool| at.iter().filter(|((p, _), w)| on(*p, *w)).count() as f64 / at.len() as f64;
        assert_eq!(count(&|p, _| (p[0] - 30.0).abs() >= 28.0 || (p[1] - 20.0).abs() >= 18.0), 1.0);
        // The four sides by their areas, corners counted with both, and a third of the depth.
        for (share, want) in [
            (count(&|p, _| p[0] < 2.0), 80.0 / 384.0),
            (count(&|p, _| p[0] > 58.0), 80.0 / 384.0),
            (count(&|p, _| p[1] < 2.0), 120.0 / 384.0),
            (count(&|p, _| p[1] > 38.0), 120.0 / 384.0),
            (count(&|_, w| w > 2.0 / 3.0), 1.0 / 3.0),
        ] {
            assert!((share - want).abs() < 0.05, "{share} is not near {want}");
        }
    }

    #[test]
    fn a_curved_face_is_looked_at_over_its_own_triangles() {
        // The side of a cylinder 6 mm in radius and 8 mm high, and nothing else.
        let ring = |z: f64| (0..48).map(move |k| (k as f64 * std::f64::consts::TAU / 48.0).sin_cos()).map(move |(s, c)| [6.0 * c, 6.0 * s, z]);
        let mesh = Mesh {
            points: ring(4.0).chain(ring(12.0)).collect(),
            triangles: (0..48).flat_map(|k| [[k, (k + 1) % 48, 48 + k], [(k + 1) % 48, 48 + (k + 1) % 48, 48 + k]]).collect(),
            shift: [0.0; 3],
        };
        let side = json!({"surface_type": "cylinder", "point": [6.0, 0.0, 8.0], "cylinder": {"origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "radius": 6.0}});
        let at = curved_backing_points(&mesh, 3, &side).unwrap();
        assert_eq!(at.len(), BACKING_POINTS);
        for ((p, n), _) in &at {
            assert!((p[0].hypot(p[1]) - 6.0).abs() < 0.05 && (4.0..=12.0).contains(&p[2]), "{p:?}");
            assert!(n[2].abs() < 1e-9 && (n[0] * p[0] + n[1] * p[1]) / p[0].hypot(p[1]) > 0.99, "{n:?}");
        }
        let low = at.iter().filter(|((p, _), _)| p[2] < 6.0).count();
        let front = at.iter().filter(|((p, _), _)| p[1] < 0.0).count();
        assert!((48..=72).contains(&low) && (108..=132).contains(&front), "{low} {front}");
        // A free-form face's triangles can't be told apart.
        assert!(curved_backing_points(&mesh, 3, &json!({"surface_type": "other", "point": [6.0, 0.0, 8.0]})).is_none());
    }

    #[test]
    fn only_a_face_the_silicone_a_hole_or_an_open_side_can_reach_is_looked_at() {
        let probed = |size: [f64; 3], boss: Option<f64>, params: Value| {
            let o = Options::read(&params).unwrap();
            let (mut mesh, bounds, list) = box_part(size);
            if let Some(h) = boss {
                let top = size[2];
                mesh = Mesh::merged(&[mesh, crate::mesh::tests::cuboid([10.0, 10.0, top], [20.0, 20.0, top + h])]);
            }
            let geoms = support_geoms(&list, &[0], &mesh, [0, 1, 2].map(|i| bounds.mid(i))).unwrap();
            backing_probes(&o, &mesh, &list, &[0], &geoms).remove(0).map(|p| (p.at.len(), p.rises))
        };
        let big = [100.0, 90.0, 80.0];
        assert_eq!(probed(big, None, json!({})), None);
        assert_eq!(probed(big, Some(1.0), json!({})), Some((BACKING_POINTS, true)));
        assert_eq!(probed(big, Some(1.0), json!({"support_insert": false})), None);
        for open in [json!({"top": "open"}), json!({"exposed_face": "-Z"}), json!({"support_footprint": "plate"}), json!({"pour_diameter": 60})] {
            assert_eq!(probed(big, None, open), Some((BACKING_POINTS, false)));
        }
        // The pour hole alone can take the whole of a small face.
        assert_eq!(probed([5.0; 3], None, json!({})), Some((BACKING_POINTS, false)));
    }

    #[test]
    fn a_backing_insert_on_the_open_or_exposed_side_needs_silicone_to_back_and_mold_to_be_cut_from() {
        let (mesh, _, list) = box_part([30.0, 20.0, 10.0]);
        let part = [30.0, 20.0, 10.0];
        let curved = SupportGeom { fp: None, lo: [0.0; 2], hi: [0.0; 2], area: 1.0, outline: Vec::new(), flatten: Vec::new() };
        let says = |params: Value, face: usize, with_curved: bool, max: [f64; 3]| {
            let mut geoms = support_geoms(&list, &[face], &mesh, [15.0, 10.0, 5.0]).unwrap();
            if with_curved {
                geoms.push(curved.clone());
            }
            check_support_sides(&Options::read(&params).unwrap(), &geoms, [0.0; 3], max).err().map(|e| format!("{e:?}"))
        };
        let flat = |params: Value, face: usize| says(params, face, false, part);
        let refused = |text: Option<String>, why: &str| assert!(text.as_ref().is_some_and(|t| t.contains(why)), "{text:?} does not say {why}");
        // The open top: only thinner silicone leaves mold under the opening.
        let open = |offset: f64| json!({"top": "open", "support_offset": offset, "keys": false});
        refused(flat(open(0.0), 0), "make Change in silicone over supported faces negative");
        refused(flat(open(2.0), 0), "inside the 7 mm of silicone");
        refused(flat(open(-0.04), 0), "open top");
        assert_eq!(flat(open(-1.0), 0), None);
        assert_eq!(says(open(-1.0), 0, true, part), None);
        refused(flat(json!({"top": "open", "pour_from": "+X"}), 4), "open top");
        // The exposed side has no silicone to back, whatever closes it and however the insert is made.
        for offset in [-4, 0, 2] {
            refused(flat(json!({"exposed_face": "-Z", "support_offset": offset, "keys": false}), 5), "no silicone over it for an insert to back");
            for (thickness, style) in [(3, "block"), (12, "block"), (12, "plate")] {
                let floor = json!({"floor": true, "floor_face": "-Z", "floor_thickness": thickness, "support_offset": offset, "support_style": style, "keys": false});
                refused(flat(floor.clone(), 5), "no silicone over it for an insert to back");
                refused(says(floor.clone(), 5, true, part), "no silicone over it for an insert to back");
                assert_eq!(says(floor, 4, true, part), None);
            }
        }
        // Another side, no insert, or a step below the top of a higher part.
        assert_eq!(flat(open(0.0), 4), None);
        assert_eq!(flat(json!({"exposed_face": "-Z"}), 0), None);
        assert_eq!(flat(json!({"top": "open", "support_insert": false}), 0), None);
        assert_eq!(says(open(0.0), 0, false, [30.0, 20.0, 16.0]), None);
    }

    #[test]
    fn a_face_is_left_unlooked_at_only_when_nothing_can_take_its_mold() {
        let square = |r: f64| vec![(-r, -r), (r, -r), (r, r), (-r, r)];
        let geom = |outline: Vec<Vec<(f64, f64)>>| SupportGeom { fp: None, lo: [-1.0; 2], hi: [1.0; 2], area: 1.0, outline, flatten: Vec::new() };
        let sure = |params: Value, g: &SupportGeom, conformal: bool, rises: bool| surely_backed(&Options::read(&params).unwrap(), g, conformal, rises, Some(0.0));
        // Pour 10 and two vents of 3 take at most 16 mm across the 141 mm diagonal: 23 % of the face.
        let big = geom(vec![square(50.0)]);
        assert!(sure(json!({}), &big, false, false));
        assert!(!sure(json!({}), &big, false, true), "something rises");
        assert!(!sure(json!({}), &geom(Vec::new()), false, false), "no outline");
        assert!(!sure(json!({"top": "open"}), &big, false, false), "open top");
        assert!(!sure(json!({"exposed_face": "-X"}), &big, false, false), "exposed side");
        assert!(!sure(json!({"floor": true}), &big, false, false), "floor");
        // The rectangle can reach past the face; an insert that follows the face never uses it.
        assert!(!sure(json!({"support_footprint": "plate"}), &big, false, false), "rectangle");
        assert!(sure(json!({"support_footprint": "plate"}), &big, true, false));
        // The holes, over the outline's own diagonal and area: 85 % of 10,000 mm2 is 60.1 mm across.
        assert!(sure(json!({"pour_diameter": 60, "vents": 0}), &big, false, false));
        assert!(!sure(json!({"pour_diameter": 61, "vents": 0}), &big, false, false), "pour hole");
        assert!(sure(json!({"vents": 8, "vent_diameter": 6}), &big, false, false));
        assert!(!sure(json!({"vents": 8, "vent_diameter": 7}), &big, false, false), "vents");
        let picked = vec![json!([0, 0, 0]); 8];
        assert!(!sure(json!({"vents": 0, "vents_at": picked, "vent_diameter": 7}), &big, false, false), "picked vents");
        assert!(!sure(json!({}), &geom(vec![square(50.0), square(45.0)]), false, false), "a rim's area");
    }

    #[test]
    fn the_refusal_names_the_cause_and_offers_only_what_helps() {
        let text = |params: Value, cause: NoBacking, conformal: bool| {
            let text = format!("{:?}", no_backing_error(&Options::read(&params).unwrap(), 2, cause, conformal));
            assert!(text.contains("supported face 2 has") && text.to_lowercase().contains("turn backing insert off"), "{text}");
            text
        };
        let offers = |params: Value, cause: NoBacking, conformal: bool| {
            let t = text(params, cause, conformal);
            (t.contains("Monolithic block"), t.contains("Peg root"))
        };
        let plate = json!({"support_style": "plate"});
        assert_eq!(offers(plate.clone(), NoBacking::Silicone, false), (true, false));
        assert_eq!(offers(json!({"support_style": "plate", "peg_anchor": "stake"}), NoBacking::Silicone, false), (true, true));
        assert_eq!(offers(plate.clone(), NoBacking::Opening, false), (false, false));
        assert_eq!(offers(plate.clone(), NoBacking::Silicone, true), (false, false));
        assert_eq!(offers(json!({}), NoBacking::Silicone, false), (false, false));
        // Another insert's fault: it is named, and the silicone is not blamed. What always works comes
        // first; the other order only may, as that face can want the same mold.
        let insert = |number: usize, faces: &[usize]| {
            let error = no_backing_error(&Options::read(&plate).unwrap(), number, NoBacking::Inserts(faces.to_vec()), false);
            let text = format!("{error:?}");
            assert!(!text.contains("rises") && !text.contains("Monolithic block"), "{text}");
            let (cause, ways) = text.split_once("backing insert: the ").unwrap().1.split_once(". Leave ").unwrap();
            let (leave, order) = ways.split_once(" out of Faces needing solid support, or turn Backing insert off. Picking this face before ").unwrap();
            (cause.to_string(), leave.to_string(), order.split('"').next().unwrap().to_string())
        };
        let one = "that one can also work, if enough mold is then left behind that one";
        let more = "those can also work, if enough mold is then left behind them";
        let says = |cause: &str, leave: &str, order: &str| (cause.to_string(), leave.to_string(), order.to_string());
        assert_eq!(insert(2, &[1]), says("insert behind supported face 1 takes the space behind it", "one of the two", one));
        assert_eq!(insert(3, &[2]), says("insert behind supported face 2 takes the space behind it", "one of the two", one));
        // With face 1 left out, face 2's insert could take what it took.
        assert_eq!(insert(3, &[1]), says("insert behind supported face 1 takes the space behind it", "this face", one));
        assert_eq!(insert(3, &[1, 2]), says("inserts behind supported faces 1 and 2 take the space behind it", "this face", more));
        assert_eq!(insert(5, &[1, 2, 4]), says("inserts behind supported faces 1, 2 and 4 take the space behind it", "this face", more));
    }

    #[test]
    fn the_inserts_named_are_those_that_took_enough_mold() {
        // Three faces picked, something rising from the third, 240 points through a 1.5 mm plate: it
        // needs 36 of them in the mold.
        let enough = |inside: usize| backed(inside, 240, 1.5, 10.0, true);
        assert_eq!(takers(10, &[5, 30], enough), Some(vec![2]));
        assert_eq!(takers(10, &[30, 5], enough), Some(vec![1]));
        assert_eq!(takers(10, &[27, 26], enough), Some(vec![1]));
        // Neither gives enough back alone, so both are named.
        assert_eq!(takers(10, &[15, 20], enough), Some(vec![1, 2]));
        assert_eq!(takers(0, &[20, 3, 20], enough), Some(vec![1, 3]));
        // Not enough between them: the silicone's fault.
        assert_eq!(takers(10, &[10, 15], enough), None);
        assert_eq!(takers(10, &[], enough), None);
        // With nothing rising, an insert that took any of it is enough to name; one that took none is not.
        let any = |inside: usize| backed(inside, 240, 1.5, 10.0, false);
        assert_eq!(takers(0, &[0, 1], any), Some(vec![2]));
        assert_eq!(takers(0, &[0, 0], any), None);
    }

    #[test]
    fn a_face_is_looked_at_when_an_earlier_insert_can_take_its_mold() {
        // A step with a wall up from it to a slant, 60 mm long: nothing rises past the slant, but
        // the block behind the step runs up past it.
        let plane = |c: [f64; 3], n: [f64; 3], e1: [f64; 3], half: f64| {
            let r = vec![(-half, -30.0), (half, -30.0), (half, 30.0), (-half, 30.0)];
            let fp = FacePlane { c, n, e1, e2: cross(n, e1) };
            SupportGeom { fp: Some(fp), lo: [-half, -30.0], hi: [half, 30.0], area: 1.0, outline: vec![r], flatten: Vec::new() }
        };
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([-13.0, 0.0, -10.0], [35.0, 60.0, 0.0]),
            crate::mesh::tests::cuboid([-13.0, 0.0, 0.0], [0.0, 60.0, 35.0]),
        ]);
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let step = plane([17.5, 30.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 17.5);
        let slant = plane([-3.5, 30.0, 38.5], [h, 0.0, h], [h, 0.0, -h], 4.95);
        let o = Options::read(&json!({"silicone_wall": 10, "pour_diameter": 6, "vents": 0})).unwrap();
        let probed = |geoms: &[SupportGeom]| -> Vec<bool> {
            let faces: Vec<usize> = (0..geoms.len()).collect();
            let list = vec![json!({"surface_type": "other"}); geoms.len()];
            backing_probes(&o, &mesh, &list, &faces, geoms).iter().map(Option::is_some).collect()
        };
        assert_eq!(probed(&[slant.clone()]), [false]);
        assert_eq!(probed(&[slant.clone(), step.clone()]), [false, true]);
        assert_eq!(probed(&[step.clone(), slant.clone()]), [true, true]);
        // It need not be the one just before.
        let back = plane([-13.0, 30.0, 12.5], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 22.5);
        assert_eq!(probed(&[back.clone(), slant.clone()]), [false, false]);
        assert_eq!(probed(&[step, back, slant.clone()]), [true, true, true]);
        // An earlier face with no outline is boxed, past its edges.
        let boxed = SupportGeom { outline: Vec::new(), ..slant.clone() };
        assert_eq!(probed(&[boxed, slant]), [true, true]);
    }

    #[test]
    fn a_narrow_face_is_looked_at_when_the_pockets_beside_it_can_meet() {
        // 1 mm wide with next to no pour hole: nothing takes its mold but a pocket 0.6 mm in from
        // each side, cut behind the faces beside it.
        let strip = SupportGeom {
            fp: None,
            lo: [-30.0, -0.5],
            hi: [30.0, 0.5],
            area: 1.0, outline: vec![vec![(-30.0, -0.5), (30.0, -0.5), (30.0, 0.5), (-30.0, 0.5)]],
            flatten: Vec::new(),
        };
        let o = Options::read(&json!({"pour_diameter": 0.1, "vents": 0})).unwrap();
        assert!(surely_backed(&o, &strip, false, false, Some(0.0)));
        assert!(surely_backed(&o, &strip, false, false, Some(0.3)));
        assert!(!surely_backed(&o, &strip, false, false, Some(0.6)));
        assert!(!surely_backed(&o, &strip, false, false, None));
    }
}
