//! The Silicone Mold's pour and vent holes: which places they can take, and the words for them.

use super::{EXPOSED_HAIR, Options};
use crate::craft::plugin::types::PluginError;
use crate::invalid;
use crate::plan::{self, Bounds};
use crate::ports::{self, Direction};

/// A world box as a range of (u, v) in the pour direction.
pub(super) fn uv_rect(dir: Direction, lo: [f64; 3], hi: [f64; 3]) -> ([f64; 2], [f64; 2]) {
    let mut a = [f64::INFINITY; 2];
    let mut b = [f64::NEG_INFINITY; 2];
    for k in 0..8 {
        let p = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] });
        let l = dir.local(p);
        a = [a[0].min(l[0]), a[1].min(l[1])];
        b = [b[0].max(l[0]), b[1].max(l[1])];
    }
    (a, b)
}

/// Whether `(u, v)` is at least `clear` away from every insert rectangle.
pub(super) fn clear_of(rects: &[([f64; 2], [f64; 2])], at: (f64, f64), clear: f64) -> bool {
    rects.iter().all(|&(a, b)| {
        let dx = (a[0] - at.0).max(0.0).max(at.0 - b[0]);
        let dy = (a[1] - at.1).max(0.0).max(at.1 - b[1]);
        dx.hypot(dy) > clear
    })
}

/// The first two of the holes `(centre, radius)` that run into each other, with how far apart their
/// centres must be: the sum of their radii. Holes that only touch do not.
pub(super) fn holes_that_meet(holes: &[((f64, f64), f64)]) -> Option<(usize, usize, f64)> {
    (0..holes.len()).flat_map(|i| (i + 1..holes.len()).map(move |j| (i, j))).find_map(|(i, j)| {
        let ((a, ra), (b, rb)) = (holes[i], holes[j]);
        ((a.0 - b.0).hypot(a.1 - b.1) < ra + rb - 1e-6).then_some((i, j, ra + rb))
    })
}

/// Whether a hole along the pour passes beside the `block`, given in the pour's coordinates, and
/// cuts none of it. One that only grazes it does too.
fn hole_misses(block: &Bounds, (u, v): (f64, f64), radius: f64) -> bool {
    let past = |x: f64, i: usize| (block.min[i] - x).max(x - block.max[i]).max(0.0);
    past(u, 0).hypot(past(v, 1)) > radius - EXPOSED_HAIR
}

/// Refuses a picked pour or vent point whose hole through the mold would miss it: nothing would be
/// cut, and the reply would still name the hole.
pub(super) fn check_picked_through(o: &Options, block: &Bounds, pours: &[[f64; 3]], vents: &[[f64; 3]]) -> Result<(), PluginError> {
    let holes = [("pour_at", "pour", "Pour spout at", o.pour, pours), ("vents_at", "vent", "Vents at", o.vent_diameter, vents)];
    for (field, kind, title, diameter, points) in holes {
        let columns = ports::picked_columns(points, o.pour_from);
        if let Some(k) = columns.iter().position(|&at| hole_misses(block, at, diameter / 2.0)) {
            return Err(invalid(
                field,
                format!(
                    "the {kind} point {} is beside the mold: seen from the {} side its {} mm hole would miss it. Pick a point over the mold for {title}, or leave {title} empty for an automatic one",
                    point_words(points[k]),
                    o.pour_from.label(),
                    plan::round(diameter)
                ),
            ));
        }
    }
    Ok(())
}

/// A point as a message gives it: "(15, 10, 13)".
pub(super) fn point_words(p: [f64; 3]) -> String {
    format!("({})", p.map(|x| plan::round(x).to_string()).join(", "))
}

/// How far an automatic pour hole of the diameter `pour` keeps from a picked vent: its funnel opens
/// to twice the hole's width (`ports::cut_port`) and must not take the vent.
pub(super) fn pour_to_vent(pour: f64, vent: f64) -> f64 {
    pour + vent / 2.0
}

/// Whether a hole at `at` is at least `least` from every one of `points`.
pub(super) fn away_from(points: &[(f64, f64)], at: (f64, f64), least: f64) -> bool {
    points.iter().all(|p| (p.0 - at.0).hypot(p.1 - at.1) >= least - 1e-6)
}

/// Of the key boxes `(footprint, top)` along the pour, the footprints of those a hole that starts at
/// `start` and runs outward reaches: a key wholly below its start is out of its way.
pub(super) fn keys_reached(keys: &[(([f64; 2], [f64; 2]), f64)], start: f64) -> Vec<([f64; 2], [f64; 2])> {
    keys.iter().filter(|(_, top)| *top > start).map(|&(rect, _)| rect).collect()
}

