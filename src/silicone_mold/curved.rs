//! The Silicone Mold's curved support faces: the surface each lies on, the mesh patch that lies on
//! it, the way out of the part there, and the peg points taken from it.

use super::choices::PegDensity;
use super::curved_room;
use super::planes::{cross, dot, unit};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::mesh::Mesh;
use crate::ring::point_segment_distance;
use serde_json::{Value, json};

/// The analytic surface of a curved support face, for sampling exact peg points on its trimmed
/// mesh and projecting them back onto the true surface. Anything else (a B-spline patch or a mesh
/// face) has no closed form here; it can still be backed, or followed, without pegs.
#[derive(Clone, Copy, Debug)]
pub(super) enum CurveKind {
    Plane { origin: [f64; 3], normal: [f64; 3] },
    Cylinder { origin: [f64; 3], axis: [f64; 3], radius: f64 },
    Sphere { center: [f64; 3], radius: f64 },
    Cone { apex: [f64; 3], axis: [f64; 3], tan_half: f64 },
    Torus { center: [f64; 3], axis: [f64; 3], major: f64, minor: f64 },
}

pub(super) fn curve_kind(face: &Value) -> Option<CurveKind> {
    if face["surface_type"] == "plane" || face.get("plane_normal").is_some_and(|n| !n.is_null()) {
        let normal = unit(host::triple(&face["plane_normal"])?)?;
        let origin = host::triple(&face["centroid"]).or_else(|| host::triple(&face["point"]))?;
        return Some(CurveKind::Plane { origin, normal });
    }
    match face["surface_type"].as_str()? {
        "cylinder" => {
            let c = &face["cylinder"];
            let origin = host::triple(&c["origin"])?;
            let axis = unit(host::triple(&c["axis"])?)?;
            let radius = c["radius"].as_f64()?;
            (radius > 0.0).then_some(CurveKind::Cylinder { origin, axis, radius })
        }
        "sphere" => {
            let s = &face["sphere"];
            let center = host::triple(&s["center"])?;
            let radius = s["radius"].as_f64()?;
            (radius > 0.0).then_some(CurveKind::Sphere { center, radius })
        }
        "cone" => {
            let c = &face["cone"];
            let apex = host::triple(&c["apex"])?;
            let axis = unit(host::triple(&c["axis"])?)?;
            let half = c["half_angle_deg"].as_f64()?.to_radians();
            let tan_half = half.tan();
            (tan_half > 0.0 && half < std::f64::consts::FRAC_PI_2).then_some(CurveKind::Cone { apex, axis, tan_half })
        }
        "torus" => {
            let t = &face["torus"];
            let center = host::triple(&t["center"])?;
            let axis = unit(host::triple(&t["axis"])?)?;
            let major = t["major"].as_f64()?;
            let minor = t["minor"].as_f64()?;
            (major > 0.0 && minor > 0.0).then_some(CurveKind::Torus { center, axis, major, minor })
        }
        _ => None,
    }
}

impl CurveKind {
    fn near(self, p: [f64; 3], tol: f64) -> bool {
        match self {
            CurveKind::Plane { origin, normal } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                dot(v, normal).abs() <= tol
            }
            CurveKind::Cylinder { origin, axis, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * dot(v, axis));
                (dot(radial, radial).sqrt() - radius).abs() <= tol
            }
            CurveKind::Sphere { center, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                (dot(v, v).sqrt() - radius).abs() <= tol
            }
            CurveKind::Cone { apex, axis, tan_half } => {
                let v = [0, 1, 2].map(|i| p[i] - apex[i]);
                let s = dot(v, axis);
                if s <= 0.0 {
                    return false;
                }
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * s);
                (dot(radial, radial).sqrt() - s * tan_half).abs() <= tol
            }
            CurveKind::Torus { center, axis, major, minor } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                let h = dot(v, axis);
                let q = [0, 1, 2].map(|i| v[i] - axis[i] * h);
                let rho = dot(q, q).sqrt();
                ((rho - major).hypot(h) - minor).abs() <= tol
            }
        }
    }

    /// The nearest point on the infinite analytic surface, if one can be taken from `p`.
    fn project(self, p: [f64; 3]) -> Option<[f64; 3]> {
        match self {
            CurveKind::Plane { origin, normal } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                let d = dot(v, normal);
                Some([0, 1, 2].map(|i| p[i] - normal[i] * d))
            }
            CurveKind::Cylinder { origin, axis, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                let s = dot(v, axis);
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * s);
                let u = unit(radial)?;
                Some([0, 1, 2].map(|i| origin[i] + axis[i] * s + u[i] * radius))
            }
            CurveKind::Sphere { center, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                let u = unit(v)?;
                Some([0, 1, 2].map(|i| center[i] + u[i] * radius))
            }
            CurveKind::Cone { apex, axis, tan_half } => {
                let v = [0, 1, 2].map(|i| p[i] - apex[i]);
                let s = dot(v, axis);
                if s <= 1e-9 {
                    return None;
                }
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * s);
                let u = unit(radial)?;
                let r = s * tan_half;
                Some([0, 1, 2].map(|i| apex[i] + axis[i] * s + u[i] * r))
            }
            CurveKind::Torus { center, axis, major, minor } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                let q = [0, 1, 2].map(|i| v[i] - axis[i] * dot(v, axis));
                let qdir = unit(q)?;
                let ring = [0, 1, 2].map(|i| center[i] + qdir[i] * major);
                let tube = [0, 1, 2].map(|i| p[i] - ring[i]);
                let tdir = unit(tube)?;
                Some([0, 1, 2].map(|i| ring[i] + tdir[i] * minor))
            }
        }
    }
}

