//! The Silicone Mold's picked faces: finding them among the part's faces, moving them for another
//! silicone thickness (and which keys that reaches), and whether SolidCraft's offset will take the
//! part.

use super::choices::Method;
use super::curved::{CurveKind, curve_kind, curved_patch};
use super::options::Options;
use super::planes::{cross, dot, unit};
use super::{AUTO_OFFSET_MAX_FACES, face_key_constrained};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::invalid;
use crate::mesh::Mesh;
use crate::offset_guard;
use crate::ring::{self, triangle_distance};
use serde_json::{Value, json};

/// The triangles of the picked faces over which thicker silicone can reach a registration key
/// (`face_key_constrained`). A free-form face's triangles can't be told apart, so it gives none.
pub(super) fn side_face_triangles(mesh: &Mesh, list: &[Value], support_idx: &[usize], pull: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    support_idx
        .iter()
        .filter_map(|&i| list.get(i))
        .filter(|face| face_key_constrained(face, pull))
        .filter_map(|face| curved_patch(mesh, list.len(), face, host::triple(&face["point"])?))
        .flat_map(|(_, _, patch)| patch.into_iter().map(|t| mesh.triangles[t].map(|v| mesh.points[v])))
        .collect()
}

/// The part's mesh with some faces, each given as its triangles, moved `by` along their normals (out
/// for more): what a layer with another thickness over those faces is grown from. The faces beside
/// them stretch or shrink along, as every corner at a moved corner's place moves with it. Where picked faces meet,
/// the corner goes to where the moved faces meet: `by` off each of them. A face moved in also keeps its corners on
/// the faces beside it that aren't picked, where those reach that far: a slope there would tilt in with the edge, and
/// get less than its full layer.
pub(super) fn with_faces_moved(mesh: &Mesh, faces: &[Vec<usize>], by: f64) -> Mesh {
    let place = |p: [f64; 3]| p.map(|x| (x * 1e5).round() as i64);
    // The way out of each picked face at a corner, and how far to go.
    let mut ways: std::collections::HashMap<[i64; 3], Vec<([f64; 3], f64)>> = std::collections::HashMap::new();
    for face in faces {
        let mut normals: std::collections::HashMap<[i64; 3], [f64; 3]> = std::collections::HashMap::new();
        for &t in face {
            let [a, b, c] = mesh.triangles[t].map(|i| mesh.points[i]);
            let side = |to: [f64; 3]| [0, 1, 2].map(|i| to[i] - a[i]);
            let Some(n) = unit(cross(side(b), side(c))) else { continue };
            for p in [a, b, c] {
                let sum = normals.entry(place(p)).or_default();
                *sum = [0, 1, 2].map(|i| sum[i] + n[i]);
            }
        }
        for (at, n) in normals {
            ways.entry(at).or_default().extend(unit(n).map(|n| (n, by)));
        }
    }
    // The triangles beside the picked faces, by the moved corners they have.
    let mut beside: std::collections::HashMap<[i64; 3], Vec<[[f64; 3]; 3]>> = std::collections::HashMap::new();
    if by < 0.0 {
        let picked: std::collections::HashSet<usize> = faces.iter().flatten().copied().collect();
        for t in (0..mesh.triangles.len()).filter(|t| !picked.contains(t)) {
            let corners = mesh.triangles[t].map(|i| mesh.points[i]);
            for at in corners.map(place).into_iter().filter(|at| ways.contains_key(at)) {
                beside.entry(at).or_default().push(corners);
            }
        }
    }
    let mut shift: std::collections::HashMap<[i64; 3], [f64; 3]> = std::collections::HashMap::new();
    for &p in &mesh.points {
        let at = place(p);
        let Some(ways) = ways.get(&at).filter(|_| !shift.contains_key(&at)) else { continue };
        let near = beside.get(&at).map_or(&[][..], |b| b);
        shift.insert(at, slide(p, ways, near).unwrap_or_else(|| miter(ways)));
    }
    let points = mesh.points.iter().map(|&p| shift.get(&place(p)).map_or(p, |s| [0, 1, 2].map(|i| p[i] + s[i]))).collect();
    Mesh { points, triangles: mesh.triangles.clone(), shift: mesh.shift }
}

