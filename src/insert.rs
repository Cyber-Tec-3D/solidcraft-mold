//! Insert molding (#24): plastic molded round a metal part laid in the mold by hand. Overmolding is
//! the same with a plastic part molded before (the first shot, the substrate) as the insert: a
//! second plastic molded onto it, a soft grip on a handle, say.
//!
//! The part and the insert are joined into one working body, and the mold is made round that, so
//! the parting, the undercuts and the side actions all see the insert. The mold then closes on the
//! insert's bare faces, and a hole through it (a nut's thread) is filled by the mold.
//!
//! No shrink allowance is applied: growing the cavity would grow the steel that fills the insert's
//! holes, and plastic molded onto metal cannot shrink freely there anyway (the reply says so).
//!
//! Checks, with their sources from the issue:
//! - an insert closed inside the plastic has nothing holding it, and can float in the mold and
//!   damage it (DuPont, General Design Principles, Module I, p. 17): refused;
//! - an insert that does not touch the part: refused;
//! - a thin space between the insert and the plastic along the opening, which the search for undercuts
//!   leaves out: a note, as the mold fills it with a thin edge that can lock under the plastic or the insert.
//!   No refusal: an insert loose in its place has one, but so has a right one with a chamfer, a round or facets;
//! - for a round insert only (no source gives limits for other shapes): a boss round it at least
//!   1.5 times its diameter, and plastic under it at least a sixth of its diameter (the same,
//!   p. 18).
//!
//! Overmolding keeps the geometry and the checks that hold for any insert (held by the mold, and
//! touching the part); the round insert's limits and the metal's notes are left out, and its notes
//! say what is the user's to settle: which plastics bond (no pairs are named, as with printing
//! materials, #43) and where the mold seals on the substrate.

use crate::casting::Prepared;
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::injection;
use crate::invalid;
use crate::mesh::Columns;
use crate::plan::{self, Bounds, Frame, Grid};
use crate::survey::{self, Survey};
use serde_json::{Value, json};

/// The insert as the mold sees it, and what the reply says about it.
pub struct Insert {
    pub name: String,
    pub notes: Vec<String>,
    pub report: Value,
}

/// Host calls [`molded_with`] makes.
pub const CALLS: usize = 9;

/// A round insert's outline fills at least this share of its circle (a nut's hexagon fills 83 %)...
const ROUND: f64 = 0.86;
/// ...and at most this: a square as wide fills 127 % of it (#24), a circle drawn in facets about 100 %.
const ROUND_MOST: f64 = 1.06;

/// Thinner than this is what the meshes make of two faces that touch, mm.
const TOUCHING: f64 = 0.01;

/// The spaces wider than `least` that the search for undercuts meets over the insert: `part` is the grid that
/// it looks in, over the whole part, and `runs` the material at a place. Each with the column of `grid` (the
/// insert's) that it is in.
fn seen_spaces(part: &Grid, grid: &Grid, runs: impl Fn(f64, f64) -> Vec<(f64, f64)>, least: f64) -> Vec<(usize, (f64, f64))> {
    let cell = |x: f64, axis: usize| {
        let i = ((x - grid.bounds.min[axis]) / grid.bounds.size(axis) * grid.n as f64).floor();
        (0.0..grid.n as f64).contains(&i).then_some(i as usize)
    };
    (0..part.columns())
        .filter_map(|c| {
            let (u, v) = part.column(c);
            Some((cell(u, 0)? * grid.n + cell(v, 1)?, runs(u, v)))
        })
        .flat_map(|(c, r)| r.windows(2).map(|w| (c, (w[0].1, w[1].0))).filter(|(_, g)| g.1 - g.0 > least).collect::<Vec<_>>())
        .collect()
}

