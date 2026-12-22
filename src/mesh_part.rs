//! Parts that are mesh bodies (an STL, OBJ or 3MF inserted in the design). SolidCraft's booleans
//! need a solid, so the casting mold makes its *copy* of such a part into one (Convert Mesh);
//! the picked mesh stays as it is. A mesh that can't go through is refused before anything is
//! made, with the two commands that get it ready.

use crate::casting::Prepared;
use crate::craft::plugin::types::PluginError;
use crate::host::{self, MESH_LIMIT, run};
use crate::plan;
use serde_json::{Value, json};

/// The most corners SolidCraft's `model.mesh` gives a plugin (its documentation; [`MESH_LIMIT`]
/// is the same for triangles).
const POINT_LIMIT: u64 = 8192;

/// What a mesh over the limits should be reduced to. Our choice: about half the limit, so the
/// solid made from it is under the limit too (SolidCraft reads a converted solid back with 1-3%
/// more triangles than the mesh had, measured), and a run takes about 10 s.
const REDUCE_TO: u64 = 8000;

/// A picked part that is a mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshPart {
    pub part: String,
    pub triangles: u64,
    pub size: [f64; 3],
}

/// A measured body as a mesh part; `None` for a solid. Refuses a mesh this tool can't use.
fn read(body: &Value) -> Result<Option<MeshPart>, String> {
    if body["measured_by"] != "mesh" {
        return Ok(None);
    }
    let part = body["name"].as_str().unwrap_or_default().to_string();
    let (triangles, points) = (body["faces"].as_u64().unwrap_or(0), body["vertices"].as_u64().unwrap_or(0));
    if triangles > MESH_LIMIT || points > POINT_LIMIT {
        return Err(format!(
            "`{part}` is a mesh of {triangles} triangles and {points} corners, and this tool can read at most {MESH_LIMIT} and {POINT_LIMIT}. Two commands fix it: 1. Reduce Mesh (mesh.reduce) on `{part}` with a triangle count of {REDUCE_TO}, which makes a new body, `{part} Reduced`; 2. Convert Mesh (mesh.convert) on `{part} Reduced`, which makes it a solid. Then pick `{part} Reduced`; `{part}` stays as it is"
        ));
    }
    if body["closed"] != true {
        return Err(format!(
            "`{part}` is a mesh of {triangles} triangles that is not closed, so it has no inside to cast. Convert Mesh (mesh.convert) with Repair on fills its holes and makes it a solid (copy `{part}` first to keep the mesh): then pick the solid. A sheet with no thickness has to be thickened in a mesh editor instead"
        ));
    }
    let corner = |k: &str| host::triple(&body["bbox"][k]).ok_or_else(|| format!("`{part}` has no size"));
    let (min, max) = (corner("min")?, corner("max")?);
    Ok(Some(MeshPart { triangles, size: [0, 1, 2].map(|i| max[i] - min[i]), part }))
}

/// Which of the parts are meshes, refusing one that can't be molded.
pub fn find(parts: &[String]) -> Result<Vec<MeshPart>, PluginError> {
    let measured = run("inspect.measure", json!({"bodies": parts}))?;
    let mut found = Vec::new();
    for body in measured["bodies"].as_array().into_iter().flatten() {
        found.extend(read(body).map_err(PluginError::Unsupported)?);
    }
    Ok(found)
}

/// Whether a part is one of the meshes.
pub fn is_mesh(meshes: &[MeshPart], part: &str) -> bool {
    meshes.iter().any(|m| m.part == part)
}

/// Copies a mesh part and makes the copy a solid. `repair` turns inside-out sheets outward and
/// joins corners a hair apart; it moves nothing.
pub fn solid_copy(part: &str, name: &str) -> Result<String, PluginError> {
    let copy = host::copy(part, name)?;
    let reply = run("mesh.convert", json!({"body": copy, "repair": true}))?;
    host::created(&reply, "mesh.convert")
}

/// Cuts the cavities out of the mold: the solids' first, then the meshes' on their own. A mesh can
/// hold a closed shell inside another, which nothing measured before the cut shows: the mold inside
/// it comes loose as a body of its own, so that is refused (and the run undone). What a hollow
/// solid leaves loose is not the meshes' doing.
pub fn cut(mold: &str, prepared: &[Prepared], meshes: &[MeshPart]) -> Result<(), PluginError> {
    let (of_meshes, of_solids): (Vec<&Prepared>, Vec<&Prepared>) = prepared.iter().partition(|p| is_mesh(meshes, &p.part));
    let cavities = |parts: &[&Prepared]| parts.iter().map(|p| p.cavity.clone()).collect::<Vec<_>>();
    if !of_solids.is_empty() {
        run("solid.combine", json!({"target": mold, "tools": cavities(&of_solids), "operation": "cut"}))?;
    }
    if !of_meshes.is_empty() {
        let reply = run("solid.combine", json!({"target": mold, "tools": cavities(&of_meshes), "operation": "cut"}))?;
        if let Some(reason) = loose(&reply, meshes) {
            return Err(PluginError::Unsupported(reason));
        }
    }
    Ok(())
}