/// A peg anchor on a supported face: the point on the face and its outward unit normal.
pub(super) type PegAnchor = ([f64; 3], [f64; 3]);

/// The mesh triangles of a face that lies on a plane or a usual curve: the connected patch on that
/// surface nearest `point`, with the surface and how far the mesh may lie from it. `faces` is how
/// many faces the part has. `None` for a free-form face, or when no triangle lies on the surface.
pub(super) fn curved_patch(mesh: &Mesh, faces: usize, face: &Value, point: [f64; 3]) -> Option<(CurveKind, f64, Vec<usize>)> {
    let kind = curve_kind(face)?;
    let (lo, hi) = mesh.bounds();
    let size = (0..3).map(|i| hi[i] - lo[i]).fold(0.0f64, f64::max);
    let base_tol = match faces {
        0..=60 => 0.05,
        61..=250 => 0.12,
        251..=800 => 0.3,
        _ => 0.6,
    };
    let tol = base_tol * (size / 50.0).clamp(1.0, 4.0);
    let near_tol = tol + 1e-4;
    // Triangles whose corners and middle all lie on this surface.
    let mut selected: Vec<usize> = Vec::new();
    for (ti, t) in mesh.triangles.iter().enumerate() {
        let ps = t.map(|i| mesh.points[i]);
        let mid = [0, 1, 2].map(|k| (ps[0][k] + ps[1][k] + ps[2][k]) / 3.0);
        if ps.iter().all(|&p| kind.near(p, near_tol)) && kind.near(mid, near_tol) {
            selected.push(ti);
        }
    }
    if selected.is_empty() {
        return None;
    }
    // The connected patch of those triangles nearest the picked point (other faces on the same
    // analytic surface are left out).
    let mut by_vertex: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (k, &ti) in selected.iter().enumerate() {
        for &v in &mesh.triangles[ti] {
            by_vertex.entry(v).or_default().push(k);
        }
    }
    let seed = selected
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = mesh.triangles[**a].iter().map(|&i| {
                let v = [0, 1, 2].map(|k| mesh.points[i][k] - point[k]);
                dot(v, v)
            }).fold(f64::INFINITY, f64::min);
            let db = mesh.triangles[**b].iter().map(|&i| {
                let v = [0, 1, 2].map(|k| mesh.points[i][k] - point[k]);
                dot(v, v)
            }).fold(f64::INFINITY, f64::min);
            da.total_cmp(&db)
        })
        .map(|(k, _)| k)
        .unwrap_or(0);
    let mut seen = vec![false; selected.len()];
    let mut queue = std::collections::VecDeque::from([seed]);
    seen[seed] = true;
    let mut comp: Vec<usize> = Vec::new();
    while let Some(k) = queue.pop_front() {
        let ti = selected[k];
        comp.push(ti);
        for &v in &mesh.triangles[ti] {
            if let Some(adj) = by_vertex.get(&v) {
                for &j in adj {
                    if !seen[j] {
                        seen[j] = true;
                        queue.push_back(j);
                    }
                }
            }
        }
    }
    Some((kind, tol, comp))
}

