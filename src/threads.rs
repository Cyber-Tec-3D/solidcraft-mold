//! Threads on the injection molded part: whether each comes out of the mold as it opens, or what it
//! needs (an unscrewing core, the parting through its axis), read from SolidCraft's own list of
//! the design's threads (`model.threads`, and `inspect.holes` for whether a tapped hole's thread is
//! modelled). The mold itself is not changed by them: this says what the toolmaker must add, or
//! how to change the part or the parting so no extra action is needed.
//!
//! A thread along the opening direction locks its core or cavity like a screw: the threaded pin
//! (a hole) or ring (a shaft) must be turned out before the part comes off, or collapse. A shaft's
//! thread across the opening comes out of two halves that part on its axis, as a bottle's neck
//! does; a hole's thread across the opening needs a side core that turns out. A cosmetic thread
//! (listed, not modelled) is molded as its plain cylinder, to be tapped or cut afterwards.

use serde_json::{Value, json};

/// One thread, in the mold's frame (u, v, w; w the opening direction).
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub designation: String,
    pub internal: bool,
    /// Modelled (cut into the part), not modelled, or not known (a shaft's: SolidCraft's list
    /// doesn't say).
    pub modeled: Option<bool>,
    pub major: f64,
    pub pitch: f64,
    /// The threaded stretch's two ends on its axis.
    pub ends: [[f64; 3]; 2],
}

/// What a thread needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// A cosmetic hole's thread: molded as a plain hole.
    Plain,
    /// Along the opening: an unscrewing (or collapsing) core, in these inserts.
    UnscrewCore { cavity: bool, core: bool },
    /// A shaft along the opening: the cavity round it must unscrew.
    UnscrewRing,
    /// A shaft across the opening, the parting on its axis: the halves part off it.
    Split,
    /// A shaft across the opening, the parting this far off its axis (+ above).
    MoveParting { by: f64, to: f64 },
    /// A hole across the opening: a side core that unscrews.
    UnscrewSide,
    /// At an angle to the opening.
    Slanted { deg: f64 },
}

/// Steeper than this from the opening (degrees) is along it; less than 90 less this, across it.
pub const SQUARE_DEG: f64 = 5.0;

impl Thread {
    /// From one entry of `model.threads`, in the world, and the frame's map to (u, v, w).
    pub fn read(t: &Value, holes: &[(String, [f64; 3], bool)], to_mold: &dyn Fn([f64; 3]) -> [f64; 3]) -> Option<Self> {
        let vec3 = |v: &Value| -> Option<[f64; 3]> { Some([v.get(0)?.as_f64()?, v.get(1)?.as_f64()?, v.get(2)?.as_f64()?]) };
        let axis = vec3(&t["axis"])?;
        let at = vec3(&t["axis_point"])?;
        let (start, end) = (t["start"].as_f64()?, t["end"].as_f64()?);
        let ends = [start, end].map(|s| to_mold([0, 1, 2].map(|i| at[i] + s * axis[i])));
        let internal = t["internal"].as_bool()?;
        let designation = t["designation"].as_str()?.to_string();
        // A tapped hole says whether its thread is modelled; a thread the Thread command made on a
        // hole's wall isn't among the holes, so not known.
        let near = |p: &[f64; 3]| ends.iter().any(|e| (0..3).map(|i| (e[i] - p[i]).powi(2)).sum::<f64>().sqrt() < 0.5);
        let modeled = if internal { holes.iter().find(|(d, p, _)| d == &designation && near(p)).map(|h| h.2) } else { None };
        Some(Thread { designation, internal, modeled, major: t["major_diameter"].as_f64()?, pitch: t["pitch"].as_f64()?, ends })
    }

    /// The angle of its axis from the opening direction, degrees, 0 to 90.
    pub fn slant(&self) -> f64 {
        let d = [0, 1, 2].map(|i| self.ends[1][i] - self.ends[0][i]);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1e-9 {
            return 0.0;
        }
        (d[2].abs() / len).clamp(0.0, 1.0).acos().to_degrees()
    }

