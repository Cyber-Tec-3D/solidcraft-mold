//! The Silicone Mold's flat-face outlines: a face's boundary loops from the part's mesh, and the
//! prism that stands on them.

use super::planes::{FacePlane, cross, dot, plane_tolerance, poly_area};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::keepout;
use crate::mesh::Mesh;
use crate::plan::Frame;
use serde_json::json;

/// The boundary loops of the flat face of the part lying in `fp`'s plane, taken from the part's
/// mesh triangles on that plane (the connected patch at `seed`). Returns plane coordinates (u, v)
/// from the face centroid, the largest loop first and counter-clockwise, any holes after it.
/// `None` when the mesh has no usable patch there (the caller falls back to a rectangle).
pub(super) fn face_outline(mesh: &Mesh, fp: &FacePlane, seed: [f64; 3]) -> Option<Vec<Vec<(f64, f64)>>> {
    // Undo host::part_mesh's bbox-alignment shift: on a tessellated face it moves the outline's
    // centre and sets one side flush with the true face edge, where it can stick to a cavity wall.
    let pts: Vec<[f64; 3]> = mesh
        .points
        .iter()
        .map(|p| [0, 1, 2].map(|i| p[i] - mesh.shift[i]))
        .collect();
    let (bmin, bmax) = mesh.bounds();
    let size = (0..3).map(|i| bmax[i] - bmin[i]).fold(0.0f64, f64::max).max(1.0);
    let plane_tol = plane_tolerance(mesh);
    let on_plane: Vec<usize> = (0..mesh.triangles.len())
        .filter(|&k| {
            mesh.triangles[k].iter().all(|&vi| {
                let p = pts[vi];
                dot([0, 1, 2].map(|i| p[i] - fp.c[i]), fp.n).abs() <= plane_tol
            })
        })
        .collect();
    if on_plane.is_empty() {
        return None;
    }
    let centroid_of = |k: usize| {
        let ps = mesh.triangles[k].map(|vi| pts[vi]);
        [0, 1, 2].map(|i| (ps[0][i] + ps[1][i] + ps[2][i]) / 3.0)
    };
    let seed_tri = *on_plane.iter().min_by(|&&a, &&b| {
        let ca = centroid_of(a);
        let cb = centroid_of(b);
        let da: f64 = (0..3).map(|i| (ca[i] - seed[i]).powi(2)).sum();
        let db: f64 = (0..3).map(|i| (cb[i] - seed[i]).powi(2)).sum();
        da.total_cmp(&db)
    })?;
    // Connected patch through shared edges.
    let mut edge_tris: std::collections::HashMap<(usize, usize), Vec<usize>> = std::collections::HashMap::new();
    for &k in &on_plane {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            edge_tris.entry((p.min(q), p.max(q))).or_default().push(k);
        }
    }
    let mut in_patch: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut stack = vec![seed_tri];
    in_patch.insert(seed_tri);
    while let Some(k) = stack.pop() {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if let Some(adj) = edge_tris.get(&(p.min(q), p.max(q))) {
                for &t in adj {
                    if in_patch.insert(t) {
                        stack.push(t);
                    }
                }
            }
        }
    }
    // Count edges in the patch to find the boundary, keeping each boundary edge's direction.
    let mut edge_count: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
    for &k in &in_patch {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *edge_count.entry((p.min(q), p.max(q))).or_default() += 1;
        }
    }
    let mut next: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut edge_total = 0usize;
    for &k in &in_patch {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if edge_count.get(&(p.min(q), p.max(q))) == Some(&1) {
                next.entry(p).or_default().push(q);
                edge_total += 1;
            }
        }
    }
    let mut visited = 0usize;
    let mut loops: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    while visited < edge_total {
        let Some((&start, _)) = starts.iter().find_map(|s| next.get(s).filter(|v| !v.is_empty()).map(|v| (s, v))) else { break };
        let mut ring: Vec<usize> = Vec::new();
        let mut cur = start;
        loop {
            let Some(list) = next.get_mut(&cur) else { break };
            let Some(nx) = list.pop() else { break };
            visited += 1;
            ring.push(cur);
            cur = nx;
            if cur == start || visited > edge_total {
                break;
            }
        }
        if ring.len() < 3 {
            continue;
        }
        // Simplify: drop repeated and collinear points.
        let mut simp: Vec<usize> = Vec::with_capacity(ring.len());
        for &vi in &ring {
            while simp.len() >= 2 {
                let a = pts[simp[simp.len() - 2]];
                let b = pts[simp[simp.len() - 1]];
                let c = pts[vi];
                let ab = [0, 1, 2].map(|i| b[i] - a[i]);
                let bc = [0, 1, 2].map(|i| c[i] - b[i]);
                let cr = cross(ab, bc);
                if dot(cr, cr).sqrt() < 1e-9 * size {
                    simp.pop();
                } else {
                    break;
                }
            }
            if simp.last() != Some(&vi) {
                simp.push(vi);
            }
        }
        while simp.len() >= 2 && simp.first() == simp.last() {
            simp.pop();
        }
        if simp.len() >= 3 {
            let pts: Vec<(f64, f64)> = simp
                .iter()
                .map(|&vi| {
                    let d = [0, 1, 2].map(|i| pts[vi][i] - fp.c[i]);
                    (dot(d, fp.e1), dot(d, fp.e2))
                })
                .collect();
            if pts.iter().map(|p| p.0 * p.0 + p.1 * p.1).sum::<f64>() > 1e-12 {
                loops.push(pts);
            }
        }
    }
    if loops.is_empty() {
        return None;
    }
    // Counter-clockwise orientation relative to the face normal; the largest loop is the outer one.
    loops.sort_by(|a, b| poly_area(b).abs().total_cmp(&poly_area(a).abs()));
    if poly_area(&loops[0]) < 0.0 {
        for l in &mut loops {
            l.reverse();
        }
    }
    Some(loops)
}