/// Exact peg anchors on a flat or curved supported face (points on the true trimmed face and its
/// outward normals). Mesh triangles lying on the analytic surface around the picked point give the
/// face's extent; candidate points are projected onto the exact surface, kept `d` in from the
/// face's edges, spread evenly, and each is confirmed and given its exact outward normal by the host.
/// Also gives about how many the face has room for at this density.
#[allow(clippy::too_many_arguments)]
pub(super) fn curved_peg_anchors(
    part: &str,
    mesh: &Mesh,
    list: &[Value],
    face: &Value,
    point: [f64; 3],
    d: f64,
    density: PegDensity,
    most: usize,
) -> Result<(Vec<PegAnchor>, usize), PluginError> {
    let Some((kind, tol, comp)) = curved_patch(mesh, list.len(), face, point) else { return Ok((Vec::new(), 0)) };
    // Boundary edges of the patch, and its area.
    let mut edge_count: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
    let mut area = 0.0;
    for &ti in &comp {
        let [a, b, c] = mesh.triangles[ti];
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *edge_count.entry((u.min(v), u.max(v))).or_default() += 1;
        }
        let (pa, pb, pc) = (mesh.points[a], mesh.points[b], mesh.points[c]);
        let ab = [0, 1, 2].map(|i| pb[i] - pa[i]);
        let ac = [0, 1, 2].map(|i| pc[i] - pa[i]);
        area += dot(cross(ab, ac), cross(ab, ac)).sqrt() / 2.0;
    }
    let boundary: Vec<([f64; 3], [f64; 3])> = edge_count
        .iter()
        .filter(|(_, n)| **n == 1)
        .map(|(&(u, v), _)| (mesh.points[u], mesh.points[v]))
        .collect();
    // Candidate exact points inside the trimmed patch, at least d in from its edges.
    let sub = if comp.len() > 1500 { 1 } else if comp.len() > 300 { 2 } else { 3 };
    let mut candidates: Vec<[f64; 3]> = Vec::new();
    for &ti in &comp {
        let [a, b, c] = mesh.triangles[ti];
        let (pa, pb, pc) = (mesh.points[a], mesh.points[b], mesh.points[c]);
        for i in 0..=sub {
            for j in 0..=sub - i {
                let k = sub - i - j;
                let (wi, wj, wk) = (i as f64 / sub as f64, j as f64 / sub as f64, k as f64 / sub as f64);
                let q = [0, 1, 2].map(|m| pa[m] * wi + pb[m] * wj + pc[m] * wk);
                let Some(p) = kind.project(q) else { continue };
                let off = [0, 1, 2].map(|m| p[m] - q[m]);
                if dot(off, off).sqrt() > 3.0 * tol + 0.2 {
                    continue;
                }
                if boundary.iter().any(|&(e0, e1)| point_segment_distance(p, e0, e1) < d) {
                    continue;
                }
                candidates.push(p);
            }
        }
    }
    if candidates.is_empty() {
        return Ok((Vec::new(), 0));
    }
    // Thin very dense meshes evenly before choosing anchors.
    if candidates.len() > 4000 {
        let stride = candidates.len().div_ceil(4000);
        candidates = candidates.into_iter().step_by(stride).collect();
    }
    let pitch = density.pitch() * d;
    let wanted = curved_room(area, d, density);
    let target = wanted.min(most);
    // Farthest-point spread from the candidate nearest the pick.
    let mut chosen: Vec<[f64; 3]> = Vec::with_capacity(target);
    let seed_c = candidates
        .iter()
        .min_by(|a, b| {
            let da = (0..3).map(|i| (a[i] - point[i]).powi(2)).sum::<f64>();
            let db = (0..3).map(|i| (b[i] - point[i]).powi(2)).sum::<f64>();
            da.total_cmp(&db)
        })
        .copied();
    if let Some(first) = seed_c {
        chosen.push(first);
        while chosen.len() < target {
            let best = candidates.iter().max_by(|a, b| {
                let da = chosen.iter().map(|q| (0..3).map(|i| (a[i] - q[i]).powi(2)).sum::<f64>()).fold(f64::INFINITY, f64::min);
                let db = chosen.iter().map(|q| (0..3).map(|i| (b[i] - q[i]).powi(2)).sum::<f64>()).fold(f64::INFINITY, f64::min);
                da.total_cmp(&db)
            });
            let Some(best) = best.copied() else { break };
            if chosen.iter().any(|q| (0..3).map(|i| (best[i] - q[i]).powi(2)).sum::<f64>() < (0.8 * pitch).powi(2)) {
                break;
            }
            chosen.push(best);
        }
    }
    // Short of the target, the face itself had no more room.
    let room = if chosen.len() < target { chosen.len() } else { wanted };
    // Confirm each point is on the picked face and read its exact outward normal.
    let reply = run("inspect.classify_points", json!({"body": part, "points": chosen}))?;
    let face_name = face["name"].as_str().unwrap_or("");
    let mut out = Vec::new();
    for (p, r) in chosen.into_iter().zip(reply["results"].as_array().into_iter().flatten()) {
        if r["class"] != "on" {
            continue;
        }
        if !face_name.is_empty() && r["face"].as_str().is_some_and(|f| f != face_name) {
            continue;
        }
        if let Some(n) = host::triple(&r["normal"]).and_then(unit) {
            out.push((p, n));
        }
    }
    Ok((out, room))
}

