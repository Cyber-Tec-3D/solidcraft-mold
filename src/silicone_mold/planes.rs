//! The Silicone Mold's flat faces: vector maths, a face's frame and footprint, slabs standing on
//! its plane, and area and inside tests on outlines in it.

use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::invalid;
use crate::mesh::Mesh;
use serde_json::{Value, json};

pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot(v, v).sqrt();
    (len > 1e-12).then(|| v.map(|x| x / len))
}

/// A flat face's frame: centre `c`, outward unit normal `n`, and in-plane axes `e1`, `e2` with
/// `e1 x e2 = n`.
#[derive(Clone, Copy, Debug)]
pub(super) struct FacePlane {
    pub(super) c: [f64; 3],
    pub(super) n: [f64; 3],
    pub(super) e1: [f64; 3],
    pub(super) e2: [f64; 3],
}

impl FacePlane {
    /// The point at (u, v) from the face's centre.
    pub(super) fn at(&self, u: f64, v: f64) -> [f64; 3] {
        [0, 1, 2].map(|i| self.c[i] + self.e1[i] * u + self.e2[i] * v)
    }

    /// `p` moved `w` along the outward normal.
    pub(super) fn along(&self, p: [f64; 3], w: f64) -> [f64; 3] {
        [0, 1, 2].map(|i| p[i] + self.n[i] * w)
    }

    pub(super) fn axis_aligned(&self) -> bool {
        fn one(x: f64) -> bool {
            x.abs() < 1e-9 || (x.abs() - 1.0).abs() < 1e-9
        }
        [self.n, self.e1, self.e2].iter().all(|v| v.iter().all(|&x| one(x)))
    }
}

/// The frame of a flat face of the part. Curved faces are refused: pegs and the backing insert are
/// cut square to a plane.
pub(super) fn face_plane(face: &Value, centre: [f64; 3]) -> Result<FacePlane, PluginError> {
    let n = host::triple(&face["plane_normal"]).and_then(unit).ok_or_else(|| invalid("support_faces", "pick a face: a flat face, or a curved one with the exact offset method"))?;
    let c = host::triple(&face["centroid"]).or_else(|| host::triple(&face["point"])).unwrap_or(centre);
    // The rotation taking +Z to n, applied to +X, gives e1; e2 = n x e1 so e1 x e2 = n.
    let u = cross([0.0, 0.0, 1.0], n);
    let s = dot(u, u).sqrt();
    let (e1, e2) = if s < 1e-9 {
        if n[2] >= 0.0 {
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        } else {
            ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0])
        }
    } else {
        let axis = u.map(|x| x / s);
        let angle = n[2].clamp(-1.0, 1.0).acos();
        let (c0, sn) = (angle.cos(), angle.sin());
        let x = [1.0, 0.0, 0.0];
        let ax = cross(axis, x);
        let ad = dot(axis, x);
        let e1 = [0, 1, 2].map(|i| x[i] * c0 + ax[i] * sn + axis[i] * ad * (1.0 - c0));
        (e1, cross(n, e1))
    };
    Ok(FacePlane { c, n, e1, e2 })
}

/// A flat face's reach in its own plane, from the mesh points on the face near its middle, or a
/// square about the middle as big as its area. (low, high) on `e1`, `e2` from the face's centre.
pub(super) fn plane_footprint(mesh: &Mesh, fp: &FacePlane, area: f64) -> ([f64; 2], [f64; 2]) {
    let reach = 1.5 * area.sqrt() + 1.0;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut found = 0;
    for p in &mesh.points {
        let d = [0, 1, 2].map(|i| p[i] - fp.c[i]);
        if dot(d, fp.n).abs() < 0.08 {
            let (u, v) = (dot(d, fp.e1), dot(d, fp.e2));
            if u.hypot(v) <= reach {
                lo = [lo[0].min(u), lo[1].min(v)];
                hi = [hi[0].max(u), hi[1].max(v)];
                found += 1;
            }
        }
    }
    if found < 3 {
        let half = 0.6 * area.sqrt();
        return ([-half, -half], [half, half]);
    }
    (lo, hi)
}

/// How far a backing-insert slab reaches past the mold block (h), from the plane `t` outside the
/// face.
pub(super) fn slab_height(fp: &FacePlane, t: f64, wmin: [f64; 3], wmax: [f64; 3]) -> f64 {
    let plane = fp.along(fp.c, t);
    let mut far = f64::NEG_INFINITY;
    for k in 0..8 {
        let corner = [0, 1, 2].map(|i| if k >> i & 1 == 0 { wmin[i] } else { wmax[i] });
        let rel = [0, 1, 2].map(|i| corner[i] - plane[i]);
        far = far.max(dot(rel, fp.n));
    }
    (far + 1.0).max(1.0)
}

/// The world box of a slab of height `h` from the plane `t` outside a flat face, over the footprint
/// `[u0, u1] x [v0, v1]`.
#[allow(clippy::too_many_arguments)]
pub(super) fn slab_bounds_span(fp: &FacePlane, u0: f64, u1: f64, v0: f64, v1: f64, t: f64, h: f64) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &(u, v, w) in &[(u0, v0, 0.0), (u1, v0, 0.0), (u1, v1, 0.0), (u0, v1, 0.0), (u0, v0, h), (u1, v0, h), (u1, v1, h), (u0, v1, h)] {
        let p = fp.along(fp.at(u, v), t + w);
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (lo, hi)
}

