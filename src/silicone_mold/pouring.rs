//! The Silicone Mold's pour hole and vents: where they go and what each opens into.

use super::holes::{
    away_from, capped_vents_note, clear_of, clear_of_words, holes_that_meet, keys_reached, point_words,
    pour_to_vent, uv_rect,
};
use super::moved_faces::{faces_to_move, with_faces_moved};
use super::{
    DrilledHole, Filled, Options, POUR_GRID, PieceHoles, PouredFrom, SiliconeSplit, SupportGeom, axis_of,
    capped_hole_start, hole_start, mold_combine, outward, placed_insert_box, port_box,
    side_label, split_note_end, support_layer, support_slab_box, unfilled_pieces_note,
};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, Frame};
use crate::ports::{self, Direction, End};
use crate::ring;
use crate::survey::Survey;
use serde_json::{Value, json};

/// What the stage reads from `make`, and what it adds to (`notes`, `mold_lumps`).
pub(super) struct Pouring<'a> {
    pub(super) o: &'a Options,
    pub(super) f: Frame,
    pub(super) mesh: &'a Mesh,
    pub(super) min: [f64; 3],
    pub(super) max: [f64; 3],
    pub(super) parting: f64,
    pub(super) centre: [f64; 3],
    pub(super) list: &'a [Value],
    pub(super) support_idx: &'a [usize],
    pub(super) insert_idx: &'a [usize],
    pub(super) thickness_changes: bool,
    pub(super) support_geom: &'a [SupportGeom],
    pub(super) extent_uv: f64,
    pub(super) extent: &'a dyn Fn(usize) -> f64,
    pub(super) wmin: [f64; 3],
    pub(super) wmax: [f64; 3],
    pub(super) dir: Direction,
    pub(super) part_port: &'a Mesh,
    pub(super) part_port_bounds: Bounds,
    pub(super) fill_w: f64,
    pub(super) sil_min: [f64; 3],
    pub(super) sil_max: [f64; 3],
    pub(super) notes: &'a mut Vec<String>,
    pub(super) capped: bool,
    pub(super) exposed_on_pour: bool,
    pub(super) pour_open: bool,
    pub(super) pour_world: &'a [[f64; 3]],
    pub(super) vent_world: &'a [[f64; 3]],
    pub(super) mold: &'a str,
    pub(super) mold_lumps: &'a mut bool,
    pub(super) loose: bool,
    pub(super) silicone: &'a str,
    pub(super) silicone_split: &'a SiliconeSplit,
    pub(super) regions: &'a ring::Regions,
    pub(super) split_note: Option<usize>,
    pub(super) blk: Bounds,
    pub(super) inner: Bounds,
    pub(super) at_face: bool,
}

/// What `make` reads afterwards.
pub(super) struct Poured {
    pub(super) spout: Value,
    pub(super) vents: usize,
    pub(super) block_top_w: f64,
    pub(super) closed_hollow: bool,
}