    /// The middle of the threaded stretch.
    pub fn middle(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| (self.ends[0][i] + self.ends[1][i]) / 2.0)
    }
}

/// What the thread needs, with the parting's height at (u, v).
pub fn judge(t: &Thread, parting: &dyn Fn(f64, f64) -> f64) -> Verdict {
    let slant = t.slant();
    if t.internal && t.modeled == Some(false) {
        return Verdict::Plain;
    }
    if slant <= SQUARE_DEG {
        if !t.internal {
            return Verdict::UnscrewRing;
        }
        // Which insert's pin forms it: the parts of the stretch above and below the parting.
        let (lo, hi) = (t.ends[0][2].min(t.ends[1][2]), t.ends[0][2].max(t.ends[1][2]));
        let m = t.middle();
        let h = parting(m[0], m[1]);
        let tol = t.pitch / 2.0;
        return Verdict::UnscrewCore { cavity: hi > h + tol, core: lo < h - tol };
    }
    if slant >= 90.0 - SQUARE_DEG {
        if t.internal {
            return Verdict::UnscrewSide;
        }
        let m = t.middle();
        let h = parting(m[0], m[1]);
        // On its axis within a quarter pitch (or 0.2 mm): the halves part off the thread.
        if (h - m[2]).abs() <= (t.pitch / 4.0).max(0.2) {
            return Verdict::Split;
        }
        return Verdict::MoveParting { by: m[2] - h, to: m[2] };
    }
    Verdict::Slanted { deg: slant }
}

/// What to tell the person about it.
pub fn note(t: &Thread, v: &Verdict, round: &dyn Fn(f64) -> f64) -> String {
    let what = if t.internal { format!("the {} threaded hole", t.designation) } else { format!("the {} thread on the shaft", t.designation) };
    match v {
        Verdict::Plain => format!("{what} is a cosmetic thread, so it is molded as a plain hole: tap it after molding, or use a thread-forming screw or a heat-set insert (modelled, it would need an unscrewing core)"),
        Verdict::UnscrewCore { cavity, core } => {
            let r#where = match (cavity, core) {
                (true, true) => "in both inserts (the parting crosses the thread)",
                (true, false) => "in the cavity insert",
                _ => "in the core insert",
            };
            format!("{what} runs along the opening direction, so the pin that forms it locks like a screw: it needs an unscrewing core {where}, turned out before the part is ejected (or a collapsible core); or mold the hole plain and tap it")
        }
        Verdict::UnscrewRing => format!("{what} runs along the opening direction, so the cavity round it locks like a nut: it needs an unscrewing ring; or turn the part so the thread lies across the opening and the halves part on its axis"),
        Verdict::Split => format!("{what} lies across the opening with the parting on its axis, so the halves part off it: no unscrewing needed (a little flash along the parting line on the thread is usual)"),
        Verdict::MoveParting { by, to } => format!(
            "{what} lies across the opening but the parting misses its axis by {} mm, so the thread locks like an undercut: choose a flat parting at {} mm (through its axis) so the halves part off it",
            round(by.abs()),
            round(*to)
        ),
        Verdict::UnscrewSide => format!("{what} lies across the opening, so it needs a side core that unscrews (a plain slide can't pull a threaded pin out sideways), or a collapsible core; or mold the hole plain and tap it"),
        Verdict::Slanted { deg } => format!("{what} is at {}° to the opening direction: no simple way out of the mold; mold it plain and tap it, or turn the part", round(*deg)),
    }
}