/// A prism over a flat face's outline: its sketch on the plane at `start` outside the face, extruded
/// `height` along the face normal. Each region (an outer loop with its holes, by the sketch's
/// even-odd nesting) gets its own sketch and extrusion, one body each, so its history belongs only
/// to that body and is removed: a single extrusion of several regions would share its feature
/// between bodies and the host refuses to remove it. The tool leaves nothing behind in the design.
pub(super) fn outline_prism(f: Frame, fp: &FacePlane, outline: &[Vec<(f64, f64)>], start: f64, height: f64, name: &str) -> Result<Vec<String>, PluginError> {
    let _ = f;
    let regions = keepout::grouped(outline);
    let many = regions.len() > 1;
    let mut bodies = Vec::with_capacity(regions.len());
    for (r, region) in regions.into_iter().enumerate() {
        let tag = if many { format!(" {}", r + 1) } else { String::new() };
        let reply = run("sketch.create", json!({
            "plane": {"origin": fp.along(fp.c, start), "x_dir": fp.e1, "y_dir": fp.e2},
            "name": format!("{name} outline{tag}")
        }))?;
        let id = reply["sketch"].clone();
        for ring in &region {
            let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
            run("sketch.line", json!({"points": points, "closed": true}))?;
        }
        run("sketch.finish", json!({}))?;
        let made = run("solid.extrude", json!({"sketch": id, "distance": height, "operation": "new", "body_name": format!("{name}{tag}")}))?;
        let first = host::created(&made, "solid.extrude")?;
        let body = made["created_bodies"].as_array().into_iter().flatten().find_map(|v| v.as_str()).map(str::to_string).unwrap_or(first);
        run("body.remove_history", json!({"body": body}))?;
        bodies.push(body);
    }
    Ok(bodies)
}

#[cfg(test)]
mod tests {
    use super::super::planes::inside_outline;
    use super::*;

    #[test]
    fn a_face_outline_is_the_real_face_polygon_not_its_bounding_box() {
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let fp = FacePlane { c: [15.0, 10.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let loops = face_outline(&mesh, &fp, [15.0, 10.0, 10.0]).unwrap();
        assert_eq!(loops.len(), 1);
        assert!((poly_area(&loops[0]) - 600.0).abs() < 1e-6);
        assert!(inside_outline(&loops, 10.0, 5.0));
        assert!(!inside_outline(&loops, 16.0, 0.0));
        // A hole loop excludes its interior.
        let ring = vec![
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            vec![(3.0, 3.0), (3.0, 7.0), (7.0, 7.0), (7.0, 3.0)],
        ];
        assert!(inside_outline(&ring, 1.0, 1.0));
        assert!(!inside_outline(&ring, 5.0, 5.0));
        // A mesh shifted by host::part_mesh to touch the body's exact box still gives the true
        // face outline (shift undone), not one moved off centre onto the face edge.
        let mut shifted = mesh.clone();
        shifted.translate([0.5, -0.25, 0.1]);
        let loops = face_outline(&shifted, &fp, [15.5, 9.75, 10.1]).unwrap();
        assert_eq!(loops.len(), 1);
        let min_u = loops[0].iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let max_u = loops[0].iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_u + 15.0).abs() < 1e-9 && (max_u - 15.0).abs() < 1e-9);
    }
}