/// The widest space along the opening between the insert and the plastic that the search for undercuts does
/// not see: its width, the column of `grid` it is in and its middle height. `joined` and `insert` are the runs
/// of material in the same columns, of the part with the insert and of the insert alone, from meshes that
/// follow a face within `near` of each other. A space that is in `seen` ([`seen_spaces`]) somewhere is left
/// out whole, its thin rim too: [`Survey::undercuts`] tells of that one.
fn thin_space(grid: &Grid, joined: &[Vec<(f64, f64)>], insert: &[Vec<(f64, f64)>], near: f64, seen: &[(usize, (f64, f64))]) -> Option<(f64, usize, f64)> {
    let at = |a: f64, b: f64| (a - b).abs() <= near;
    let same = |x: (f64, f64), g: (f64, f64)| x.0 <= g.1 + near && g.0 <= x.1 + near;
    // Insert under it or over it, but no slot of the insert's own. (A sheet thinner than `near` seems to be on
    // both sides of the space over it.)
    let beside = |own: &[(f64, f64)], g: (f64, f64)| {
        own.iter().any(|r| at(r.1, g.0) || at(r.0, g.1)) && !own.windows(2).any(|w| at(w[0].1, g.0) && at(w[1].0, g.1))
    };
    let mut left: Vec<Vec<(f64, f64)>> = joined
        .iter()
        .zip(insert)
        .map(|(all, own)| {
            all.windows(2)
                .map(|w| (w[0].1, w[1].0))
                .filter(|&g| g.1 - g.0 > TOUCHING && beside(own, g))
                .collect()
        })
        .collect();
    let mut found: Option<(f64, usize, f64)> = None;
    for c in 0..left.len() {
        while let Some(first) = left[c].pop() {
            // All of the space this one is in, from neighbour to neighbour.
            let mut widest = (0.0, c, 0.0);
            let mut told = false;
            let mut todo = vec![(c, first)];
            while let Some((k, g)) = todo.pop() {
                told |= seen.iter().any(|s| s.0 == k && same(s.1, g));
                if g.1 - g.0 > widest.0 {
                    widest = (g.1 - g.0, k, (g.0 + g.1) / 2.0);
                }
                for n in grid.neighbours(k) {
                    left[n].retain(|&x| {
                        let joins = same(x, g);
                        if joins {
                            todo.push((n, x));
                        }
                        !joins
                    });
                }
            }
            if !told && found.is_none_or(|f| widest.0 > f.0) {
                found = Some(widest);
            }
        }
    }
    found
}

/// What the reply says about a [`thin_space`] this wide, the widest at `at` in the design.
fn space_note(part: &str, insert: &str, wide: f64, at: [f64; 3]) -> String {
    let [x, y, z] = at.map(plan::round);
    format!(
        "there is about {} mm of space between `{insert}` and `{part}` in the direction the mold opens, widest near x {x}, y {y}, z {z} mm: look there before you cut the mold, because it fills that space with a thin edge that can lock under the plastic or the insert (if the two should touch there, draw the insert to its measured size, fill its place in the part with plastic if that is bigger, and then cut the part with the insert)",
        plan::round(wide)
    )
}