/// How far a corner between moved faces may go, in times the faces' own move: past it (edges sharper than about 29
/// degrees) the corner would run off to a spike.
const MITER_MOST: f64 = 4.0;

/// The least move that takes a corner off each face by its own distance: `ways` are the faces' ways out (unit
/// vectors), each with that distance. A face within about 3 degrees of what the ones before it span adds nothing, so
/// the same face twice moves it once.
fn miter(ways: &[([f64; 3], f64)]) -> [f64; 3] {
    let mut spanned: Vec<[f64; 3]> = Vec::new();
    let mut shift = [0.0; 3];
    for &(n, by) in ways {
        // What of `n` is square to the faces before: a move along it leaves the corner where it is off those.
        let mut new = n;
        for e in &spanned {
            let along = dot(n, *e);
            new = [0, 1, 2].map(|i| new[i] - along * e[i]);
        }
        let size = dot(new, new).sqrt();
        if size < 0.05 {
            continue;
        }
        let step = (by - dot(shift, n)) / (size * size);
        shift = [0, 1, 2].map(|i| shift[i] + step * new[i]);
        spanned.push(new.map(|x| x / size));
    }
    let most = MITER_MOST * ways.iter().map(|w| w.1.abs()).fold(0.0, f64::max);
    let far = dot(shift, shift).sqrt();
    if far > most { shift.map(|x| x * most / far) } else { shift }
}

/// [`miter`] for the corner `p` that also keeps it on the triangles `beside` it, or none when they don't let it: it
/// must end within one of them, so none turns over.
fn slide(p: [f64; 3], ways: &[([f64; 3], f64)], beside: &[[[f64; 3]; 3]]) -> Option<[f64; 3]> {
    let still = beside.iter().filter_map(|&[a, b, c]| unit(cross([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i])))).map(|n| (n, 0.0));
    let all: Vec<([f64; 3], f64)> = ways.iter().copied().chain(still).collect();
    let shift = miter(&all);
    let to = [0, 1, 2].map(|i| p[i] + shift[i]);
    let held = all.iter().all(|&(n, by)| (dot(shift, n) - by).abs() < 0.01);
    (held && beside.iter().any(|t| ring::triangle_distance(to, t) < 0.01)).then_some(shift)
}

/// The triangles of the flat face at `point` whose way out is `normal`: those joined to the nearest one in its own
/// plane. Closer than [`curved_patch`], which lets by as much as a coarse mesh of a curve strays, so that the walls
/// of a low step or a small chamfer beside the face are not taken for it.
fn flat_patch(mesh: &Mesh, point: [f64; 3], normal: [f64; 3]) -> Vec<usize> {
    let corners = |t: usize| mesh.triangles[t].map(|i| mesh.points[i]);
    let level = |p: [f64; 3]| dot(p, normal);
    let along: Vec<usize> = (0..mesh.triangles.len())
        .filter(|&t| {
            let [a, b, c] = corners(t);
            unit(cross([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]))).is_some_and(|n| dot(n, normal).abs() > 0.9999)
        })
        .collect();
    let Some(&first) = along.iter().min_by(|&&s, &&t| triangle_distance(point, &corners(s)).total_cmp(&triangle_distance(point, &corners(t)))) else { return Vec::new() };
    let at = level(corners(first)[0]);
    let place = |p: [f64; 3]| p.map(|x| (x * 1e5).round() as i64);
    let mut by_corner: std::collections::HashMap<[i64; 3], Vec<usize>> = std::collections::HashMap::new();
    for &t in along.iter().filter(|&&t| corners(t).iter().all(|&p| (level(p) - at).abs() < 5e-3)) {
        for p in corners(t) {
            by_corner.entry(place(p)).or_default().push(t);
        }
    }
    let mut seen = std::collections::HashSet::from([first]);
    let mut patch = vec![first];
    let mut next = 0;
    while next < patch.len() {
        for p in corners(patch[next]) {
            // Each corner's triangles are taken once.
            for t in by_corner.remove(&place(p)).unwrap_or_default() {
                if seen.insert(t) {
                    patch.push(t);
                }
            }
        }
        next += 1;
    }
    patch
}