/// Cuts the pour hole and vents, or the open top's opening, and notes which pieces of silicone are
/// left without a hole.
pub(super) fn pour_and_vent(input: Pouring<'_>) -> Result<Poured, PluginError> {
    let Pouring {
        o,
        f,
        mesh,
        min,
        max,
        parting,
        centre,
        list,
        support_idx,
        insert_idx,
        thickness_changes,
        support_geom,
        extent_uv,
        extent,
        wmin,
        wmax,
        dir,
        part_port,
        part_port_bounds,
        fill_w,
        sil_min,
        sil_max,
        notes,
        capped,
        exposed_on_pour,
        pour_open,
        pour_world,
        vent_world,
        mold,
        mold_lumps,
        loose,
        silicone,
        silicone_split,
        regions,
        split_note,
        blk,
        inner,
        at_face,
    } = input;

    // Insert areas and registration-key places, when automatic ports must keep clear of them.
    let mut insert_rects: Vec<([f64; 2], [f64; 2])> = Vec::new();
    if o.ports_clear_inserts {
        if o.support_insert {
            for g in support_geom {
                if let Some(fp) = g.fp.as_ref() {
                    let (lo, hi) = support_slab_box(o, fp, g.lo, g.hi, wmin, wmax);
                    insert_rects.push(uv_rect(dir, lo, hi));
                }
            }
        }
        for &idx in insert_idx {
            let face = &list[idx];
            let (ia, is) = match o.insert_direction {
                Some(d) => d,
                None => axis_of(outward(face, centre)),
            };
            let (lo, hi) = placed_insert_box(&mesh, face, centre, ia, is, o.silicone, extent_uv, o.door_gap, wmin, wmax);
            insert_rects.push(uv_rect(dir, lo, hi));
        }
    }
    // The keys' footprints, each with how far the key reaches along the pour.
    let mut key_boxes: Vec<(([f64; 2], [f64; 2]), f64)> = Vec::new();
    if let Some((d, clearance)) = o.keys
        && !at_face
    {
        let key_margin = d / 2.0 + clearance + 0.3;
        for (u, v) in plan::key_candidates(&inner, o.shell) {
            if u < blk.min[0] + key_margin || u > blk.max[0] - key_margin || v < blk.min[1] + key_margin || v > blk.max[1] - key_margin {
                continue;
            }
            let c = f.world(u, v, parting);
            let reach = d / 2.0 + clearance + 0.5;
            let lo = [0, 1, 2].map(|i| c[i] - reach);
            let hi = [0, 1, 2].map(|i| c[i] + reach);
            key_boxes.push((uv_rect(dir, lo, hi), dir.local(lo)[2].max(dir.local(hi)[2])));
        }
    }
    let key_rects: Vec<([f64; 2], [f64; 2])> = key_boxes.iter().map(|k| k.0).collect();

    // The separate pieces of silicone, when the part cuts the layer apart, and the region round the
    // part, which a capped side's automatic pour hole opens into. On any other side the holes are
    // over the part's high points, so always in that piece.
    let pieces = silicone_split.placed();
    let apart = silicone_split.split && silicone_split.sizeable().count() != 1 && regions.count() > 1;
    let region_map = apart.then(|| ring::RegionMap::new(&part_port, &regions));
    let main_piece = region_map.as_ref().and_then(|map| Some((map, regions.main(pieces.as_deref())?)));
    let mut drilled: Vec<DrilledHole> = Vec::new();
    // Whether a picked vent fits over each region beside the pour hole.
    let mut vent_fits = vec![false; regions.count()];

    // Pouring: from `pour_from` (world +Z by default). The side is open when the top is open or the
    // pour side is the exposed face (with no floor capping it); then there is no pour hole or
    // vents. Otherwise the pour hole and vents are cut through the mother mold: manual points
    // replace the automatic selection in their own kind, and both go through the shared
    // `ports::cut_port`.
    step(0.6, "Cutting the pour hole and vents")?;
    let mut spout = Value::Null;
    let mut vents = 0usize;
    let block_top_w = if dir.sign > 0.0 { wmax[dir.axis] } else { -wmin[dir.axis] };
    if exposed_on_pour {
        notes.push(format!("poured through the exposed {} face: no pour hole or vents", dir.label()));
    }
    if o.open_top && !exposed_on_pour {
        // The opening: everything above the fill line within the part's footprint and layer, out
        // past the wall on the pour side.
        let u_idx = dir.u_axis();
        let v_idx = dir.v_axis();
        let u0 = min[u_idx] - extent(u_idx);
        let u1 = max[u_idx] + extent(u_idx);
        let v0 = min[v_idx] - extent(v_idx);
        let v1 = max[v_idx] + extent(v_idx);
        let (lo, hi) = port_box(dir, u0, u1, v0, v1, fill_w, block_top_w + 1.0);
        let opening = host::block(lo, hi, "Opening")?;
        mold_combine(&mold, mold_lumps, json!({"target": mold, "tools": [opening], "operation": "cut"}))?;
    }
    let manual_pours = ports::picked_columns(&pour_world, dir);
    let manual_vents = ports::picked_columns(&vent_world, dir);
    if pour_open {
        if !manual_pours.is_empty() || !manual_vents.is_empty() {
            notes.push("the pour side is open: manual pour and vent points were not used".into());
        }
    } else {
        // Two picked holes that run into each other are one opening.
        let picked: Vec<[f64; 3]> = pour_world.iter().chain(vent_world).copied().collect();
        let holes: Vec<((f64, f64), f64)> =
            manual_pours.iter().map(|&at| (at, o.pour / 2.0)).chain(manual_vents.iter().map(|&at| (at, o.vent_diameter / 2.0))).collect();
        if let Some((i, j, least)) = holes_that_meet(&holes) {
            let first = if i < manual_pours.len() { "the pour point" } else { "the vent point" };
            return Err(invalid(
                "vents_at",
                format!(
                    "{first} {} and the vent point {} would open into one hole: seen from the {} side their centres must be at least {} mm apart; move one of them, or take it away",
                    point_words(picked[i]),
                    point_words(picked[j]),
                    dir.label(),
                    plan::round(least)
                ),
            ));
        }
        // A picked vent nearer a picked pour hole than its funnel leaves room for opens into the
        // funnel's mouth (#93), as an automatic pour hole is kept from doing.
        let funnel_room = pour_to_vent(o.pour, o.vent_diameter);
        for (k, &vent) in manual_vents.iter().enumerate() {
            if let Some(p) = manual_pours.iter().position(|&pour| !away_from(&[pour], vent, funnel_room)) {
                notes.push(format!(
                    "the vent point {} opens into the funnel of the pour hole at {}: move it to at least {} mm from the pour point, seen from the {} side",
                    point_words(picked[manual_pours.len() + k]),
                    point_words(picked[p]),
                    plan::round(funnel_room),
                    dir.label()
                ));
            }
        }
        let off_vents = |at: (f64, f64)| away_from(&manual_vents, at, pour_to_vent(o.pour, o.vent_diameter));
        // An automatic pour hole with no place left but in or beside a picked vent.
        let vents_in_the_way = |place: &str| {
            invalid(
                "vents_at",
                format!(
                    "{place} is at least {} mm from every picked vent, which the {} mm pour hole's funnel needs to leave the vents open: move the vent points, pick a point for Pour spout at, or set a smaller Pour hole diameter",
                    plan::round(pour_to_vent(o.pour, o.vent_diameter)),
                    plan::round(o.pour)
                ),
            )
        };
        let target_boxes = host::boxes(&[mold])?;
        let target_port = ports::port_bounds(dir, &target_boxes);
        let thinner = thickness_changes && o.support_offset < -0.05;
        let sv = Survey::new(&part_port, part_port_bounds, POUR_GRID);
        let tops = sv.tops();
        let middle = (sv.grid.bounds.mid(0), sv.grid.bounds.mid(1));
        let clear = |at: (f64, f64), d: f64| clear_of(&insert_rects, at, d / 2.0 + 1.5) && clear_of(&key_rects, at, d / 2.0 + 1.5);
        let columns = Columns::new(&part_port);
        let top_at = |(x, y): (f64, f64)| columns.runs(x, y).last().map(|r| r.1);
        let manual_spout = manual_pours.first().copied();
        let spacing = (o.pour / 2.0 + o.vent_diameter / 2.0 + 3.0).max(o.vent_diameter + 3.0);
        if capped {
            // The exposed pour side is capped by a floor: the part's face is exposed there, so the
            // silicone touches that side only in a ring beside the part. Verify ring points against
            // the silicone body just below the exposed plane and open the hole there.
            let exposed_w = part_port_bounds.max[2];
            let w_probe = exposed_w - 0.25;
            let start_w = capped_hole_start(exposed_w);
            let block_port = ports::port_bounds(dir, &[(wmin, wmax)]);
            // Read from the part only when a hole's opening has to be estimated.
            let layer_map = std::cell::OnceCell::new();
            let layer_map = || {
                layer_map.get_or_init(|| {
                    if !thickness_changes {
                        return ring::LayerMap::new(&columns, &columns, &part_port_bounds, w_probe, o.silicone);
                    }
                    let patches = faces_to_move(&mesh, &list, &support_idx);
                    let moved = dir.local_mesh(&with_faces_moved(&mesh, &patches, o.support_offset));
                    let (lo, hi) = moved.bounds();
                    ring::LayerMap::new(&columns, &Columns::new(&moved), &Bounds { min: lo, max: hi }, w_probe, o.silicone)
                })
            };
            let region_at = |(u, v): (f64, f64)| main_piece.and_then(|(map, _)| map.at([u, v, w_probe], f64::INFINITY));
            // Whether a point beside the part is in the piece the pour hole is meant for.
            let in_main = |p: (f64, f64)| main_piece.is_none_or(|(_, main)| region_at(p) == Some(main));
            let ring_all = ring::ring_candidates(&sv, &tops, &columns, exposed_w, o.silicone);
            // Places round one piece's own rim: the nearest to the middle of the others are beside a
            // pocket or against a thin rim, and the survey can miss a rim altogether.
            let round = |region: usize| -> Vec<(f64, f64)> {
                let mut rim = main_piece.map_or(Vec::new(), |(map, _)| map.rim_candidates(region, exposed_w, o.silicone));
                rim.retain(|&p| region_at(p) == Some(region));
                rim
            };
            let main_rim = main_piece.map_or(Vec::new(), |(_, main)| round(main));
            let everywhere: Vec<(f64, f64)> = main_rim.iter().chain(&ring_all).copied().collect();
            let classify_inside = |points: &[(f64, f64)]| -> Result<Vec<bool>, PluginError> {
                let mut out = vec![false; points.len()];
                if !points.is_empty() {
                    let probes: Vec<[f64; 3]> = points.iter().map(|&(u, v)| dir.world(u, v, w_probe)).collect();
                    let r = run("inspect.classify_points", json!({"body": silicone, "points": probes}))?;
                    let results = r["results"].as_array().cloned().unwrap_or_default();
                    for (k, flag) in out.iter_mut().enumerate() {
                        *flag = results.get(k).is_some_and(|x| x["class"] == "inside");
                    }
                }
                Ok(out)
            };
            // The holes start just under the exposed face, so they only have to miss the keys that
            // reach up there. Places clear of every key are still taken first, so a mold that has
            // one keeps its holes there.
            let reached = keys_reached(&key_boxes, start_w);
            // What turns a hole of the diameter `d` down at a point: `PORT_OBSTACLES`.
            let blocked = |at: (f64, f64), d: f64| -> [bool; 3] {
                [!ring::inside_block(at, d / 2.0, &block_port), !clear_of(&reached, at, d / 2.0 + 1.5), !clear_of(&insert_rects, at, d / 2.0 + 1.5)]
            };
            // The points of `from` a hole of the diameter `d` fits at: those clear of every key, and the
            // others.
            let places = |from: &[(f64, f64)], d: f64| -> [Vec<(f64, f64)>; 2] {
                let fits = from.iter().copied().filter(|&p| blocked(p, d) == [false; 3]);
                let (clear_of_keys, beside_keys) = fits.partition(|&p| clear(p, d));
                [clear_of_keys, beside_keys]
            };
            // How open a hole of the diameter `d` should be, of its bottom-disc samples.
            let samples = ring::disc_samples(o.pour / 2.0);
            let estimate = |p: (f64, f64)| {
                let all = layer_map().open_count(p, &samples, |_| true);
                ring::Opening { wanted: if main_piece.is_some() { layer_map().open_count(p, &samples, in_main) } else { all }, all }
            };
            let refuse = |why: String, blocks: [bool; 3]| -> PluginError {
                let mut ways = vec!["pour from another side", "pick a point on the silicone beside the part for Pour spout at"];
                if blocks[0] {
                    ways.push("set a thicker Mold wall");
                }
                if blocks[1] {
                    ways.push("turn Registration keys off");
                }
                if blocks[2] {
                    ways.push("let Automatic ports at inserts pass through the insert");
                }
                invalid(
                    "pour_from",
                    format!("the floor on {} caps the pour side and {why}: {}, or set a smaller Pour hole diameter", dir.label(), ways.join(", ")),
                )
            };
            let bad_manual = |field: &str, at: (f64, f64)| -> PluginError {
                invalid(
                    field,
                    format!(
                        "the floor on {} caps the pour side and the point ({:.2}, {:.2}) does not open into the silicone beside the part: pick a point on the silicone beside the part, or pour from another side",
                        dir.label(),
                        at.0,
                        at.1
                    ),
                )
            };

            // Manual points under a capped pour side: accept only points that open into silicone,
            // and use the same start just below the exposed plane so they cannot leave a blind pocket.
            let mut spout_spec: Option<(f64, f64, f64, f64)> = None;
            let mut vent_specs: Vec<(f64, f64, f64, f64)> = Vec::new();
            if !manual_pours.is_empty() || !manual_vents.is_empty() {
                let mut all: Vec<(f64, f64)> = Vec::new();
                all.extend(manual_pours.iter().copied());
                all.extend(manual_vents.iter().copied());
                let centres = all.len();
                if let Some(at) = manual_spout {
                    all.extend(ring::disc_samples(o.pour / 2.0).iter().map(|s| (at.0 + s.0, at.1 + s.1)));
                }
                let inside = classify_inside(&all)?;
                let mut k = 0;
                if let Some(&(u, v)) = manual_pours.first() {
                    if !inside[k] {
                        return Err(bad_manual("pour_at", (u, v)));
                    }
                    let disc = &inside[centres..];
                    let open = disc.iter().filter(|&&x| x).count();
                    if !ring::open_enough(open, disc.len()) {
                        notes.push(format!(
                            "only {}% of the {} mm pour hole at the picked point opens into the silicone beside the part, so it fills slowly: set a smaller Pour hole diameter, or move the Pour spout at point to where more of the hole is over the silicone",
                            open * 100 / disc.len(),
                            plan::round(o.pour)
                        ));
                    }
                    spout_spec = Some((u, v, start_w, block_top_w));
                    k += 1;
                }
                for &(u, v) in &manual_vents {
                    if !inside[k] {
                        return Err(bad_manual("vents_at", (u, v)));
                    }
                    vent_specs.push((u, v, start_w, block_top_w));
                    k += 1;
                }
            }

            // Automatic spout: probe ring centres on the silicone, then score the best bottom discs.
            let mut spout_at = manual_spout;
            // The piece the pour hole opens into: its middle's, or the one an automatic hole is meant for
            // when enough of it, or half of what is open, opens there.
            let mut poured = manual_spout.and_then(region_at);
            if spout_spec.is_none() {
                // Those of the piece the hole is meant for come first.
                let tiers: Vec<Vec<(f64, f64)>> = [&main_rim, &ring_all].into_iter().flat_map(|from| places(from, o.pour)).collect();
                let fits = tiers.concat();
                if fits.is_empty() {
                    let blocks = ring::in_the_way(&everywhere.iter().map(|&p| blocked(p, o.pour)).collect::<Vec<_>>());
                    return Err(refuse(
                        format!("no point on the silicone beside the part fits a {} mm pour hole{}", plan::round(o.pour), clear_of_words(blocks)),
                        blocks,
                    ));
                }
                if !fits.iter().any(|&p| off_vents(p)) {
                    return Err(vents_in_the_way("no point on the silicone beside the part that fits the pour hole"));
                }
                let first = tiers.iter().find(|t| !t.is_empty()).unwrap_or(&fits);
                let search = ring::PourSearch { first, fits: &fits, radius: o.pour / 2.0, middle };
                let found = ring::find_pour(&search, off_vents, estimate, classify_inside, in_main)?;
                let Some((best, open)) = found.filter(|(_, open)| open.is_enough()) else {
                    let roomy_at = |p: (f64, f64)| estimate(p).is_enough();
                    if fits.iter().any(|&p| !off_vents(p) && roomy_at(p)) {
                        return Err(vents_in_the_way("no point where enough of the pour hole opens into the silicone beside the part"));
                    }
                    // What keeps the hole from the places that would be open enough for it.
                    let blocks = ring::in_the_way(&everywhere.iter().filter(|&&p| roomy_at(p)).map(|&p| blocked(p, o.pour)).collect::<Vec<_>>());
                    let clear = clear_of_words(blocks);
                    let why = match found {
                        Some((_, open)) => format!(
                            "the best point found on the silicone beside the part{clear} leaves only {}% of the {} mm pour hole opening into silicone (at least {}% is needed)",
                            open.all * 100 / samples.len(),
                            plan::round(o.pour),
                            ring::MIN_OPEN_PERCENT
                        ),
                        None => format!("no point found on the silicone beside the part{clear} is open for a {} mm pour hole", plan::round(o.pour)),
                    };
                    return Err(refuse(why, blocks));
                };
                spout_spec = Some((best.0, best.1, start_w, block_top_w));
                spout_at = Some(best);
                poured = open.piece(main_piece.map(|(_, main)| main), region_at(best));
            }

            // Automatic vents: ring candidates that open into the piece the pour hole opens into,
            // spaced from it and from each other, clear of inserts/keys.
            let in_poured = |p: (f64, f64)| poured.is_none_or(|k| region_at(p) == Some(k));
            let vent_ring: Vec<(f64, f64)> = match poured {
                Some(k) => round(k).into_iter().chain(ring_all.iter().copied().filter(|&p| in_poured(p))).collect(),
                None => ring_all.clone(),
            };
            if manual_vents.is_empty() && o.vents > 0 {
                let candidates = ring::take_probes(&places(&vent_ring, o.vent_diameter).concat(), |_| true);
                let inside = classify_inside(&candidates)?;
                let survivors: Vec<(f64, f64)> = candidates.into_iter().zip(inside).filter_map(|(p, ok)| ok.then_some(p)).collect();
                for (u, v) in ring::spaced(&survivors, spout_at, spacing, o.vents) {
                    vent_specs.push((u, v, start_w, block_top_w));
                }
            }

            if let Some((u, v, start, top)) = spout_spec {
                ports::cut_port(&[&mold], dir, (u, v), start, top, o.pour, true)?;
                drilled.push(DrilledHole { at: (u, v), start, radius: o.pour / 2.0, pour: true });
                spout = json!({"at": dir.world(u, v, block_top_w).map(plan::round), "diameter": o.pour});
            }
            let vent_at: Vec<(f64, f64)> = vent_specs.iter().map(|&(u, v, _, _)| (u, v)).collect();
            for (u, v, start, top) in vent_specs {
                ports::cut_port(&[&mold], dir, (u, v), start, top, o.vent_diameter, false)?;
                drilled.push(DrilledHole { at: (u, v), start, radius: o.vent_diameter / 2.0, pour: false });
                vents += 1;
            }
            if manual_vents.is_empty() && vents < o.vents {
                // The places that should open into silicone, by what turns each down.
                let taken: Vec<(f64, f64)> = spout_at.into_iter().chain(vent_at.iter().copied()).collect();
                let left: Vec<[bool; 4]> = vent_ring
                    .iter()
                    .filter(|&&p| layer_map().open(p))
                    .map(|&p| {
                        let [walls, keys, inserts] = blocked(p, o.vent_diameter);
                        [!away_from(&taken, p, spacing), walls, keys, inserts]
                    })
                    .collect();
                let [near, blocks @ ..] = ring::in_the_way(&left);
                let beside = if poured.is_some() { "the piece of silicone the pour hole opens into" } else { "the silicone beside the part" };
                notes.push(capped_vents_note(vents, o.vents, near, blocks, beside));
            }
            if let (Some(_), Some(at)) = (main_piece, spout_at) {
                let least = (o.pour + o.vent_diameter) / 2.0;
                for (k, fits) in vent_fits.iter_mut().enumerate() {
                    *fits = round(k).into_iter().any(|p| layer_map().open(p) && away_from(&[at], p, least));
                }
            }
        } else {
        // Automatic spout: over the allowed columns, centred when the middle is free too.
        let auto_spout: Option<(f64, f64, f64)> = if manual_spout.is_some() {
            None
        } else {
            let place = |free: &dyn Fn((f64, f64)) -> bool| {
                plan::spout_column_allowed(&sv.grid, &tops, middle, |c| free(sv.grid.column(c))).map(|c| {
                    let col = sv.grid.column(c);
                    let ((u, v), top) = if free(middle) { plan::centred_spout(col, tops[c], top_at(middle), middle) } else { (col, tops[c]) };
                    (u, v, top.unwrap_or(part_port_bounds.max[2]))
                })
            };
            let mut placed = place(&|at| clear(at, o.pour));
            // It only gives way where it would take a picked vent.
            if placed.is_some_and(|(u, v, _)| !off_vents((u, v))) {
                placed = place(&|at| clear(at, o.pour) && off_vents(at));
                if placed.is_none() {
                    return Err(vents_in_the_way("no high point left for the pour hole"));
                }
            }
            if placed.is_none() {
                notes.push(if insert_rects.is_empty() {
                    if key_rects.is_empty() {
                        "no pour hole: no high point was found".into()
                    } else {
                        "no pour hole: every high point is under a key (make the keys or the pour hole smaller, or turn the keys off)".into()
                    }
                } else if key_rects.is_empty() {
                    "no pour hole: every high point is under an insert (make the pour hole smaller)".into()
                } else {
                    "no pour hole: every high point is under an insert or a key (make the keys or the pour hole smaller, or turn the keys off)".into()
                });
            }
            placed
        };
        let spout_anchor = manual_spout.or(auto_spout.map(|(u, v, _)| (u, v)));
        // Automatic vents, clear of the spout (manual or automatic) and the inserts.
        let auto_vents: Vec<usize> = if manual_vents.is_empty() {
            plan::vent_columns_allowed(&sv.grid, &tops, spout_anchor, o.vents, spacing, |c| clear(sv.grid.column(c), o.vent_diameter))
        } else {
            Vec::new()
        };

        // Whether the silicone over a point is the thinner supported thickness, by asking the mold
        // at mid-way between the supported and the full layer.
        let supported_flags = |points: &[(f64, f64, f64)]| -> Result<Vec<bool>, PluginError> {
            let mut out = vec![false; points.len()];
            if thinner && !points.is_empty() {
                let mid = 0.5 * (support_layer(o) + o.silicone);
                let probes: Vec<[f64; 3]> = points.iter().map(|&(u, v, top)| dir.world(u, v, top + mid)).collect();
                let r = run("inspect.classify_points", json!({"body": mold, "points": probes}))?;
                let results = r["results"].as_array().cloned().unwrap_or_default();
                for (k, flag) in out.iter_mut().enumerate() {
                    *flag = results.get(k).is_some_and(|x| x["class"] == "inside");
                }
            }
            Ok(out)
        };

        // The pour hole.
        let spout_spec: Option<(f64, f64, f64, f64)> = if let Some((u, v)) = manual_spout {
            let (start, top) = match o.port_end {
                End::Part { margin } => match ports::part_surface(&part_port, (u, v)) {
                    Some(surface) => (surface + margin, target_port.max[2]),
                    None => return Err(invalid("pour_at", "the pour point is not over the part: pick a point whose line along the pour direction meets the part, or set manual depth to through the mold")),
                },
                End::Through { extra } => (target_port.min[2] - extra, target_port.max[2]),
            };
            Some((u, v, start, top))
        } else if let Some((u, v, top)) = auto_spout {
            let supported = supported_flags(&[(u, v, top)])?[0];
            Some((u, v, hole_start(o, top, supported), block_top_w))
        } else {
            None
        };
        if let Some((u, v, start, top)) = spout_spec {
            ports::cut_port(&[&mold], dir, (u, v), start, top, o.pour, true)?;
            drilled.push(DrilledHole { at: (u, v), start, radius: o.pour / 2.0, pour: true });
            spout = json!({"at": dir.world(u, v, block_top_w).map(plan::round), "diameter": o.pour});
        }

        // The vents: manual points, else the automatic columns.
        let mut vent_specs: Vec<(f64, f64, f64, f64)> = Vec::new();
        if !manual_vents.is_empty() {
            for &(u, v) in &manual_vents {
                let (start, top) = match o.port_end {
                    End::Part { margin } => match ports::part_surface(&part_port, (u, v)) {
                        Some(surface) => (surface + margin, target_port.max[2]),
                        None => return Err(invalid("vents_at", "a vent point is not over the part: pick a point whose line along the pour direction meets the part, or set manual depth to through the mold")),
                    },
                    End::Through { extra } => (target_port.min[2] - extra, target_port.max[2]),
                };
                vent_specs.push((u, v, start, top));
            }
        } else {
            let auto: Vec<(f64, f64, f64)> = auto_vents
                .iter()
                .map(|&c| {
                    let (u, v) = sv.grid.column(c);
                    (u, v, tops[c].unwrap_or(part_port_bounds.max[2]))
                })
                .collect();
            let flags = supported_flags(&auto)?;
            for (k, &(u, v, top)) in auto.iter().enumerate() {
                vent_specs.push((u, v, hole_start(o, top, flags[k]), block_top_w));
            }
        }
        for (u, v, start, top) in vent_specs {
            ports::cut_port(&[&mold], dir, (u, v), start, top, o.vent_diameter, false)?;
            drilled.push(DrilledHole { at: (u, v), start, radius: o.vent_diameter / 2.0, pour: false });
            vents += 1;
        }
        if manual_vents.is_empty() && vents < o.vents {
            notes.push(if insert_rects.is_empty() {
                format!("{vents} of {} vents: the part has no more high points far enough apart", o.vents)
            } else {
                format!("{vents} of {} vents: the part has no more high points far enough apart and clear of the inserts", o.vents)
            });
        }
        }
    }

    // Which piece of silicone each hole opens into, and which are left without.
    let closed_hollow = (0..regions.count()).any(|k| regions.closed(k));
    if let Some(note) = split_note.map(|at| &mut notes[at]) {
        let sizeable = silicone_split.sizeable().count();
        let filled = if let (Some(pieces), Some(region_map)) = (&pieces, &region_map) {
            let columns = Columns::new(&part_port);
            // Silicone can only be inside the block, and above or below all of the part that a hole
            // meets: past the part's first face the hole is out of the mold.
            let silicone_at = |p: [f64; 3]| {
                let at = dir.world(p[0], p[1], p[2]);
                let runs = columns.runs(p[0], p[1]);
                (0..3).all(|i| (sil_min[i]..=sil_max[i]).contains(&at[i]))
                    && (runs.first().is_none_or(|r| p[2] < r.0) || runs.last().is_none_or(|r| p[2] > r.1))
            };
            // A capped hole's middle is in the silicone for sure, however far from the part.
            let beside = extent_uv.max(o.silicone) + o.support_offset.max(0.0);
            let reach = ring::Reach { middle: if capped { f64::INFINITY } else { beside }, beside };
            let top_w = part_port_bounds.max[2];
            let opened = |pour: bool| -> Vec<bool> {
                let mut open = vec![false; regions.count()];
                if exposed_on_pour {
                    open.clone_from(&regions.at_face);
                } else if o.open_top {
                    // The opening is over the part's highest point.
                    let top = part_port.points.iter().copied().max_by(|a, b| a[2].total_cmp(&b[2]));
                    if let Some(k) = top.and_then(|p| region_map.at([p[0], p[1], p[2] + 0.01], f64::INFINITY)) {
                        open[k] = true;
                    }
                }
                for hole in drilled.iter().filter(|h| h.pour == pour) {
                    let from = hole.start + 0.05;
                    let steps = ((top_w + extent(dir.axis) - from) / (o.silicone / 4.0)).ceil().max(0.0) as usize;
                    let heights: Vec<f64> = (0..=steps).map(|k| from + k as f64 * o.silicone / 4.0).collect();
                    for (all, one) in open.iter_mut().zip(region_map.opened(hole.at, hole.radius, &heights, reach, silicone_at)) {
                        *all |= one;
                    }
                }
                open
            };
            let (pours, vented) = (opened(true), opened(false));
            let holes: Vec<PieceHoles> =
                pieces.iter().map(|&(mm3, k)| PieceHoles { mm3, pour: pours[k], vent: vented[k], closed: regions.closed(k), vent_fits: vent_fits[k] }).collect();
            let from = PouredFrom { exposed: o.exposed.map(side_label), floor: o.floor.is_some(), capped, open_top: o.open_top, picked: !manual_pours.is_empty(), held_by_floor: loose };
            unfilled_pieces_note(&holes, &from).map_or(Filled::All(sizeable), Filled::Not)
        } else if sizeable == 1 {
            Filled::OnePiece
        } else {
            Filled::Unknown((sizeable > 1).then_some(sizeable))
        };
        note.push_str(&split_note_end(&filled));
    }

    Ok(Poured { spout, vents, block_top_w, closed_hollow })
}