/// The part and the insert joined, ready to mold like a part: its cavity and mesh, with the
/// volume of the plastic alone.
pub fn molded_with(part: &str, insert: &str, f: Frame, shrink: f64, overmold: bool) -> Result<(Prepared, Insert), PluginError> {
    if part == insert {
        return Err(invalid(
            "insert",
            if overmold { "pick the first shot (the substrate) here, and the plastic molded over it as the part" } else { "pick the metal insert here, and the plastic part as the part" },
        ));
    }
    let mi = host::measured(insert).map_err(|_| invalid("insert", format!("there is no body `{insert}`")))?;
    let (imin, imax, ivol) = host::solid_box_of(insert, &mi).map_err(|_| invalid("insert", format!("`{insert}` is not a closed solid: the insert must be one")))?;
    let mp = host::measured(part)?;
    host::solid_box_of(part, &mp)?;

    // The working body: the part and a copy of the insert, joined. It becomes the cavity.
    let joined = host::copy(part, "Mold cavity")?;
    let copy = host::copy(insert, "Insert copy")?;
    run("solid.combine", json!({"target": joined, "tools": [copy], "operation": "join"}))?;
    let mu = host::measured(&joined)?;
    let shells = mu["kernel"]["shells"].as_u64().unwrap_or(1);
    let area = |m: &Value| m["area_mm2"].as_f64().unwrap_or(0.0);
    if shells > 1 {
        // Apart, the two keep all their faces; touching, the faces they share are gone, and the
        // second shell is a space the two close in between them (#80).
        if area(&mu) < (area(&mp) + area(&mi)) * (1.0 - 1e-6) - 0.01 {
            return Err(invalid(
                "insert",
                format!(
                    "`{part}` and `{insert}` close in an empty space between them (a hole in one that the other covers, drawn empty), which the mold cannot reach to fill or hold: fill that hole in the drawing, or leave it open to the outside"
                ),
            ));
        }
        return Err(invalid("insert", format!("`{insert}` does not touch `{part}`: place the insert where the plastic goes round it")));
    }
    // Shared faces count in neither body's outside: what is left of the insert's own area there
    // is its bare metal, where the mold closes on it.
    let bare = ((area(&mu) - area(&mp) + area(&mi)) / 2.0).max(0.0);
    if bare < 0.01 * area(&mi) {
        return Err(invalid(
            "insert",
            format!("`{insert}` is closed inside the plastic, so nothing holds it in the mold, and it can float and damage it (DuPont, General Design Principles, p. 17): leave some of it bare where the mold can close on it"),
        ));
    }
    let (min, max, uvol) = host::solid_box_of(&joined, &mu)?;
    // The insert in the part's solid plastic, with no pocket drawn for it: the joined body is
    // smaller than the two apart. Drawn so, the plastic would have to be where the metal is (#24).
    let pvol = mp["volume_mm3"].as_f64().unwrap_or(0.0);
    let overlap = pvol + ivol - uvol;
    if overlap > 1e-3 * ivol + 0.01 {
        return Err(invalid(
            "insert",
            format!(
                "`{insert}` lies inside `{part}`'s solid plastic ({} mm³ of it): draw the part with a pocket where the insert goes, so the plastic stops at its faces",
                plan::round(overlap)
            ),
        ));
    }
    let mesh = host::part_mesh(&joined, min, max)?;

    // Round: an outline across the opening that fills its circle, as wide one way as the other.
    let li = [f.local(imin), f.local(imax)];
    let (du, dv) = (li[1][0] - li[0][0], li[1][1] - li[0][1]);
    let d = du.max(dv);
    let imesh = host::part_mesh(insert, imin, imax)?;
    let ib = Bounds { min: li[0], max: li[1] };
    let fine = 48;
    let isurvey = Survey::new(&imesh.local(f), ib, fine);
    let lu = [f.local(min), f.local(max)];
    // The two meshes follow a curved face each in their own way.
    let near: f64 = host::details().iter().rev().take(2).map(|(_, d)| d.tolerance).sum();
    let local = mesh.local(f);
    let columns = Columns::new(&local);
    let whole = Grid { n: injection::GRID, bounds: Bounds { min: lu[0], max: lu[1] } };
    let seen = seen_spaces(&whole, &isurvey.grid, |u, v| columns.runs(u, v), survey::sliver(lu[1][2] - lu[0][2]));
    let space = thin_space(&isurvey.grid, &Survey::new(&local, ib, fine).runs, &isurvey.runs, near, &seen);
    // Each row of cells from its first to its last with metal: holes inside (a hex for a bit) are
    // part of the outline, notches round the edge are not.
    let cells: usize = (0..fine)
        .filter_map(|i| {
            let row: Vec<usize> = (0..fine).filter(|&j| !isurvey.runs[i * fine + j].is_empty()).collect();
            Some(row.last()? - row.first()? + 1)
        })
        .sum();
    let cells = cells as f64;
    let fill = cells * (du / fine as f64) * (dv / fine as f64) / (std::f64::consts::PI * d * d / 4.0);
    let round = !overmold && (du - dv).abs() <= 0.02 * d && (ROUND..=ROUND_MOST).contains(&fill);

    // The insert's middle, and the part beyond its two ends there: plastic under it, or bare.
    let mid = [0, 1, 2].map(|i| (imin[i] + imax[i]) / 2.0);
    let lm = f.local(mid);
    let ends = [li[0][2] - 0.05, li[1][2] + 0.05].map(|w| f.world(lm[0], lm[1], w));
    let r = run("inspect.classify_points", json!({"body": joined, "points": ends}))?;
    let covered: Vec<bool> = (0..2).map(|k| r["results"][k]["class"] == "inside").collect();

    let mut notes = Vec::new();
    if let Some((wide, column, height)) = space {
        let (u, v) = isurvey.grid.column(column);
        notes.push(space_note(part, insert, wide, f.world(u, v, height)));
    }
    let round_checks = if round {
        // The boss: the plastic's reach round the insert's middle, the narrowest way across.
        let boss = 2.0 * [lm[0] - lu[0][0], lu[1][0] - lm[0], lm[1] - lu[0][1], lu[1][1] - lm[1]].into_iter().fold(f64::INFINITY, f64::min);
        if boss < 1.5 * d * 0.99 {
            notes.push(format!(
                "the plastic round the round insert is {} mm across, less than 1.5 times its {} mm diameter ({} mm), so it may crack round it: make the boss bigger (DuPont, General Design Principles, p. 18)",
                plan::round(boss),
                plan::round(d),
                plan::round(1.5 * d)
            ));
        }
        let under: Vec<f64> = (0..2)
            .filter(|&k| covered[k])
            .map(|k| if k == 0 { li[0][2] - lu[0][2] } else { lu[1][2] - li[1][2] })
            .collect();
        for t in &under {
            if *t < d / 6.0 * 0.99 {
                notes.push(format!(
                    "the plastic under the round insert is {} mm thick, less than a sixth of its {} mm diameter ({} mm) (DuPont, General Design Principles, p. 18)",
                    plan::round(*t),
                    plan::round(d),
                    plan::round(d / 6.0)
                ));
            }
        }
        json!({"boss_mm": plan::round(boss), "boss_least_mm": plan::round(1.5 * d), "under_mm": under.iter().map(|t| plan::round(*t)).collect::<Vec<_>>(), "under_least_mm": plan::round(d / 6.0)})
    } else {
        Value::Null
    };

    // No shrink allowance with an insert: growing the cavity would grow the steel that fills the
    // insert's holes too, so the insert would no longer go on it, and the plastic cannot shrink
    // freely where it is molded onto the metal anyway. A substrate has shrunk already, as molded.
    let plastic = uvol - ivol;
    let free = (lu[1][0] - lu[0][0]).max(lu[1][1] - lu[0][1]);
    if overmold {
        if shrink > 0.0 {
            notes.push(format!(
                "overmolding: the {shrink}% shrink allowance is not applied, so the mold closes on `{insert}` as drawn; draw it to its size as molded, and where the second plastic is free to shrink, the part comes out up to {} mm smaller across",
                plan::round(free * shrink / 100.0)
            ));
        }
        notes.push(format!(
            "overmolding parts flat (at the widest section unless another flat parting is chosen); `{insert}` is the first shot, molded before: make its own mold with Injection Mold on it alone"
        ));
        notes.push(format!(
            "the mold seals on `{insert}`'s bare faces round the second plastic's edge: where that plastic must stop, give the substrate a clear edge to close on (a step or a groove), so it does not run on over a flat face"
        ));
        notes.push(
            "the two plastics must bond to each other, or the second must lock on through holes or round edges of the first: which plastics bond, and how hot the first may get, is for their makers' data sheets to say; lay the first shot in clean and dry, with the press open and its guard's rules followed".into(),
        );
    } else {
        if shrink > 0.0 {
            notes.push(format!(
                "insert molding: the {shrink}% shrink allowance is not applied, so the mold closes on `{insert}` and fills its holes exactly as drawn; where the plastic is free to shrink, the part comes out up to {} mm smaller across",
                plan::round(free * shrink / 100.0)
            ));
        }
        notes.push(format!(
            "insert molding parts flat (at the widest section unless another flat parting is chosen); draw `{insert}` to its measured size, and machine the pins that fill its holes to a sliding fit"
        ));
        notes.push(format!(
            "lay `{insert}` in only with the press open and its guard's rules followed; it must be clean and free of oil, of brass, stainless or plated steel (raw steel can rust) (DSM, Designing for Performance and Value, p. 25); the plastic shrinks round it and stays under stress, which can crack it later, acetal more than nylon (DuPont, p. 17)"
        ));
    }
    let report = json!({
        "body": insert,
        "material": if overmold { "plastic" } else { "metal" },
        "volume_cm3": plan::round(ivol / 1000.0),
        "bare_area_mm2": plan::round(bare),
        "round": round,
        "diameter_mm": if round { json!(plan::round(d)) } else { Value::Null },
        "round_checks": round_checks,
        "thin_space_mm": space.map(|s| plan::round(s.0)),
        "ends_bare": covered.iter().map(|c| !c).collect::<Vec<_>>(),
    });
    let prepared = Prepared { part: part.to_string(), cavity: joined, mesh, min, max, volume: plastic };
    Ok((prepared, Insert { name: insert.to_string(), notes, report }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runs of the part with the insert, and those of the insert alone, in one column.
    type Both = (Vec<(f64, f64)>, Vec<(f64, f64)>);

    /// The width of the thin space in a square of 8 x 8 columns, 1 mm apart, with meshes this near each
    /// other and a part this high.
    fn space_with(near: f64, height: f64, column: impl Fn(f64) -> Both) -> Option<f64> {
        let grid = Grid { n: 8, bounds: Bounds { min: [0.0; 3], max: [8.0, 8.0, height] } };
        let (joined, insert): (Vec<_>, Vec<_>) = (0..grid.columns()).map(|c| column(grid.column(c).0)).unzip();
        let seen = seen_spaces(&grid, &grid, |u, _| column(u).0, survey::sliver(height));
        thin_space(&grid, &joined, &insert, near, &seen).map(|s| s.0)
    }

    fn space(column: impl Fn(f64) -> Both) -> Option<f64> {
        space_with(0.1, 6.0, column)
    }

    fn is(found: Option<f64>, wide: f64) {
        assert!(found.is_some_and(|x| (x - wide).abs() < 1e-9), "{found:?}, not {wide}");
    }

    #[test]
    fn a_loose_insert_has_a_thin_space() {
        // A disc 2.8 mm thick in a place 3 mm high, with plastic over and under it; and lying on the lower side.
        is(space(|_| (vec![(-3.0, -1.5), (-1.4, 1.4), (1.5, 3.0)], vec![(-1.4, 1.4)])), 0.1);
        is(space(|_| (vec![(-3.0, 1.3), (1.5, 3.0)], vec![(-1.5, 1.3)])), 0.2);
    }

    #[test]
    fn touching_or_bare_there_is_no_space() {
        assert_eq!(space(|_| (vec![(-3.0, 3.0)], vec![(-1.4, 1.4)])), None);
        assert_eq!(space(|_| (vec![(-1.4, 1.4)], vec![(-1.4, 1.4)])), None);
        // Two faces that touch, as the meshes can show them.
        assert_eq!(space(|_| (vec![(-1.4, 1.4), (1.405, 3.0)], vec![(-1.4, 1.4)])), None);
    }

    #[test]
    fn the_thin_rim_of_a_wide_space_is_left_to_the_undercuts() {
        // Over the insert the space widens from 0.1 mm, as beside a round handle on a flat pad.
        let wedge = |to: f64, u: f64| (vec![(0.0, 1.0), (1.1 + (to - 0.1) * (u - 0.5) / 7.0, 6.0)], vec![(0.0, 1.0)]);
        assert_eq!(space(|u| wedge(3.0, u)), None);
        // One that stays thin to its end, as under a chamfer, is told.
        is(space(|u| wedge(0.2, u)), 0.2);
        // So is a thin space that the insert's touching face parts from a wide one.
        is(space(|u| if u < 3.0 { wedge(0.1, u) } else if u < 5.0 { (vec![(0.0, 6.0)], vec![(0.0, 1.0)]) } else { wedge(3.0, u) }), 0.1);
    }

    #[test]
    fn a_tall_part_has_no_width_that_neither_search_sees() {
        let over = |wide: f64| move |_: f64| (vec![(0.0, 20.0), (20.0 + wide, 60.0)], vec![(0.0, 20.0)]);
        // From 1 % of the height on it counts as an undercut: 0.6 mm in 60, and 0.3 in a low part.
        is(space_with(0.1, 60.0, over(0.4)), 0.4);
        assert_eq!(space_with(0.1, 60.0, over(0.61)), None);
        assert_eq!(space_with(0.1, 6.0, over(0.4)), None);
    }

    #[test]
    fn coarse_meshes_are_matched_within_their_own_fineness() {
        // The insert's own mesh stands 0.2 mm lower there than the joined one.
        let loose = |_: f64| (vec![(0.0, 3.0), (3.15, 6.0)], vec![(0.0, 2.8)]);
        assert_eq!(space_with(0.1, 6.0, loose), None);
        is(space_with(0.24, 6.0, loose), 0.15);
        // A slot of the insert's own, which the two meshes draw a little apart, is not its fit.
        let slot = |_: f64| (vec![(0.0, 3.0), (3.25, 6.0)], vec![(0.0, 2.98), (3.1, 6.0)]);
        assert_eq!(space_with(0.24, 6.0, slot), None);
    }

    #[test]
    fn a_sheet_thinner_than_the_meshes_are_fine_keeps_its_note() {
        // A 0.5 mm plate with 0.1 mm over it, or under it, in a big part with many faces.
        is(space_with(0.7, 6.0, |_| (vec![(-3.0, 0.5), (0.6, 3.0)], vec![(0.0, 0.5)])), 0.1);
        is(space_with(0.7, 6.0, |_| (vec![(-3.0, -0.1), (0.0, 3.0)], vec![(0.0, 0.5)])), 0.1);
        assert_eq!(space_with(0.7, 6.0, |_| (vec![(-3.0, 3.0)], vec![(0.0, 0.5)])), None);
    }

    /// The width told for a disc 10 mm across round (`middle`, `middle`), with 0.1 mm of space over it, in a
    /// part of 100 x 100 x 6 mm. The disc's edge falls away at 45° over its last `rim` mm.
    fn disc_in_a_large_part(middle: f64, rim: f64) -> Option<f64> {
        let part = Grid { n: injection::GRID, bounds: Bounds { min: [0.0; 3], max: [100.0, 100.0, 6.0] } };
        let grid = Grid { n: 48, bounds: Bounds { min: [middle - 5.0, middle - 5.0, 0.0], max: [middle + 5.0, middle + 5.0, 3.0] } };
        let column = |u: f64, v: f64| -> Both {
            let r = (u - middle).hypot(v - middle);
            if r > 5.0 {
                return (vec![(-3.0, 6.0)], vec![]);
            }
            let top = 3.0 - (r - (5.0 - rim)).max(0.0);
            (vec![(-3.0, top), (3.1, 6.0)], vec![(-1.0, top)])
        };
        let (joined, insert): (Vec<_>, Vec<_>) = (0..grid.columns()).map(|c| grid.column(c)).map(|(u, v)| column(u, v)).unzip();
        let seen = seen_spaces(&part, &grid, |u, v| column(u, v).0, survey::sliver(6.0));
        thin_space(&grid, &joined, &insert, 0.1, &seen).map(|s| s.0)
    }

    #[test]
    fn a_wide_rim_that_the_undercuts_miss_is_told() {
        // The part's columns are 3.125 mm apart. Round 51 none stands in the rim of 0.5 mm, wide as it is
        // there; round 50 some do (4.94 mm out), and the search for undercuts tells of it.
        let missed = disc_in_a_large_part(51.0, 0.5);
        assert!(missed.is_some_and(|w| (0.5..=0.6).contains(&w)), "{missed:?}");
        assert_eq!(disc_in_a_large_part(50.0, 0.5), None);
        // Round 51 too, some stand in a rim of 3 mm.
        assert_eq!(disc_in_a_large_part(51.0, 3.0), None);
    }

    #[test]
    fn a_slot_in_one_of_the_two_is_not_the_inserts_fit() {
        assert_eq!(space(|_| (vec![(-3.0, 2.0), (2.1, 3.0)], vec![(-1.4, 1.4)])), None);
        assert_eq!(space(|_| (vec![(-3.0, 0.0), (0.1, 3.0)], vec![(-1.4, 0.0), (0.1, 1.4)])), None);
    }

    #[test]
    fn the_note_says_how_much_where_and_what_to_look_at() {
        let note = space_note("Keychain", "Disc", 0.1, [1.0, 2.0, 1.45]);
        assert!(note.starts_with("there is about 0.1 mm of space between `Disc` and `Keychain` in the direction the mold opens, widest near x 1, y 2, z 1.45 mm: look there"), "{note}");
    }
}