/// The reply's entry for a thread.
pub fn reply(t: &Thread, v: &Verdict) -> Value {
    let needs = match v {
        Verdict::Plain => "molded plain (cosmetic thread)",
        Verdict::UnscrewCore { .. } => "unscrewing core",
        Verdict::UnscrewRing => "unscrewing ring",
        Verdict::Split => "nothing: split by the parting",
        Verdict::MoveParting { .. } => "the parting through its axis",
        Verdict::UnscrewSide => "unscrewing side core",
        Verdict::Slanted { .. } => "no simple way out",
    };
    json!({"designation": t.designation, "internal": t.internal, "modeled": t.modeled, "slant_deg": (t.slant() * 10.0).round() / 10.0, "needs": needs})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(internal: bool, a: [f64; 3], b: [f64; 3]) -> Thread {
        Thread { designation: "M8".into(), internal, modeled: Some(true), major: 8.0, pitch: 1.25, ends: [a, b] }
    }

    #[test]
    fn a_hole_along_the_opening_needs_an_unscrewing_core_in_its_insert() {
        let flat = |_: f64, _: f64| 6.0;
        let low = thread(true, [0.0, 0.0, 0.0], [0.0, 0.0, 5.0]);
        assert_eq!(judge(&low, &flat), Verdict::UnscrewCore { cavity: false, core: true });
        let high = thread(true, [0.0, 0.0, 12.0], [0.0, 0.0, 7.0]);
        assert_eq!(judge(&high, &flat), Verdict::UnscrewCore { cavity: true, core: false });
        let both = thread(true, [0.0, 0.0, 2.0], [0.0, 0.0, 10.0]);
        assert_eq!(judge(&both, &flat), Verdict::UnscrewCore { cavity: true, core: true });
        // Cosmetic: molded plain.
        let plain = Thread { modeled: Some(false), ..low.clone() };
        assert_eq!(judge(&plain, &flat), Verdict::Plain);
    }

    #[test]
    fn a_shaft_across_the_opening_is_split_when_the_parting_is_on_its_axis() {
        let shaft = thread(false, [0.0, 0.0, 6.0], [10.0, 0.0, 6.0]);
        assert_eq!(judge(&shaft, &|_, _| 6.1), Verdict::Split);
        assert_eq!(judge(&shaft, &|_, _| 4.0), Verdict::MoveParting { by: 2.0, to: 6.0 });
        let along = thread(false, [0.0, 0.0, 0.0], [0.0, 0.0, 10.0]);
        assert_eq!(judge(&along, &|_, _| 4.0), Verdict::UnscrewRing);
    }

    #[test]
    fn across_holes_need_a_side_core_and_slanted_threads_are_said_so() {
        let hole = thread(true, [0.0, 0.0, 6.0], [0.0, 10.0, 6.0]);
        assert_eq!(judge(&hole, &|_, _| 6.0), Verdict::UnscrewSide);
        let slanted = thread(false, [0.0, 0.0, 0.0], [10.0, 0.0, 10.0]);
        match judge(&slanted, &|_, _| 0.0) {
            Verdict::Slanted { deg } => assert!((deg - 45.0).abs() < 1e-9),
            v => panic!("{v:?}"),
        }
        let n = note(&hole, &Verdict::UnscrewSide, &|x| x);
        assert!(n.starts_with("the M8 threaded hole lies across the opening"), "{n}");
    }

    #[test]
    fn a_thread_is_read_from_the_list_and_matched_to_its_tapped_hole() {
        let t = json!({"axis": [0.0, 0.0, 1.0], "axis_point": [10.0, 10.0, 9.0], "start": -9.0, "end": 0.0, "internal": true,
            "designation": "M8", "major_diameter": 8.0, "pitch": 1.25});
        let id = |p: [f64; 3]| p;
        let th = Thread::read(&t, &[("M8".into(), [10.0, 10.0, 0.0], true)], &id).unwrap();
        assert_eq!(th.ends, [[10.0, 10.0, 0.0], [10.0, 10.0, 9.0]]);
        assert_eq!(th.modeled, Some(true));
        let other = Thread::read(&t, &[("M8".into(), [30.0, 10.0, 0.0], true)], &id).unwrap();
        assert_eq!(other.modeled, None);
        let cosmetic = Thread::read(&t, &[("M8".into(), [10.0, 10.0, 0.0], false)], &id).unwrap();
        assert_eq!(cosmetic.modeled, Some(false));
    }
}
