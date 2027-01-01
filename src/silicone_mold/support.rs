//! The Silicone Mold's supported faces: what is known of each, the footprint of its backing insert,
//! making the stepped layer flat over it, the boxes placed against it, and the axes a face points
//! along.

use super::choices::{SupportFootprint, SupportStyle};
use super::options::Options;
use super::outlines::{face_outline, outline_prism};
use super::planes::{FacePlane, face_plane, plane_footprint, raised_tolerance, slab_bounds_span, slab_height};
use super::{Calls, layer_combine, maybe, sure};
use crate::craft::plugin::types::PluginError;
use crate::host;
use crate::invalid;
use crate::keepout;
use crate::mesh::Mesh;
use serde_json::Value;

/// A supported face's frame and footprint on the part. A flat face keeps its plane frame and its
/// true outline (the boundary loops of the face on the part mesh, in plane coordinates from the
/// face centroid); a curved face has no plane frame and is backed by a piece that follows it
/// (`surface.unstitch` + `surface.thicken`), with its own footprint `None`.
#[derive(Clone)]
pub(super) struct SupportGeom {
    pub(super) fp: Option<FacePlane>,
    pub(super) lo: [f64; 2],
    pub(super) hi: [f64; 2],
    /// The face's area, mm².
    pub(super) area: f64,
    /// Boundary loops of the flat face (outer first in size, holes after), counter-clockwise outer.
    pub(super) outline: Vec<Vec<(f64, f64)>>,
    /// Where the outline layer over the face is made flat (`flatten_footprint`); empty when it is
    /// not.
    pub(super) flatten: Vec<Vec<(f64, f64)>>,
}

impl SupportGeom {
    pub(super) fn is_flat(&self) -> bool {
        self.fp.is_some()
    }
}

pub(super) fn support_geoms(list: &[Value], support_idx: &[usize], mesh: &Mesh, centre: [f64; 3]) -> Result<Vec<SupportGeom>, PluginError> {
    support_idx
        .iter()
        .map(|&i| {
            let face = &list[i];
            let flat = face["surface_type"] == "plane" || face.get("plane_normal").is_some_and(|n| !n.is_null());
            if !flat {
                // A face that gives no area counts as a big one.
                let area = face["area"].as_f64().unwrap_or(f64::INFINITY);
                return Ok(SupportGeom { fp: None, lo: [0.0; 2], hi: [0.0; 2], area, outline: Vec::new(), flatten: Vec::new() });
            }
            let fp = face_plane(face, centre)?;
            let area = face["area"].as_f64().unwrap_or(1.0).max(1.0);
            let (lo, hi) = plane_footprint(mesh, &fp, area);
            let seed = host::triple(&face["point"]).or_else(|| host::triple(&face["centroid"])).unwrap_or(fp.c);
            let outline = face_outline(mesh, &fp, seed).unwrap_or_default();
            Ok(SupportGeom { fp: Some(fp), lo, hi, area, outline, flatten: Vec::new() })
        })
        .collect()
}