/// Why the meshes' cut is refused when it left loose pieces; `None` when it left none.
fn loose(reply: &Value, meshes: &[MeshPart]) -> Option<String> {
    if reply["created_bodies"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    let names: Vec<String> = meshes.iter().map(|m| format!("`{}`", m.part)).collect();
    let which = if names.len() == 1 { "the mesh" } else { "one of the meshes" };
    Some(format!(
        "{which} ({}) has a closed shell inside another (a hollow, or a piece hidden inside), which would leave a loose lump of mold in the cavity: delete the inner shell in a mesh editor, keep the outside one, and insert it again",
        names.join(", ")
    ))
}

/// The meshes as the reply gives them, and a note for each.
pub fn report(meshes: &[MeshPart]) -> (Vec<Value>, Vec<String>) {
    meshes
        .iter()
        .map(|m| {
            let size = m.size.map(plan::round);
            (
                json!({"part": m.part, "triangles": m.triangles, "size_mm": size}),
                format!(
                    "`{}` is a mesh ({} triangles, {} x {} x {} mm): the mold was cut with a copy made into a solid, and the mesh is unchanged",
                    m.part, m.triangles, size[0], size[1], size[2]
                ),
            )
        })
        .unzip()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A measured mesh body: a closed one of one shell has `triangles / 2 + 2` corners (Euler).
    fn measured(triangles: u64, points: u64, closed: bool) -> Value {
        json!({
            "name": "Figure", "measured_by": "mesh", "closed": closed, "faces": triangles, "vertices": points,
            "bbox": {"min": [-15.0, -14.0, 0.0], "max": [15.0, 14.0, 37.0]}
        })
    }

    #[test]
    fn a_solid_is_not_a_mesh_part() {
        assert_eq!(read(&json!({"name": "Block", "measured_by": "smlib", "faces": 20000, "closed": false})), Ok(None));
    }

    #[test]
    fn a_closed_mesh_gives_its_triangles_and_size() {
        let m = read(&measured(5000, 2502, true)).unwrap().unwrap();
        assert_eq!(m, MeshPart { part: "Figure".into(), triangles: 5000, size: [30.0, 28.0, 37.0] });
        let (reply, notes) = report(&[m]);
        assert_eq!(reply, vec![json!({"part": "Figure", "triangles": 5000, "size_mm": [30.0, 28.0, 37.0]})]);
        assert!(notes[0].contains("is a mesh (5000 triangles, 30 x 28 x 37 mm)"), "{}", notes[0]);
    }

    #[test]
    fn the_largest_closed_mesh_goes_through_and_the_next_does_not() {
        // 8192 corners on one closed shell: 2 x 8192 - 4 = 16380 triangles.
        assert!(read(&measured(16380, 8192, true)).unwrap().is_some());
        // One corner more is too many, though its 16382 triangles are not.
        let refused = read(&measured(16382, 8193, true)).unwrap_err();
        for words in ["16382 triangles", "mesh.reduce", "mesh.convert", "`Figure Reduced`"] {
            assert!(refused.contains(words), "{refused}");
        }
    }

    #[test]
    fn a_loose_piece_in_a_meshs_cavity_is_refused() {
        let mesh = read(&measured(5000, 2502, true)).unwrap().unwrap();
        let (whole, split) = (json!({"created_bodies": []}), json!({"created_bodies": ["Mold (1)"]}));
        assert_eq!(loose(&whole, std::slice::from_ref(&mesh)), None);
        assert!(loose(&split, std::slice::from_ref(&mesh)).unwrap().starts_with("the mesh (`Figure`) has a closed shell inside another"));
        // With several meshes the cut does not tell which.
        let other = MeshPart { part: "Other".into(), ..mesh.clone() };
        assert!(loose(&split, &[mesh, other]).unwrap().starts_with("one of the meshes (`Figure`, `Other`) has"));
    }

    #[test]
    fn an_open_mesh_is_refused_with_the_repair_that_closes_it() {
        let refused = read(&measured(799, 402, false)).unwrap_err();
        assert!(refused.contains("not closed") && refused.contains("Repair"), "{refused}");
    }
}