/// A slab of height `h` standing on the plane `t` outside a flat face: the tool that cuts a backing
/// insert whose inner surface is parallel to the face, either the monolithic block (reaching past
/// the mold block) or a face-depth plate of `h` mm. Gives the body and its world box. Axis-aligned
/// faces take one box; tilted faces a box turned to the normal.
#[allow(clippy::too_many_arguments)]
pub(super) fn oriented_slab_span(fp: &FacePlane, u0: f64, u1: f64, v0: f64, v1: f64, t: f64, h: f64) -> Result<(String, [f64; 3], [f64; 3]), PluginError> {
    let (lo, hi) = slab_bounds_span(fp, u0, u1, v0, v1, t, h);
    let plane = fp.along(fp.c, t);
    let slab = if fp.axis_aligned() {
        host::block(lo, hi, "Support slab")?
    } else {
        let body = host::block([u0, v0, 0.0], [u1, v1, h], "Support slab")?;
        // Right-handed rotation taking +X, +Y, +Z to e1, e2, n.
        let axis = unit(cross([0.0, 0.0, 1.0], fp.n)).unwrap_or([1.0, 0.0, 0.0]);
        let angle = fp.n[2].clamp(-1.0, 1.0).acos().to_degrees();
        run(
            "solid.move",
            json!({"bodies": [body], "axis": axis, "angle": format!("{angle:.9} deg"), "origin": [0.0, 0.0, 0.0], "translate": plane}),
        )?;
        body
    };
    Ok((slab, lo, hi))
}

pub(super) fn poly_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum::<f64>() / 2.0
}

/// Whether (u, v) lies inside a face outline: in its largest loop, and not in a hole loop.
pub(super) fn inside_outline(outline: &[Vec<(f64, f64)>], u: f64, v: f64) -> bool {
    fn in_loop(loop_: &[(f64, f64)], u: f64, v: f64) -> bool {
        let n = loop_.len();
        let mut inside = false;
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = loop_[i];
            let (xj, yj) = loop_[j];
            if (yi > v) != (yj > v) && u < (xj - xi) * (v - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    }
    let Some((outer, rest)) = outline.split_first() else { return true };
    in_loop(outer, u, v) && !rest.iter().any(|h| in_loop(h, u, v))
}

/// How far a mesh point may lie from a flat face's plane and still be on it.
pub(super) fn plane_tolerance(mesh: &Mesh) -> f64 {
    let (lo, hi) = mesh.bounds();
    let size = (0..3).map(|i| hi[i] - lo[i]).fold(0.0f64, f64::max).max(1.0);
    (2e-3 * size).max(0.02)
}

/// How far above a flat face's plane mesh may sit and still be taken as on the face when working
/// out what rises from it. Bounded (unlike `plane_tolerance`, which grows with the part size to
/// absorb its tessellation): a 1 mm boss on a 1 m face must still count as rising.
pub(super) fn raised_tolerance(mesh: &Mesh) -> f64 {
    plane_tolerance(mesh).min(0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_plane_is_orthonormal_and_right_handed_for_any_normal() {
        let face = json!({
            "centroid": [10.0, 5.0, 3.0],
            "plane_normal": [-0.31622776601683794, 0.0, -0.9486832980505139],
            "point": [10.0, 5.0, 3.0]
        });
        let fp = face_plane(&face, [0.0, 0.0, 0.0]).unwrap();
        for v in [fp.n, fp.e1, fp.e2] {
            assert!((dot(v, v) - 1.0).abs() < 1e-12);
        }
        assert!(dot(fp.n, fp.e1).abs() < 1e-12 && dot(fp.n, fp.e2).abs() < 1e-12 && dot(fp.e1, fp.e2).abs() < 1e-12);
        // e1 x e2 = n: the peg frame keeps its handedness.
        let c = cross(fp.e1, fp.e2);
        assert!((0..3).all(|i| (c[i] - fp.n[i]).abs() < 1e-12));
        assert!(!fp.axis_aligned());
        // A peg along the normal is perpendicular to the face's in-plane axes.
        let base = fp.along(fp.at(2.0, -1.0), 4.6);
        let tip = fp.along(fp.at(2.0, -1.0), 4.0 - 2.0);
        let peg = [0, 1, 2].map(|i| base[i] - tip[i]);
        assert!(dot(peg, fp.e1).abs() < 1e-12 && dot(peg, fp.e2).abs() < 1e-12);
        assert!((dot(peg, fp.n) - (0.6 + 2.0)).abs() < 1e-12);
    }

    #[test]
    fn a_face_plane_refuses_a_curved_face_and_accepts_an_axis_aligned_one() {
        assert!(face_plane(&json!({"plane_normal": null, "point": [0.0, 0.0, 0.0]}), [0.0; 3]).is_err());
        let fp = face_plane(&json!({"centroid": [1.0, 2.0, 3.0], "plane_normal": [0.0, 0.0, 1.0]}), [0.0; 3]).unwrap();
        assert!(fp.axis_aligned());
        assert_eq!((fp.e1, fp.e2, fp.n), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
    }
}