/// The outward normal of a curved face near `point`, from its mesh triangle (winding outward).
pub(super) fn mesh_outward(mesh: &Mesh, point: [f64; 3], kind: CurveKind, tol: f64) -> Option<[f64; 3]> {
    let mut best: Option<(f64, [f64; 3])> = None;
    for t in &mesh.triangles {
        let ps = t.map(|i| mesh.points[i]);
        let mid = [0, 1, 2].map(|k| (ps[0][k] + ps[1][k] + ps[2][k]) / 3.0);
        let d = (0..3).map(|k| (mid[k] - point[k]).powi(2)).sum::<f64>();
        if best.as_ref().is_some_and(|(b, _)| *b <= d) {
            continue;
        }
        if !ps.iter().all(|&p| kind.near(p, tol + 1e-3)) {
            continue;
        }
        let ab = [0, 1, 2].map(|i| ps[1][i] - ps[0][i]);
        let ac = [0, 1, 2].map(|i| ps[2][i] - ps[0][i]);
        if let Some(n) = unit(cross(ab, ac)) {
            best = Some((d, n));
        }
    }
    best.map(|(_, n)| n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytic_surfaces_project_onto_themselves_and_reject_far_points() {
        let plane = CurveKind::Plane { origin: [1.0, 2.0, 5.0], normal: [0.0, 0.0, 1.0] };
        let q = plane.project([4.0, 5.0, 9.0]).unwrap();
        assert!((0..3).all(|i| (q[i] - [4.0, 5.0, 5.0][i]).abs() < 1e-12));
        assert!(plane.near(q, 1e-12) && !plane.near([4.0, 5.0, 6.0], 0.5));

        let cyl = CurveKind::Cylinder { origin: [0.0, 1.0, 0.0], axis: [0.0, 0.0, 1.0], radius: 10.0 };
        let q = cyl.project([12.0, 1.0, 5.0]).unwrap();
        assert!((0..3).all(|i| (q[i] - [10.0, 1.0, 5.0][i]).abs() < 1e-12));
        assert!(cyl.near(q, 1e-12) && !cyl.near([11.0, 1.0, 5.0], 0.5));

        let ball = CurveKind::Sphere { center: [0.0, 0.0, 0.0], radius: 5.0 };
        let q = ball.project([10.0, 0.0, 0.0]).unwrap();
        assert!((q[0] - 5.0).abs() < 1e-12 && ball.near(q, 1e-12) && !ball.near([6.0, 0.0, 0.0], 0.5));

        let cone = CurveKind::Cone { apex: [0.0, 0.0, 10.0], axis: [0.0, 0.0, -1.0], tan_half: 1.0 };
        let q = cone.project([4.0, 0.0, 5.0]).unwrap();
        assert!((q[0] - 5.0).abs() < 1e-12 && (q[2] - 5.0).abs() < 1e-12);
        assert!(cone.near(q, 1e-12) && !cone.near([4.0, 0.0, 5.0], 0.5));

        let torus = CurveKind::Torus { center: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], major: 10.0, minor: 3.0 };
        let q = torus.project([14.0, 0.0, 1.0]).unwrap();
        let s = 17.0f64.sqrt();
        assert!((q[0] - (10.0 + 12.0 / s)).abs() < 1e-12 && q[1].abs() < 1e-12 && (q[2] - 3.0 / s).abs() < 1e-12);
        assert!(torus.near(q, 1e-12) && !torus.near([14.0, 0.0, 1.0], 0.5));
    }
}