/// The outline a flat supported face's insert is cut to (or, without one, its silicone changes over):
/// the real face outline for the tight footprint, or its exact bounding rectangle in the face plane
/// for the plate footprint.
pub(super) fn support_insert_footprint(g: &SupportGeom, footprint: SupportFootprint) -> (Vec<Vec<(f64, f64)>>, [f64; 2], [f64; 2]) {
    if footprint == SupportFootprint::Plate && !g.outline.is_empty() {
        let mut u0 = f64::INFINITY;
        let mut u1 = f64::NEG_INFINITY;
        let mut v0 = f64::INFINITY;
        let mut v1 = f64::NEG_INFINITY;
        for &(u, v) in g.outline.iter().flatten() {
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        (vec![vec![(u0, v0), (u1, v0), (u1, v1), (u0, v1)]], [u0, v0], [u1, v1])
    } else {
        (g.outline.clone(), g.lo, g.hi)
    }
}

/// Host calls the backing insert's slab takes: the outline prism draws and extrudes every region
/// on its own and a line per loop (`4 * regions + loops`), and an empty footprint (no mesh
/// outline) is boxed directly by `oriented_slab_span` in one call, and one more to turn the box on
/// a tilted face.
pub(super) fn support_insert_prism_calls(g: &SupportGeom, footprint: SupportFootprint) -> usize {
    let (loops, _, _) = support_insert_footprint(g, footprint);
    if loops.is_empty() {
        return 1 + usize::from(g.fp.is_some_and(|fp| !fp.axis_aligned()));
    }
    4 * keepout::grouped(&loops).len() + loops.len()
}

/// Where the stacked-outline layer over a flat supported face is made flat: the insert's footprint
/// (on the rectangular plate, with a thin halo round it, so the pocket's clearance offset never
/// meets a stair step just outside the plate corner), less the silicone layer's reach round any of
/// the part that rises above the face: the layer there belongs to that boss or wall, not the face.
/// Without an insert it is always the face itself: a rectangle would trim the layer over geometry
/// that rises beside the face (`support_rectangles` adds the rest, and never trims).
/// A face with nothing left outside the keep-out is legitimately left as grown (no flattening);
/// one whose masked outline cannot be drawn cleanly, or takes more than is left of the run's `work`,
/// is refused with a reason and a fix.
pub(super) fn flatten_footprint(o: &Options, mesh: &Mesh, g: &SupportGeom, label: &str, work: &mut keepout::Work) -> Result<Vec<Vec<(f64, f64)>>, PluginError> {
    let Some(fp) = g.fp.as_ref() else { return Ok(Vec::new()) };
    if g.outline.is_empty() {
        return Ok(Vec::new());
    }
    let shape = if o.support_insert { o.support_footprint } else { SupportFootprint::Tight };
    let (mut footprint, lo, hi) = support_insert_footprint(g, shape);
    if shape == SupportFootprint::Plate {
        let m = o.door_gap + 0.2;
        footprint = vec![vec![(lo[0] - m, lo[1] - m), (hi[0] + m, lo[1] - m), (hi[0] + m, hi[1] + m), (lo[0] - m, hi[1] + m)]];
    }
    let raised = keepout::above(mesh, fp.c, fp.n, fp.e1, fp.e2, raised_tolerance(mesh));
    flatten_outline(label, keepout::mask(&footprint, &raised, o.silicone, work))
}

/// Turns a keep-out result into the outline to flatten: the masked loops, none when everything of
/// the footprint is protected (the layer stays as grown), or an actionable refusal when no clean
/// sketch outline could be made round the raised geometry.
fn flatten_outline(label: &str, masked: keepout::Mask) -> Result<Vec<Vec<(f64, f64)>>, PluginError> {
    match masked {
        keepout::Mask::Keep(loops) => Ok(loops),
        keepout::Mask::Protected => Ok(Vec::new()),
        keepout::Mask::Unbuildable => Err(invalid(
            "support_faces",
            format!(
                "the silicone layer over {label} cannot be flattened cleanly round the part geometry rising from it: its protected edge leaves a loop too narrow or touching itself. Use the exact offset layer, or pick a face whose raised features are spaced farther apart"
            ),
        )),
        keepout::Mask::TooDetailed => Err(invalid(
            "support_faces",
            format!(
                "the silicone layer over {label} cannot be flattened in one run: the part geometry rising from the face is too detailed. Set Silicone layer built by to Exact offset, leave the face out of Faces needing solid support, or take fine detail off the part there"
            ),
        )),
    }
}

/// Host calls flattening one flat supported face takes: a trim prism and a fill prism. Each prism
/// draws and extrudes every region on its own (a sketch create, finish, extrusion and history
/// clean-up per region, and a line per loop), runs its combine, and may need one join if that
/// combine splits `grown` into extra bodies (`merge_created`).
fn flatten_face_calls(g: &SupportGeom) -> Calls {
    if g.flatten.is_empty() {
        return sure(0);
    }
    let loops = g.flatten.len();
    let regions = keepout::grouped(&g.flatten).len().max(1);
    sure(2 * (4 * regions + loops + 1)) + maybe(2)
}

/// The host calls flattening every supported flat face of a run takes: the faces', and once for them
/// all the mold's re-cut by the part, which can need a join (`merge_created`).
pub(super) fn flatten_run_calls(support_geom: &[SupportGeom]) -> Calls {
    let faces = support_geom.iter().map(flatten_face_calls).fold(sure(0), |a, b| a + b);
    if faces.most > 0 { faces + sure(1) + maybe(1) } else { faces }
}

/// Whether an outline run flattens the layer over its picked flat supported faces: only when a
/// support offset changes the layer thickness or a backing insert is made, and only on the outline
/// method. A no-op `support_faces` pick (zero offset, no insert) leaves the grown layer alone and
/// never works out a flatten footprint (which can refuse an unbuildable mask).
pub(super) fn outline_flattens_support(o: &Options, support_idx: &[usize], by_offset: bool) -> bool {
    !by_offset && !support_idx.is_empty() && (o.support_offset.abs() > 0.05 || o.support_insert)
}

/// Flattens the stacked-outline layer over each flat supported face to the nominal support plane
/// `support_layer`: trims the staircase peaks beyond it and fills the valleys up to it, within the
/// face's `flatten_footprint`. The silicone then has the exact requested thickness over the face and
/// its front is one plane, so the backing insert is a clean prism touching the silicone over its
/// whole face instead of a stair-notched plate that the silicone appears to penetrate. Gives whether there was any
/// such face. A smooth layer has `before`, as [`layer_combine`] takes it: where SolidCraft refuses, the tools left.
pub(super) fn flatten_support_faces(o: &Options, support_geom: &[SupportGeom], wmin: [f64; 3], wmax: [f64; 3], grown: &str, before: Option<&[String]>) -> Result<Result<bool, Vec<String>>, PluginError> {
    let t = support_layer(o);
    let mut any = false;
    for (k, g) in support_geom.iter().enumerate() {
        let Some(fp) = g.fp.as_ref() else { continue };
        if g.flatten.is_empty() {
            continue;
        }
        let reach = slab_height(fp, t, wmin, wmax);
        let trim = outline_prism(fp, &g.flatten, t, reach, &format!("Support trim {}", k + 1))?;
        if !layer_combine(grown, &trim, "cut", before)? {
            return Ok(Err(trim));
        }
        let fill = outline_prism(fp, &g.flatten, 0.0, t, &format!("Support fill {}", k + 1))?;
        if !layer_combine(grown, &fill, "join", before)? {
            return Ok(Err(fill));
        }
        any = true;
    }
    Ok(Ok(any))
}

/// The world box of the backing insert over a supported face, for keeping automatic ports clear.
pub(super) fn support_slab_box(o: &Options, fp: &FacePlane, lo: [f64; 2], hi: [f64; 2], wmin: [f64; 3], wmax: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let t = support_layer(o);
    let h = if o.support_style == SupportStyle::Plate { o.support_depth } else { slab_height(fp, t, wmin, wmax) };
    slab_bounds_span(fp, lo[0], hi[0], lo[1], hi[1], t, h)
}

/// The world box of a placed (hand-directed) insert over a face, along world axis `axis` on
/// `sign`'s side.
#[allow(clippy::too_many_arguments)]
pub(super) fn placed_insert_box(mesh: &Mesh, face: &Value, centre: [f64; 3], axis: usize, sign: f64, thickness: f64, extent_uv: f64, door_gap: f64, wmin: [f64; 3], wmax: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    let (b, d2) = across(axis);
    let (flo, fhi) = footprint(mesh, face, centre, axis);
    let margin = extent_uv + door_gap;
    let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
    lo[b] = flo[0] - margin;
    hi[b] = fhi[0] + margin;
    lo[d2] = flo[1] - margin;
    hi[d2] = fhi[1] + margin;
    if sign > 0.0 {
        lo[axis] = c[axis] + thickness;
        hi[axis] = wmax[axis] + 1.0;
    } else {
        lo[axis] = wmin[axis] - 1.0;
        hi[axis] = c[axis] - thickness;
    }
    (lo, hi)
}

pub(super) fn support_layer(o: &Options) -> f64 {
    o.silicone + o.support_offset
}

/// The two world axes across `axis`.
pub(super) fn across(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

/// The world axis a direction mostly points along, and its sign.
pub(super) fn axis_of(n: [f64; 3]) -> (usize, f64) {
    let a = (0..3).max_by(|&x, &y| n[x].abs().total_cmp(&n[y].abs())).unwrap_or(2);
    (a, if n[a] < 0.0 { -1.0 } else { 1.0 })
}

/// The way a face of the part points: its plane's outward normal, else from the part's middle to
/// the face's.
pub(super) fn outward(face: &Value, centre: [f64; 3]) -> [f64; 3] {
    if let Some(n) = host::triple(&face["plane_normal"]) {
        return n;
    }
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    [0, 1, 2].map(|i| c[i] - centre[i])
}

/// The face's reach across `axis`: the mesh's points on its plane near its middle for a flat face,
/// else a square about its middle as big as its area. (low, high) in the two axes across.
fn footprint(mesh: &Mesh, face: &Value, centre: [f64; 3], axis: usize) -> ([f64; 2], [f64; 2]) {
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    let area = face["area"].as_f64().unwrap_or(1.0).max(1.0);
    let (b, d) = across(axis);
    let flat = host::triple(&face["plane_normal"]);
    let reach = 1.5 * area.sqrt() + 1.0;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut found = 0;
    if let Some(n) = flat {
        for p in &mesh.points {
            let off: f64 = (0..3).map(|i| (p[i] - c[i]) * n[i]).sum();
            if off.abs() < 0.08 && (p[b] - c[b]).hypot(p[d] - c[d]) <= reach {
                lo = [lo[0].min(p[b]), lo[1].min(p[d])];
                hi = [hi[0].max(p[b]), hi[1].max(p[d])];
                found += 1;
            }
        }
    }
    if found < 3 {
        let half = 0.6 * area.sqrt();
        return ([c[b] - half, c[d] - half], [c[b] + half, c[d] + half]);
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::super::planes::{plane_tolerance, poly_area};
    use super::*;
    use serde_json::json;

    #[test]
    fn a_direction_is_its_biggest_axis_and_sign() {
        assert_eq!(axis_of([0.1, -0.2, -0.9]), (2, -1.0));
        assert_eq!(axis_of([0.0, 1.0, 0.1]), (1, 1.0));
        assert_eq!(axis_of([-0.7, 0.2, 0.1]), (0, -1.0));
    }

    #[test]
    fn the_axes_across_an_axis_are_the_other_two() {
        assert_eq!(across(0), (1, 2));
        assert_eq!(across(2), (0, 1));
    }

    #[test]
    fn plate_footprint_is_the_bounding_rectangle_of_the_face_outline() {
        let outline = vec![vec![(-1.0, -2.0), (3.0, -2.0), (2.0, 4.0), (-1.0, 3.5)]];
        let g = SupportGeom { fp: None, lo: [-1.0, -2.0], hi: [3.0, 4.0], area: 24.0, outline: outline.clone(), flatten: Vec::new() };
        let (plate, lo, hi) = support_insert_footprint(&g, SupportFootprint::Plate);
        assert_eq!((lo, hi), ([-1.0, -2.0], [3.0, 4.0]));
        assert_eq!(plate, vec![vec![(-1.0, -2.0), (3.0, -2.0), (3.0, 4.0), (-1.0, 4.0)]]);
        let (tight, _, _) = support_insert_footprint(&g, SupportFootprint::Tight);
        assert_eq!(tight, outline);
    }

    #[test]
    fn the_insert_slab_budget_prices_every_outline_loop_and_region() {
        let fp = Some(FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] });
        let square = |u: f64, v: f64| vec![(u, v), (u + 1.0, v), (u + 1.0, v + 1.0), (u, v + 1.0)];
        let geom = |outline: Vec<Vec<(f64, f64)>>| SupportGeom { fp, lo: [0.0; 2], hi: [80.0, 5.0], area: 1.0, outline, flatten: Vec::new() };
        // One outer loop: sketch create, one line, finish, extrude and history clean-up.
        let single = geom(vec![square(0.0, 0.0)]);
        assert_eq!(support_insert_prism_calls(&single, SupportFootprint::Tight), 5);
        // Outer loop with one hole: one region, two lines.
        let ring = geom(vec![vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], vec![(3.0, 3.0), (3.0, 7.0), (7.0, 7.0), (7.0, 3.0)]]);
        assert_eq!(support_insert_prism_calls(&ring, SupportFootprint::Tight), 6);
        // Two disjoint outer loops: two regions, each with its own sketch/extrusion/history.
        let split = geom(vec![square(0.0, 0.0), square(5.0, 0.0)]);
        assert_eq!(support_insert_prism_calls(&split, SupportFootprint::Tight), 4 * 2 + 2);
        // A 12-pin face: outer plus 12 hole loops, one region: 4 + 13 calls (17, not 5).
        let pins: Vec<_> = (0..12)
            .map(|k| {
                let u = k as f64 * 5.0 + 1.0;
                vec![(u, 1.0), (u, 2.0), (u + 1.0, 2.0), (u + 1.0, 1.0)]
            })
            .collect();
        let mut studded = vec![vec![(0.0, 0.0), (80.0, 0.0), (80.0, 5.0), (0.0, 5.0)]];
        studded.extend(pins);
        let studded = geom(studded);
        assert_eq!((studded.outline.len(), keepout::grouped(&studded.outline).len()), (13, 1));
        assert_eq!(support_insert_prism_calls(&studded, SupportFootprint::Tight), 17);
        // The Plate footprint is always one bounding rectangle loop.
        assert_eq!(support_insert_prism_calls(&studded, SupportFootprint::Plate), 5);
        // No mesh outline: the slab is cut as one box.
        let empty = geom(Vec::new());
        assert_eq!(support_insert_prism_calls(&empty, SupportFootprint::Tight), 1);
        assert_eq!(support_insert_prism_calls(&empty, SupportFootprint::Plate), 1);
        // On a tilted face that box is turned to the face too.
        let (n, e1) = ([0.6, 0.0, 0.8], [0.8, 0.0, -0.6]);
        let tilted = SupportGeom { fp: Some(FacePlane { c: [0.0; 3], n, e1, e2: [0.0, 1.0, 0.0] }), ..empty };
        assert_eq!(support_insert_prism_calls(&tilted, SupportFootprint::Tight), 2);
    }

    /// All the work a run has for its keep-out masks.
    fn work() -> keepout::Work {
        keepout::Work::new(keepout::Work::PER_RUN)
    }

    #[test]
    fn flattening_keeps_off_a_boss_on_the_face_with_either_footprint() {
        // A 60 x 40 face at z = 10 with a 10 x 10 boss in its middle, the outline with its hole.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [60.0, 40.0, 10.0]),
            crate::mesh::tests::cuboid([25.0, 15.0, 10.0], [35.0, 25.0, 16.0]),
        ]);
        let fp = FacePlane { c: [30.0, 20.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let outline = vec![
            vec![(-30.0, -20.0), (30.0, -20.0), (30.0, 20.0), (-30.0, 20.0)],
            vec![(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)],
        ];
        let g = SupportGeom { fp: Some(fp), lo: [-30.0, -20.0], hi: [30.0, 20.0], area: 1.0, outline, flatten: Vec::new() };
        let mut o = Options::read(&json!({"silicone_wall": 4})).unwrap();
        for (footprint, outer) in [(SupportFootprint::Tight, 2400.0), (SupportFootprint::Plate, 61.0 * 41.0)] {
            o.support_footprint = footprint;
            let flat = flatten_footprint(&o, &mesh, &g, "supported face 1", &mut work()).unwrap();
            assert_eq!(flat.len(), 2);
            assert!((poly_area(&flat[0]) - outer).abs() < 1e-6, "{}", poly_area(&flat[0]));
            // The hole is the boss grown by the 4 mm layer (plus the margin and grid bound), not
            // just the boss.
            assert!((-335.0..-315.0).contains(&poly_area(&flat[1])), "{}", poly_area(&flat[1]));
            let face = SupportGeom { flatten: flat, ..g.clone() };
            assert_eq!(flatten_face_calls(&face).most, 16);
            assert_eq!(flatten_run_calls(&[face]).most, 18);
        }
        // With no boss the tight footprint is the face's own outline and the plate its rectangle.
        let plain = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [60.0, 40.0, 10.0]);
        o.support_footprint = SupportFootprint::Tight;
        assert_eq!(flatten_footprint(&o, &plain, &g, "supported face 1", &mut work()).unwrap(), g.outline);
        o.support_footprint = SupportFootprint::Plate;
        let flat = flatten_footprint(&o, &plain, &g, "supported face 1", &mut work()).unwrap();
        assert_eq!(flat, vec![vec![(-30.5, -20.5), (30.5, -20.5), (30.5, 20.5), (-30.5, 20.5)]]);
    }

    #[test]
    fn a_low_boss_on_a_large_face_still_stays_out_of_the_flattened_area() {
        // A 1000 mm face: the face outline tolerance is about 2 mm, which would hide a 1 mm boss
        // from the keep-out; the raised tolerance is bounded so the boss still protects its cap.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [1000.0, 1000.0, 10.0]),
            crate::mesh::tests::cuboid([400.0, 400.0, 10.0], [420.0, 420.0, 11.0]),
        ]);
        let fp = FacePlane { c: [500.0, 500.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let outline = vec![
            vec![(-500.0, -500.0), (500.0, -500.0), (500.0, 500.0), (-500.0, 500.0)],
            vec![(-100.0, -100.0), (-100.0, -80.0), (-80.0, -80.0), (-80.0, -100.0)],
        ];
        let g = SupportGeom { fp: Some(fp), lo: [-500.0, -500.0], hi: [500.0, 500.0], area: 1.0, outline, flatten: Vec::new() };
        assert!(plane_tolerance(&mesh) > 1.9, "{}", plane_tolerance(&mesh));
        assert!(raised_tolerance(&mesh) <= 0.05 + 1e-12, "{}", raised_tolerance(&mesh));
        let mut o = Options::read(&json!({"silicone_wall": 4})).unwrap();
        for (footprint, outer) in [(SupportFootprint::Tight, 1e6), (SupportFootprint::Plate, 1001.0 * 1001.0)] {
            o.support_footprint = footprint;
            let flat = flatten_footprint(&o, &mesh, &g, "supported face 1", &mut work()).unwrap();
            assert_eq!(flat.len(), 2, "{footprint:?}");
            assert!((poly_area(&flat[0]) - outer).abs() < 1e-3, "{}", poly_area(&flat[0]));
            let hole = &flat[1];
            assert!(poly_area(hole) < -700.0, "{}", poly_area(hole));
            let (mut u0, mut u1, mut v0, mut v1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            for &(u, v) in hole {
                (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
            }
            assert!((-107.0..=-104.0).contains(&u0) && (-76.0..=-73.0).contains(&u1), "u {u0}..{u1}");
            assert!((-107.0..=-104.0).contains(&v0) && (-76.0..=-73.0).contains(&v1), "v {v0}..{v1}");
        }
    }

    #[test]
    fn a_protected_face_is_skipped_and_an_unbuildable_mask_is_refused_with_a_fix() {
        assert!(flatten_outline("supported face 1", keepout::Mask::Protected).unwrap().is_empty());
        let refused = flatten_outline("supported face 2", keepout::Mask::Unbuildable).unwrap_err();
        let msg = format!("{refused:?}");
        assert!(msg.contains("supported face 2"), "{msg}");
        assert!(msg.contains("cannot be flattened cleanly") && msg.contains("exact offset"), "{msg}");
    }

    #[test]
    fn a_face_too_detailed_to_flatten_is_refused_in_the_dialogs_words() {
        let msg = format!("{:?}", flatten_outline("supported face 2", keepout::Mask::TooDetailed).unwrap_err());
        assert!(msg.contains("over supported face 2 cannot be flattened in one run") && msg.contains("too detailed"), "{msg}");
        let manifest = include_str!("../../plugin.json");
        for name in ["Silicone layer built by", "Exact offset", "Faces needing solid support"] {
            assert!(msg.contains(name) && manifest.contains(&format!("\"{name}\"")), "{name}: {msg}");
        }
    }

    #[test]
    fn a_no_op_support_pick_on_outline_does_not_work_out_flattening() {
        let no_op = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_insert": false})).unwrap();
        assert!(!outline_flattens_support(&no_op, &[0], false));
        assert!(!outline_flattens_support(&no_op, &[], false));
        let insert = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline"})).unwrap();
        assert!(outline_flattens_support(&insert, &[0], false));
        let thicker = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_offset": 2, "support_insert": false})).unwrap();
        assert!(outline_flattens_support(&thicker, &[0], false));
        let thinner = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_offset": -1, "support_insert": false})).unwrap();
        assert!(outline_flattens_support(&thinner, &[0], false));
        // Offsets within the 0.05 mm dead band count as no thickness change.
        let tiny = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_offset": 0.04, "support_insert": false})).unwrap();
        assert!(!outline_flattens_support(&tiny, &[0], false));
        // The exact-offset method never flattens the stacked outline.
        assert!(!outline_flattens_support(&insert, &[0], true));
        assert!(!outline_flattens_support(&thicker, &[0], true));
    }

    #[test]
    fn the_flatten_budget_counts_each_face_and_the_shared_recut_once() {
        let one = |flatten: Vec<Vec<(f64, f64)>>, fp: Option<FacePlane>| SupportGeom { fp, lo: [0.0; 2], hi: [1.0; 2], area: 1.0, outline: Vec::new(), flatten };
        let fp = Some(FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] });
        let square = |u: f64, v: f64| vec![(u, v), (u + 1.0, v), (u + 1.0, v + 1.0), (u, v + 1.0)];
        // Nothing to flatten: no calls at all.
        assert_eq!(flatten_face_calls(&one(Vec::new(), fp)), sure(0));
        assert_eq!(flatten_run_calls(&[one(Vec::new(), fp)]), sure(0));
        // One loop, one body: two prisms with a join each (14), plus the shared re-cut and its
        // join (2).
        let simple = one(vec![square(0.0, 0.0)], fp);
        assert_eq!(flatten_face_calls(&simple), Calls { least: 12, most: 14 });
        assert_eq!(flatten_run_calls(&[simple.clone(), simple]).most, 14 + 14 + 2);
        // Two regions (disjoint outer loops): each region has its own sketch and extrusion, so a
        // prism is 4 + 2 lines + 4 = 10, with combine and join 12: two prisms 24, plus 2 shared.
        let split = one(vec![square(0.0, 0.0), square(5.0, 0.0)], fp);
        assert_eq!((keepout::regions(&split.flatten), flatten_face_calls(&split).most), (2, 24));
        assert_eq!(flatten_run_calls(&[split]).most, 26);
        // Many protected pins are kept as loops for the preflight to price, not silently skipped:
        // outer loop plus 12 holes is one region, 13 loops, 38 calls for the face and 2 shared.
        let pins: Vec<_> = (0..12)
            .map(|k| {
                let u = k as f64 * 5.0 + 1.0;
                vec![(u, 1.0), (u, 2.0), (u + 1.0, 2.0), (u + 1.0, 1.0)]
            })
            .collect();
        let mut studded = vec![vec![(0.0, 0.0), (80.0, 0.0), (80.0, 5.0), (0.0, 5.0)]];
        studded.extend(pins);
        let studded = one(studded, fp);
        assert_eq!((studded.flatten.len(), keepout::regions(&studded.flatten), flatten_face_calls(&studded).most), (13, 1, 38));
        assert_eq!(flatten_run_calls(&[studded]).most, 40);
    }
}