/// The triangles of each of the faces `picked` from `list`, for [`with_faces_moved`]. A face with none is left out.
pub(super) fn faces_to_move(mesh: &Mesh, list: &[Value], picked: &[usize]) -> Vec<Vec<usize>> {
    picked
        .iter()
        .filter_map(|&i| {
            let point = host::triple(&list[i]["point"])?;
            match curve_kind(&list[i])? {
                CurveKind::Plane { normal, .. } => Some(flat_patch(mesh, point, normal)).filter(|p| !p.is_empty()),
                _ => curved_patch(mesh, list.len(), &list[i], point).map(|(_, _, patch)| patch),
            }
        })
        .collect()
}

/// Whether every one of `points` lies within `reach` of the `triangles`: a key whose failed probe
/// points all do was taken by the silicone over those faces, and by nothing else.
pub(super) fn all_within(points: &[[f64; 3]], triangles: &[[[f64; 3]; 3]], reach: f64) -> bool {
    points.iter().all(|&p| triangles.iter().any(|t| triangle_distance(p, t) <= reach))
}

/// Whether SolidCraft's offset will take the part at this layer. A refused command ends the run, so
/// `Auto` has to look first: a part with faces that are neither planes nor the usual curves (made
/// from a mesh, say) is sent to the outline method, and so is one with a hollow curve (a hole, an
/// inside fillet) tighter than the layer, where the offset folds, one with a shape
/// [`offset_guard::refused`] knows, and a heavy B-rep with more than `AUTO_OFFSET_MAX_FACES` faces,
/// where the kernel's round offset grinds or refuses. The prism is never chosen automatically: it
/// is only built when picked.
pub(super) fn offset_will_work(o: &Options, part: &str, mesh: &Mesh) -> Result<bool, PluginError> {
    match o.method {
        Method::Offset => return Ok(true),
        Method::Outline | Method::Loft | Method::Prism => return Ok(false),
        Method::Auto => {}
    }
    let faces = run("model.faces", json!({"body": part}))?;
    let list = faces["faces"].as_array().cloned().unwrap_or_default();
    if list.iter().any(|f| f["surface_type"] == "other") || list.len() > AUTO_OFFSET_MAX_FACES || offset_guard::refused(&list, mesh, o.silicone) {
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
        // A slot with round ends exactly as tight as the layer is refused too.
        if radius > o.silicone + 1e-3 {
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
pub(super) fn pick_indices(items: &[Value], list: &[Value], field: &str) -> Result<Vec<usize>, PluginError> {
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

#[cfg(test)]
mod tests {
    use super::super::tests::box_part;
    use super::*;
    use crate::mesh::Columns;
    use crate::plan::{Bounds, Frame};

    #[test]
    fn a_flat_face_is_moved_without_the_low_step_beside_it() {
        // A 40 x 20 x 10 block with a step 0.2 lower along one side, whose wall a curved face's tolerance takes in.
        let part = Mesh::merged(&[crate::mesh::tests::cuboid([0.0; 3], [40.0, 20.0, 10.0]), crate::mesh::tests::cuboid([40.0, 0.0, 0.0], [50.0, 20.0, 9.8])]);
        let top = flat_patch(&part, [20.0, 10.0, 10.0], [0.0, 0.0, 1.0]);
        assert_eq!(top.len(), 2);
        assert!(top.iter().all(|&t| part.triangles[t].iter().all(|&i| part.points[i][2] == 10.0)));
        let moved = with_faces_moved(&part, &[top], 2.5);
        assert_eq!(moved.bounds(), ([0.0; 3], [50.0, 20.0, 12.5]));
        let step = flat_patch(&part, [45.0, 10.0, 9.8], [0.0, 0.0, 1.0]);
        assert_eq!(with_faces_moved(&part, &[step], 2.5).bounds().1, [50.0, 20.0, 12.3]);
    }

    #[test]
    fn picked_faces_that_meet_are_each_moved_by_the_change_and_no_more() {
        // A top at z = 10 and a 45 degree slope down from its edge at x = 10, then a face across both ends at y = 0.
        let points = vec![[0.0, 0.0, 10.0], [10.0, 0.0, 10.0], [10.0, 30.0, 10.0], [0.0, 30.0, 10.0], [20.0, 0.0, 0.0], [20.0, 30.0, 0.0], [0.0; 3]];
        let part = Mesh { points, triangles: vec![[0, 1, 2], [0, 2, 3], [1, 4, 5], [1, 5, 2], [0, 6, 4], [0, 4, 1]], shift: [0.0; 3] };
        let (top, slope, end) = (vec![0, 1], vec![2, 3], vec![4, 5]);
        let tilted = 0.5f64.sqrt();
        for by in [4.0, -4.0] {
            let moved = with_faces_moved(&part, &[top.clone(), slope.clone(), end.clone()], by);
            let off = |i: usize, n: [f64; 3]| dot([0, 1, 2].map(|k| moved.points[i][k] - part.points[i][k]), n);
            for (corners, n) in [([0, 1, 2, 3], [0.0, 0.0, 1.0]), ([1, 4, 5, 2], [tilted, 0.0, tilted]), ([0, 6, 4, 1], [0.0, -1.0, 0.0])] {
                for i in corners {
                    assert!((off(i, n) - by).abs() < 1e-9, "corner {i} is {} off a face moved by {by}", off(i, n));
                }
            }
            // One flat face that SolidCraft keeps as two is still moved once.
            assert_eq!(with_faces_moved(&part, &[top.clone(), top.clone()], by).points[0], [0.0, 0.0, 10.0 + by]);
        }
        // A blade's edge doesn't run off into the distance.
        let blade = Mesh { points: vec![[0.0, 0.0, 0.0], [0.0, 9.0, 0.0], [-50.0, 0.0, 3.0], [-50.0, 0.0, -3.0]], triangles: vec![[0, 1, 2], [0, 3, 1]], shift: [0.0; 3] };
        let moved = with_faces_moved(&blade, &[vec![0], vec![1]], 2.0);
        assert!(moved.points[0].iter().map(|x| x * x).sum::<f64>().sqrt() < 2.0 * MITER_MOST + 1e-9);
    }

    #[test]
    fn a_face_moved_in_leaves_the_slope_beside_it_where_it_is() {
        // A 40 x 30 x 20 block with a slope of `cut` mm down from its top's +X edge.
        let block = |cut: f64| {
            let ring = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0 - cut], [40.0 - cut, 20.0], [0.0, 20.0]];
            let points: Vec<[f64; 3]> = [0.0, 30.0].iter().flat_map(|&y| ring.map(|[x, z]| [x, y, z])).collect();
            let mut triangles = vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [5, 7, 6], [5, 8, 7], [5, 9, 8]];
            triangles.extend((0..5).flat_map(|k| { let n = (k + 1) % 5; [[k, k + 5, n + 5], [k, n + 5, n]] }));
            Mesh { points, triangles, shift: [0.0; 3] }
        };
        let top = |m: &Mesh| -> Vec<usize> { (0..m.triangles.len()).filter(|&t| m.triangles[t].iter().all(|&i| m.points[i][2] == 20.0)).collect() };
        let moved = |cut: f64, by: f64| { let m = block(cut); let t = top(&m); with_faces_moved(&m, &[t], by) };
        let near = |p: [f64; 3], q: [f64; 3]| (0..3).all(|i| (p[i] - q[i]).abs() < 1e-9);
        // Thinner: the edge slides down the slope, which keeps its full layer.
        let m = moved(10.0, -4.0);
        assert!(near(m.points[3], [34.0, 0.0, 16.0]) && near(m.points[8], [34.0, 30.0, 16.0]), "{:?}", m.points);
        assert!(near(m.points[4], [0.0, 0.0, 16.0]));
        // A slope too short for that: straight down, as past its end there is no slope to slide on.
        assert!(near(moved(1.0, -4.0).points[3], [39.0, 0.0, 16.0]));
        // Thicker: straight up, which leaves the slope no less.
        assert!(near(moved(10.0, 4.0).points[3], [30.0, 0.0, 24.0]));
    }

    /// The share of a 24 mm pour hole at each of `at` estimated to open into a 3 mm layer round a
    /// 30 x 20 x 10 block, with `by` more silicone over its +X face.
    fn estimated_shares(by: f64, at: &[(f64, f64)]) -> Vec<usize> {
        // Each triangle with its own corners, as a mesh with split edges has them.
        let whole = crate::mesh::tests::cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        let points: Vec<[f64; 3]> = whole.triangles.iter().flatten().map(|&i| whole.points[i]).collect();
        let triangles: Vec<[usize; 3]> = (0..whole.triangles.len()).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        let part = Mesh { points, triangles, shift: [0.0; 3] };
        let side: Vec<usize> = (0..part.triangles.len()).filter(|&t| part.triangles[t].iter().all(|&i| part.points[i][0] == 30.0)).collect();
        let moved = with_faces_moved(&part, &[side], by);
        let (lo, hi) = moved.bounds();
        assert_eq!((lo, hi), ([0.0; 3], [30.0 + by, 20.0, 10.0]));
        let columns = Columns::new(&part);
        let map = ring::LayerMap::new(&columns, &Columns::new(&moved), &Bounds { min: lo, max: hi }, 9.75, 3.0);
        let samples = ring::disc_samples(12.0);
        at.iter().map(|&p| 100 * map.open_count(p, &samples, |_| true) / samples.len()).collect()
    }

    #[test]
    fn thicker_silicone_over_a_side_leaves_a_pour_hole_more_room_there() {
        let (thick, other) = ((31.95, 9.5), (-1.95, 9.5));
        let same = estimated_shares(0.0, &[thick, other]);
        assert!(same[0] < ring::MIN_OPEN_PERCENT && same[0] == same[1], "{same:?}");
        let more = estimated_shares(4.0, &[thick, other]);
        assert!(more[0] >= ring::MIN_OPEN_PERCENT && more[1] == same[1], "{more:?}");
    }

    #[test]
    fn thinner_silicone_over_a_side_leaves_a_pour_hole_less_room_there() {
        let (thin, other) = ((31.95, 9.5), (-1.95, 9.5));
        let same = estimated_shares(0.0, &[thin, other]);
        let less = estimated_shares(-2.0, &[thin, other]);
        assert!(less[0] < same[0] && less[1] == same[1], "{same:?} {less:?}");
    }

    #[test]
    fn a_key_is_put_down_to_thicker_silicone_only_near_a_picked_side_face() {
        let (mesh, _, list) = box_part([30.0, 20.0, 10.0]);
        let pull = Frame::new(2).normal();
        // Face 2 is the -X side: points up to 8 mm out from it are in a 5 + 3 mm layer.
        let side = side_face_triangles(&mesh, &list, &[2], pull);
        assert_eq!(side.len(), 2);
        assert!(all_within(&[[-7.2, 10.0, 5.0], [-7.9, 0.0, 10.0]], &side, 8.1));
        // One point out of its reach (a hole across the box, say) and the face is not the reason.
        assert!(!all_within(&[[-7.2, 10.0, 5.0], [37.2, 10.0, 5.0]], &side, 8.1));
        assert!(!all_within(&[[-8.5, 10.0, 5.0]], &side, 8.1));
        // A top face square to the pull is not counted, and nothing is in reach of no face.
        let top = side_face_triangles(&mesh, &list, &[0], pull);
        assert!(top.is_empty() && !all_within(&[[15.0, 10.0, 12.0]], &top, 8.1));
    }
}