/// Words in a row: "a", "a and b", "a, b and c".
pub(super) fn listed(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// What keeps a capped side's holes off the silicone beside the part, in the order `ring::in_the_way`
/// is asked about them.
const PORT_OBSTACLES: [&str; 3] = ["the walls", "the keys", "the inserts"];

/// " clear of the walls and the keys", or nothing when none is in the way.
pub(super) fn clear_of_words(blocks: [bool; 3]) -> String {
    let names: Vec<&str> = PORT_OBSTACLES.into_iter().zip(blocks).filter_map(|(name, on)| on.then_some(name)).collect();
    if names.is_empty() { String::new() } else { format!(" clear of {}", listed(&names)) }
}

/// The note of a capped side that got `made` of the `asked` vents: whether the other holes are too
/// near (`near`) and what else is in the way of the places left on the silicone they go to (`beside`).
pub(super) fn capped_vents_note(made: usize, asked: usize, near: bool, blocks: [bool; 3], beside: &str) -> String {
    let clear = clear_of_words(blocks);
    let what = match (near, clear.is_empty()) {
        (true, true) => "places far enough apart".to_string(),
        (true, false) => format!("places far enough apart and{clear}"),
        (false, true) => "open places".to_string(),
        (false, false) => format!("places{clear}"),
    };
    format!("{made} of {asked} vents: no more {what} were found on {beside}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_picked_hole_through_the_mold_has_to_meet_it() {
        let block = Bounds { min: [-20.0, -15.0, 0.0], max: [50.0, 35.0, 40.0] };
        for (at, misses) in [((15.0, 10.0), false), ((-24.0, 10.0), false), ((54.9, 10.0), false), ((55.0, 10.0), true), ((15.0, -20.5), true), ((1000.0, 1000.0), true)] {
            assert_eq!(hole_misses(&block, at, 5.0), misses, "{at:?}");
        }
        // Off a corner by 4 mm each way: 5.7 mm from it.
        assert!(hole_misses(&block, (54.0, 39.0), 5.0) && !hole_misses(&block, (53.0, 38.0), 5.0));
        let o = Options::read(&json!({"port_depth": "through", "pour_from": "-Y"})).unwrap();
        let says = |pours: &[[f64; 3]], vents: &[[f64; 3]]| {
            let world = Bounds { min: [0.0; 3], max: [30.0, 20.0, 10.0] };
            check_picked_through(&o, &ports::port_bounds(o.pour_from, &[(world.min, world.max)]), pours, vents).err().map(|e| format!("{e:?}"))
        };
        // How far out along the pour a point is does not matter.
        assert_eq!(says(&[[15.0, -500.0, 5.0]], &[[2.0, 900.0, 2.0]]), None);
        let text = says(&[[15.0, 0.0, 60.0]], &[]).unwrap();
        assert!(text.contains("pour_at") && text.contains("the pour point (15, 0, 60) is beside the mold: seen from the -Y side its 10 mm hole"), "{text}");
        let text = says(&[], &[[2.0, 0.0, 2.0], [-7.5, 0.0, 5.0]]).unwrap();
        assert!(text.contains("vents_at") && text.contains("the vent point (-7.5, 0, 5)") && text.contains("its 3 mm hole"), "{text}");
    }

    #[test]
    fn ports_keep_clear_of_insert_rectangles_by_the_requested_distance() {
        let rects = [([0.0, 0.0], [10.0, 10.0])];
        assert!(!clear_of(&rects, (5.0, 5.0), 1.0));
        assert!(!clear_of(&rects, (10.5, 5.0), 1.0));
        assert!(clear_of(&rects, (12.0, 5.0), 1.5));
        assert!(clear_of(&rects, (14.0, 15.0), 2.5));
    }

    #[test]
    fn picked_holes_meet_only_when_closer_than_their_radii_together() {
        let (pour, vent) = (|u: f64| ((u, 0.0), 5.0), |u: f64| ((u, 0.0), 1.5));
        // A vent on the pour point, two equal vents, and one that reaches into another.
        assert_eq!(holes_that_meet(&[pour(0.0), vent(0.0)]), Some((0, 1, 6.5)));
        assert_eq!(holes_that_meet(&[vent(4.0), vent(4.0)]), Some((0, 1, 3.0)));
        assert_eq!(holes_that_meet(&[pour(0.0), vent(20.0), vent(9.0), vent(11.9)]), Some((2, 3, 3.0)));
        // Touching is far enough, and one hole or none has nothing to meet.
        assert_eq!(holes_that_meet(&[pour(0.0), vent(6.5), vent(9.5)]), None);
        assert_eq!(holes_that_meet(&[pour(0.0)]), None);
        assert_eq!(holes_that_meet(&[]), None);
    }

    #[test]
    fn an_automatic_pour_hole_keeps_its_funnel_off_the_picked_vents() {
        // A 10 mm hole's funnel is 20 mm wide at the mold's face, and the vent 3 mm.
        let least = pour_to_vent(10.0, 3.0);
        assert_eq!(least, 11.5);
        let vents = [(0.0, 0.0), (40.0, 0.0)];
        assert!(!away_from(&vents, (11.4, 0.0), least) && !away_from(&vents, (30.0, 0.0), least));
        assert!(away_from(&vents, (11.5, 0.0), least) && away_from(&vents, (20.0, 0.0), least));
        assert!(away_from(&[], (0.0, 0.0), least));
    }

    #[test]
    fn a_hole_only_has_to_miss_the_keys_that_reach_its_start() {
        let (low, high) = (([0.0, 0.0], [6.0, 6.0]), ([20.0, 0.0], [26.0, 6.0]));
        let keys = [(low, 8.2), (high, 12.7)];
        assert_eq!(keys_reached(&keys, 9.5), [high]);
        assert_eq!(keys_reached(&keys, 8.2), [high]);
        assert_eq!(keys_reached(&keys, 4.5), [low, high]);
        assert!(keys_reached(&keys, 13.0).is_empty());
    }

    #[test]
    fn the_capped_side_names_what_is_in_the_way_of_its_holes() {
        let note = |near, blocks| capped_vents_note(1, 2, near, blocks, "the silicone beside the part");
        let end = "were found on the silicone beside the part";
        assert_eq!(note(true, [false; 3]), format!("1 of 2 vents: no more places far enough apart {end}"));
        assert_eq!(note(false, [false, true, false]), format!("1 of 2 vents: no more places clear of the keys {end}"));
        assert_eq!(note(true, [true, true, true]), format!("1 of 2 vents: no more places far enough apart and clear of the walls, the keys and the inserts {end}"));
        assert_eq!(note(false, [false; 3]), format!("1 of 2 vents: no more open places {end}"));
        assert_eq!(clear_of_words([true, false, true]), " clear of the walls and the inserts");
        assert_eq!(clear_of_words([false; 3]), "");
    }
}
