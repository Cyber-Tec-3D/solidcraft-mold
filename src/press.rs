//! The press a mold is for (#12): one from a list, or its sizes typed in, and the check of a mold
//! against it. No host calls.
//!
//! - **The list**: each number is the maker's, from a page or manual named next to it, or it is
//!   left out (unknown, never guessed). A press whose numbers are our own estimate says so, and
//!   only a press with the maker's data gives a plain "fits".
//! - **The check**: the mold's outside (the block, the mold base's plates, or the holder) against the
//!   largest mold, the gap between the tie bars and the mold heights the press takes; how far it
//!   opens against what the opening must give (the part's height, and what the angle pins of the
//!   side actions need); the shot (plastic and feed) against the press's shot; the
//!   force to hold the mold shut against its clamp force; and whether its nozzle meets the sprue:
//!   along the opening, or in the parting of two plain blocks ([`crate::two_blocks`]), which stand
//!   with the sprue up to the nozzle. No source in the list says which side of the largest mold the
//!   vise closes along, so blocks that pass one way only, with the packing behind them, are not a
//!   "fits" ([`Press::closing`]). Where no source says how far the nozzle is from the vise's backing
//!   plate, that is listed as not known, like any other number, and [`Press::packing`] says to
//!   measure it.
//!
//! No press chosen: nothing here runs, and the mold and its reply are as before.

use crate::casting::num;
use crate::craft::plugin::types::PluginError;
use crate::invalid;
use crate::plan;
use serde_json::{Value, json};

/// Millimetres in an inch.
const IN: f64 = 25.4;
/// Cubic centimetres in a cubic inch (25.4³ mm³).
const IN3: f64 = 16.387064;
/// How far a mold may be over a press's number and still pass (mm, cm³ or kN): leaves out the
/// rounding of numbers worked out from inches or from each other. Every check goes through
/// [`within`].
pub const TOL: f64 = 0.001;

/// What the check advises for a mold with a part in it that is too big. A blank has no part, wall or runner to
/// change, so `two_blocks` puts its own advice in their place: both use these, so that a new wording changes both.
pub const SMALLER_BLOCKS: &str = "another gate side, a thinner wall or a shorter runner";
pub const NEARER_PARTING: &str = "a parting nearer the middle of the blocks, ";
pub const LOWER_MOLD: &str = "a thinner wall or base";

/// Whether `x` is no more than `limit`, give or take [`TOL`].
fn within(x: f64, limit: f64) -> bool {
    x <= limit + TOL
}

/// Kilonewtons in a US (short) ton-force, 2000 lbf of 4.4482216152605 N each: US makers' "ton".
const US_TON: f64 = 8.896443230521;

/// Where the press's nozzle meets the mold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feed {
    /// Along the clamp, into the top of the mold: the sprue this tool makes.
    AlongClamp,
    /// Across the clamp, into the parting line (a hand press with a vise): the sprue must lie in
    /// the parting, half in each block.
    IntoParting,
}

/// Where a press's numbers come from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// The maker's page or manual: the press can "fit".
    Maker(&'static str),
    /// Our estimate (drawn from photos): a hint only.
    Estimate(&'static str),
    /// Typed in by the user.
    Typed,
}

/// What an air press's clamp gives: `least` kN at `psi[0]` of air, and all of [`Press::clamp`] only at `psi[1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    pub least: f64,
    pub psi: [f64; 2],
}

/// A press. Every size is in mm, the shot in cm³, the clamp in kN; None is unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    pub name: &'static str,
    pub source: Source,
    pub shot: Option<f64>,
    pub clamp: Option<f64>,
    /// The clamp force from which the maker wants the upper platen used, not the nozzle alone, kN.
    pub on_nozzle: Option<f64>,
    /// An air press whose clamp force hangs on its air.
    pub air: Option<Air>,
    /// The largest mold, its three sides as the maker gives them (a vise press), any way round.
    pub largest: Option<[f64; 3]>,
    /// Which of the largest mold's sides runs along the nozzle (0 to 2), for a sprue in the parting.
    pub nozzle_side: Option<usize>,
    /// From the vise's backing plate to the nozzle's middle.
    pub backing: Option<f64>,
    /// The largest mold across the clamp, its two sides (a platen press), either way round.
    pub plan: Option<[f64; 2]>,
    /// The clear gaps between the tie bars, across and front to back.
    pub tie_bars: Option<[f64; 2]>,
    /// The least and the most mold height along the clamp.
    pub height: [Option<f64>; 2],
    /// How far the press opens.
    pub stroke: Option<f64>,
    pub feed: Option<Feed>,
}

/// LNS Technologies PIM-SHOOTER 150A, a hand press with a vise.
/// <https://www.techkits.com/products/model-150a>: "SHOT CAPACITY: 1.0 cu in / 16 grams (PS)",
/// "MAX MOLD (OUTSIDE): 8.0"W x 5.0"H x 5.0"D". (The 2018 manual, PIM150-MAN-1218, Table 1 on
/// page 6, gives 1.1 cubic inches; the smaller is kept.) The nozzle comes down onto the top of
/// the mold held in the vise (the manual's Figure 1, page 5).
fn lns_150a() -> Press {
    Press {
        name: "LNS 150A",
        source: Source::Maker("https://www.techkits.com/products/model-150a"),
        shot: Some(1.0 * IN3),
        clamp: None,
        on_nozzle: None,
        air: None,
        largest: Some([8.0 * IN, 5.0 * IN, 5.0 * IN]),
        nozzle_side: Some(1),
        backing: None,
        plan: None,
        tie_bars: None,
        height: [None, None],
        stroke: None,
        feed: Some(Feed::IntoParting),
    }
}

/// Galomb B-100, a hand press with a vise.
/// <https://injectionmolder.net/wp-content/uploads/2026/01/Model-B-100-brochure-data-sheet.pdf>:
/// "Injection tube capacity: Volume = 1 cu. inch. (16cc)", "Maximum mold size: 2.50"W x 2.63"H x
/// 4.00"L", "Sprue center line: 1.25" (32mm) - distance from backing plate to nozzle orifice
/// center": the nozzle meets the mold's side, in its parting. Page 2's picture has the nozzle coming
/// straight down over the vise, so the mold's H is along it.
fn galomb_b100() -> Press {
    Press {
        name: "Galomb B-100",
        source: Source::Maker("https://injectionmolder.net/wp-content/uploads/2026/01/Model-B-100-brochure-data-sheet.pdf"),
        shot: Some(16.0),
        clamp: None,
        on_nozzle: None,
        air: None,
        largest: Some([2.50 * IN, 2.63 * IN, 4.00 * IN]),
        nozzle_side: Some(1),
        backing: Some(1.25 * IN),
        plan: None,
        tie_bars: None,
        height: [None, None],
        stroke: None,
        feed: Some(Feed::IntoParting),
    }
}

/// Morgan-Press MRG-C1A and MRG-M1A (MADE-RITE), air presses with a table platen and four posts.
/// <https://www.made-rite.biz/>: MRG-C1A "6 cu. in. (4 oz.) max. single shot", MRG-M1A "7.5 cu.
/// in. (5 oz.) max. single shot", both "20-ton clamping force (toggle)" and "Generous 8″x11″
/// (maximum) mold plan area". The operating instructions for both models (linked from
/// <https://www.made-rite.biz/general-5>, 2025): "Mold Height: Minimum = 5.0", Maximum 7.50""
/// (Figure 7.6, page 31, where the nozzle comes down into the A plate's nozzle seat); stanchion
/// posts 1.25" on 10.00" centres, 8.75" apart between them (Figure 7.8, page 33).
fn morgan(name: &'static str, shot_in3: f64) -> Press {
    Press {
        name,
        source: Source::Maker("https://www.made-rite.biz/"),
        shot: Some(shot_in3 * IN3),
        clamp: Some(20.0 * US_TON),
        on_nozzle: None,
        air: None,
        largest: None,
        nozzle_side: None,
        backing: None,
        plan: Some([8.0 * IN, 11.0 * IN]),
        tie_bars: Some([8.75 * IN, 8.75 * IN]),
        height: [Some(5.0 * IN), Some(7.5 * IN)],
        stroke: None,
        feed: Some(Feed::AlongClamp),
    }
}

/// Morgan-Press G-100T (Morgan Industries), an air press with a table platen and four posts, and a
/// nozzle that comes down onto the mold on the table. All from the maker's operating instructions for
/// this model (warranty page 03/06), page numbers as printed:
/// <https://medesign.seas.upenn.edu/uploads/Courses/Morgan-Press_Operating_Instructions.pdf>.
/// - Page 8: the "toggle clamp which exerts up to a maximum of 20 tons of clamp force at 160 psi air
///   pressure" (12.5 tons at 100 psi, page 6); "when clamping at 10 tons or greater, the upper platen
///   assembly must be used".
/// - Pages 3 and 30: the posts, 8 3/4 in apart between them, both ways.
/// - Page 31: "Mold height: minimum = 5", maximum = 7-1/2"" (page 13: a lower mold gets a spacer).
/// - Pages 12 and 31: the mold lies on the table with its nozzle seat under the nozzle, so the clamp
///   closes along the nozzle. The page on nozzles (24) names "parting line molds" too, but nowhere what
///   holds such a mold shut, since the clamp pushes along its parting: two plain blocks stay refused.
///
/// The manual gives no shot and no largest mold. Other people's pages do, but none of the maker's for
/// this model was found: they are left out, and the check says so.
fn morgan_g100t() -> Press {
    Press {
        name: "Morgan-Press G-100T",
        source: Source::Maker("https://medesign.seas.upenn.edu/uploads/Courses/Morgan-Press_Operating_Instructions.pdf"),
        shot: None,
        clamp: Some(20.0 * US_TON),
        on_nozzle: Some(10.0 * US_TON),
        air: Some(Air { least: 12.5 * US_TON, psi: [100.0, 160.0] }),
        largest: None,
        nozzle_side: None,
        backing: None,
        plan: None,
        tie_bars: Some([8.75 * IN, 8.75 * IN]),
        height: [Some(5.0 * IN), Some(7.5 * IN)],
        stroke: None,
        feed: Some(Feed::AlongClamp),
    }
}

/// EMCO 999, a hand press with a vise: no maker's data found, so an estimate. The room a mold has
/// is that of the example mold drawn in our model of the press, 4.5 x 1.5 x 2.25 in, from its
/// design patent and photos, with the nozzle above the vise:
/// <https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/12#issuecomment-7961486523>.
fn emco_999() -> Press {
    Press {
        name: "EMCO 999",
        source: Source::Estimate("https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/12#issuecomment-7961486523"),
        shot: None,
        clamp: None,
        on_nozzle: None,
        air: None,
        largest: Some([4.5 * IN, 1.5 * IN, 2.25 * IN]),
        nozzle_side: Some(2),
        backing: None,
        plan: None,
        tie_bars: None,
        height: [None, None],
        stroke: None,
        feed: Some(Feed::IntoParting),
    }
}

/// The dialog's choices, in its order (plugin.json's): a test holds [`listed`] to them.
#[cfg(test)]
pub const CHOICES: [&str; 8] = ["none", "lns-150a", "galomb-b-100", "morgan-g-100t", "morgan-mrg-c1a", "morgan-mrg-m1a", "emco-999", "typed"];

/// A press from the list by its choice.
pub fn listed(choice: &str) -> Option<Press> {
    match choice {
        "lns-150a" => Some(lns_150a()),
        "galomb-b-100" => Some(galomb_b100()),
        "morgan-g-100t" => Some(morgan_g100t()),
        "morgan-mrg-c1a" => Some(morgan("Morgan-Press MRG-C1A", 6.0)),
        "morgan-mrg-m1a" => Some(morgan("Morgan-Press MRG-M1A", 7.5)),
        "emco-999" => Some(emco_999()),
        _ => None,
    }
}

/// The press chosen in the dialog: None when none is (then nothing changes). Typed sizes of 0
/// are unknown.
pub fn read(p: &Value) -> Result<Option<Press>, PluginError> {
    let choice = p.get("press").and_then(Value::as_str).unwrap_or("none");
    match choice {
        "none" => Ok(None),
        "typed" => {
            let known = |k: &str| -> Result<Option<f64>, PluginError> {
                let x = num(p, k, 0.0);
                if !x.is_finite() || x < 0.0 {
                    return Err(invalid(k, "can't be less than 0"));
                }
                Ok((x > 0.0).then_some(x))
            };
            // One side typed: it stays in its own slot, and the other is open for the mold (no
            // limit), but no gap for the tie bars.
            let pair = |a: Option<f64>, b: Option<f64>, open: f64| match (a, b) {
                (None, None) => None,
                _ => Some([a.unwrap_or(open), b.unwrap_or(open)]),
            };
            let height = [known("press_min_height")?, known("press_max_height")?];
            if let [Some(lo), Some(hi)] = height
                && !within(lo, hi)
            {
                return Err(invalid("press_min_height", "the least mold height is more than the most"));
            }
            Ok(Some(Press {
                name: "the press typed in",
                source: Source::Typed,
                shot: known("press_shot")?,
                clamp: known("press_clamp")?,
                on_nozzle: None,
                air: None,
                largest: None,
                nozzle_side: None,
                backing: None,
                plan: pair(known("press_mold_length")?, known("press_mold_width")?, f64::INFINITY),
                tie_bars: pair(known("press_tie_bars_across")?, known("press_tie_bars_front")?, f64::NAN),
                height,
                stroke: known("press_stroke")?,
                feed: None,
            }))
        }
        other => listed(other).map(Some).ok_or_else(|| invalid("press", format!("`{other}` is not a press in the list"))),
    }
}

/// The mold, as the press sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mold {
    /// The outside: across (two sides) and its height along the opening, mm. With the sprue in the
    /// parting, the first is along the sprue.
    pub size: [f64; 3],
    /// The sprue lies in the parting, half in each block, instead of along the opening.
    pub in_parting: bool,
    /// With the sprue in the parting: from the outside of the bottom block to the parting, mm.
    pub bottom: f64,
    /// The part's (or the cavities') height along the opening, mm.
    pub part_height: f64,
    /// The most opening an angle pin needs to draw its side action clear, mm; 0: none.
    pub pins_opening: f64,
    pub shot_cm3: f64,
    pub clamp_kn: f64,
}

impl Press {
    /// Two blocks in a vise whose nozzle stands a known way from its backing plate: whether the bottom
    /// block goes against the plate (else the top one: they can be turned over round the sprue), and
    /// how much packing behind it brings the parting under the nozzle. Below 0 both are too thick, and
    /// the plate would have to go back.
    fn pack(&self, m: &Mold) -> Option<(bool, f64)> {
        let backing = self.backing?;
        let top = m.size[2] - m.bottom;
        let bottom_first = within(m.bottom, backing) || !within(top, backing);
        Some((bottom_first, backing - if bottom_first { m.bottom } else { top }))
    }

    /// How thick the packing behind two blocks is, mm.
    fn packed(&self, m: &Mold) -> f64 {
        self.pack(m).map_or(0.0, |(_, gap)| gap.max(0.0))
    }

    /// The two sides of the largest mold across the nozzle, and whether two blocks with `packing` mm
    /// behind them go in if the vise closes along the least of them, and along the most. None: not
    /// known.
    fn ways(&self, m: &Mold, packing: f64) -> Option<([f64; 2], [bool; 2])> {
        let (box3, k) = (self.largest?, self.nozzle_side?);
        let [along, wide, closed] = m.size;
        let [least, most] = sorted([box3[(k + 1) % 3], box3[(k + 2) % 3]]);
        let goes = |jaws: f64, other: f64| within(along, box3[k]) && within(closed + packing, jaws) && within(wide, other);
        Some(([least, most], [goes(least, most), goes(most, least)]))
    }

    /// For two blocks that, with their packing, go in this vise only if it closes along one of the two
    /// sides across the nozzle and not the other: which one, since the source does not say. None: they
    /// go in either way, or not at all.
    pub fn closing(&self, m: &Mold) -> Option<String> {
        let r = plan::round;
        let packing = self.packed(m);
        let ([least, most], ways) = self.ways(m, packing)?;
        let (jaws, other) = match ways {
            [true, false] => (least, most),
            [false, true] => (most, least),
            _ => return None,
        };
        let whose = if matches!(self.source, Source::Estimate(_)) { " (estimate): our estimate" } else { ": the maker's data" };
        let with = if packing > TOL { format!(" ({} mm with the packing)", r(m.size[2] + packing)) } else { String::new() };
        Some(format!(
            "{}{whose} gives {} x {} mm across the nozzle, but not which of them the vise closes along. The blocks, {} mm closed{with} and {} mm wide, go in only if it closes along the {} mm and is open for {} mm beside it: measure the vise before you saw",
            self.name, r(least), r(most), r(m.size[2]), r(m.size[1]), r(jaws), r(other)
        ))
    }

    /// What the maker's data leaves out of the two sizes that decide most, the shot and the largest mold.
    /// None: it has both, or the numbers are not a maker's.
    fn left_out(&self) -> Option<&'static str> {
        let Source::Maker(_) = self.source else { return None };
        match (self.shot.is_none(), self.plan.is_none() && self.largest.is_none()) {
            (true, true) => Some("the shot or the largest mold"),
            (true, false) => Some("the shot"),
            (false, true) => Some("the largest mold"),
            (false, false) => None,
        }
    }

    /// Whether this is a vise press whose nozzle meets the parting, but no source says how far from
    /// the backing plate.
    fn backing_unknown(&self) -> bool {
        self.feed == Some(Feed::IntoParting) && self.backing.is_none()
    }

    /// For two blocks in a vise: how the parting comes under the nozzle, or, when it is not known how
    /// far the nozzle stands from the backing plate, that it has to be measured.
    pub fn packing(&self, m: &Mold) -> Option<String> {
        let r = plan::round;
        if self.backing_unknown() {
            let whose = if matches!(self.source, Source::Estimate(_)) { " (estimate): our estimate" } else { ": the maker's data" };
            return Some(format!(
                "{}{whose} does not give the distance from the backing plate to the nozzle's middle, so it is not checked that the parting comes under the nozzle. The bottom block is {} mm thick and the top one {} mm: measure that distance, and that the vise takes the blocks with any packing they need behind them, before you saw",
                self.name, r(m.bottom), r(m.size[2] - m.bottom)
            ));
        }
        let (bottom_first, gap) = self.pack(m)?;
        let (bottom, top) = (r(m.bottom), r(m.size[2] - m.bottom));
        let block = if bottom_first {
            format!("the bottom block is {bottom} mm thick")
        } else {
            format!("the bottom block, {bottom} mm, is too thick to go against it: put the top one there, {top} mm thick")
        };
        let how = if gap.abs() <= TOL {
            "so the parting is under the nozzle".into()
        } else if gap > 0.0 {
            format!("so put {} mm of packing behind it to bring the parting under the nozzle", r(gap))
        } else {
            format!("so the plate has to go back {} mm to bring the parting under the nozzle: the maker's data does not say that it can, so check your press before you saw", r(-gap))
        };
        Some(format!("{}: the nozzle's middle is {} mm from the backing plate, and {block}, {how}", self.name, r(self.backing?)))
    }
}

/// Whether a check's reply says that the mold or its shot is too big for the press, or that the press
/// can't fill it. A mold too low (a riser helps), a clamp force or an opening too small only gets a
/// note, as for any mold.
pub fn too_big(reply: &Value) -> bool {
    let only_noted = ["least mold height", "clamp force", "opening"];
    reply["checks"].as_array().is_some_and(|all| all.iter().any(|c| c["ok"] == false && !only_noted.iter().any(|x| c["check"] == *x)))
}

/// One comparison: what, the mold's number, the press's, and whether the mold passes.
struct Check {
    what: &'static str,
    mold: Value,
    press: Value,
    ok: bool,
    /// The reason, in the user's words, when it fails.
    why: String,
}

fn sorted<const N: usize>(mut a: [f64; N]) -> [f64; N] {
    a.sort_by(f64::total_cmp);
    a
}

/// A size in a note: a side typed in alone leaves the other "any".
fn side(x: f64) -> String {
    if x.is_finite() { plan::round(x).to_string() } else { "any".into() }
}

fn mm(x: f64) -> Value {
    if x.is_finite() { json!(plan::round(x)) } else { Value::Null }
}

/// What to do about a mold lower than the press closes to: a riser under it, when one leaves the
/// raised mold no higher than the press takes, or else that no riser to a hundredth of a mm helps.
fn riser(height: f64, lo: f64, hi: Option<f64>) -> String {
    let r = plan::round;
    let low = format!("the mold is {} mm high, less than the {} mm the press closes to", r(height), r(lo));
    let need = lo - height;
    let room = hi.map_or(f64::INFINITY, |hi| hi - height);
    // A whole millimetre if that still fits, else to a tenth, else to a hundredth, rounded towards
    // the range (give or take TOL, so 40.45 - 40.05 is a riser of 0.4 mm, not 0.5, and 40.5 -
    // 40.05 one of 0.45 mm).
    let whole = (need - TOL).ceil();
    if within(whole, room) {
        return format!("{low}: put a riser of at least {} mm under it", r(whole));
    }
    for step in [10.0, 100.0] {
        let (from, to) = (((need - TOL) * step).ceil() / step, ((room + TOL) * step).floor() / step);
        if !within(to, from) {
            return format!("{low}: put a riser of {} to {} mm under it (higher, and the mold is more than the {} mm it takes)", r(from), r(to), side(height + room));
        } else if within(from, to) {
            return format!("{low}: put a riser of {} mm under it (higher, and the mold is more than the {} mm it takes)", r(from), side(height + room));
        }
    }
    format!(
        "{low}, and the press takes no more than {} mm: no riser to a hundredth of a mm helps, so make the mold between {} and {} mm high (a thicker base or wall)",
        side(height + room), r(lo), side(height + room)
    )
}

/// Checks the mold against the press: the reply's `press` and the notes for what fails.
pub fn check(press: &Press, m: &Mold) -> (Value, Vec<String>) {
    let r = plan::round;
    let mut checks: Vec<Check> = Vec::new();
    let mut unknown: Vec<&str> = Vec::new();
    let across = sorted([m.size[0], m.size[1]]);
    let height = m.size[2];
    let one_way = m.in_parting && press.closing(m).is_some();
    let packing = press.packed(m);
    if let (Some(box3), Some(k), Some((room, ways)), true) = (press.largest, press.nozzle_side, press.ways(m, packing), m.in_parting) {
        // The sprue has to point at the nozzle, so the blocks turn round it only.
        let goes = ways.contains(&true);
        // They would go in, but not with the parting under the nozzle.
        let by_packing = !goes && press.ways(m, 0.0).is_some_and(|(_, w)| w.contains(&true));
        let (also, first) = if by_packing {
            (
                format!(", {} mm closed, and need {} mm of packing behind them to bring the parting under the nozzle: together", r(height), r(packing)),
                NEARER_PARTING,
            )
        } else {
            (",".to_string(), "")
        };
        let mold = sorted([m.size[1], m.size[2]]);
        checks.push(Check {
            what: "largest mold",
            mold: json!([m.size[0], mold[0], mold[1]].map(r)),
            press: json!([box3[k], room[0], room[1]].map(r)),
            ok: goes,
            why: format!(
                "the blocks are {} mm along the sprue and {} x {} mm across it{also} more than the {} mm along the nozzle and {} x {} mm across it that it takes: {first}{SMALLER_BLOCKS}",
                r(m.size[0]), r(mold[0]), r(mold[1]), r(box3[k]), r(room[0]), r(room[1])
            ),
        });
    } else if let Some(box3) = press.largest {
        let (mold, room) = (sorted(m.size), sorted(box3));
        checks.push(Check {
            what: "largest mold",
            mold: json!(mold.map(r)),
            press: json!(box3.map(r)),
            ok: (0..3).all(|i| within(mold[i], room[i])),
            why: format!(
                "the mold, {} x {} x {} mm, is bigger than the largest it takes, {} x {} x {} mm, turned any way",
                r(m.size[0]), r(m.size[1]), r(height), r(box3[0]), r(box3[1]), r(box3[2])
            ),
        });
    }
    if let Some(plan) = press.plan {
        let room = sorted(plan);
        checks.push(Check {
            what: "mold across the clamp",
            mold: json!(across.map(r)),
            press: json!(plan.map(mm)),
            ok: within(across[0], room[0]) && within(across[1], room[1]),
            why: format!("the mold is {} x {} mm across, more than the {} x {} mm it takes", r(across[0]), r(across[1]), side(plan[0]), side(plan[1])),
        });
    } else if press.largest.is_none() {
        unknown.push("largest mold");
    }
    match press.tie_bars {
        // The mold goes in between one pair of tie bars, its narrower side first (max passes over
        // a gap not typed in, NaN).
        Some(gap) => {
            let widest = gap[0].max(gap[1]);
            let two = gap[0].is_finite() && gap[1].is_finite() && !(within(gap[0], gap[1]) && within(gap[1], gap[0]));
            checks.push(Check {
                what: "between the tie bars",
                mold: json!(r(across[0])),
                press: json!(gap.map(mm)),
                ok: within(across[0], widest),
                // It fails only when it is wider than the widest gap, so that is the one to name.
                why: format!(
                    "the mold's narrower side, {} mm, doesn't pass between the tie bars: the {}gap is {} mm",
                    r(across[0]),
                    if two { "widest " } else { "" },
                    side(widest)
                ),
            })
        }
        None if press.largest.is_none() => unknown.push("tie bars"),
        None => {}
    }
    match press.height {
        [None, None] if press.largest.is_none() => unknown.push("mold height"),
        [lo, hi] => {
            if let Some(lo) = lo {
                checks.push(Check {
                    what: "least mold height",
                    mold: json!(r(height)),
                    press: json!(r(lo)),
                    ok: within(lo, height),
                    why: riser(height, lo, hi),
                });
            }
            if let Some(hi) = hi {
                checks.push(Check {
                    what: "most mold height",
                    mold: json!(r(height)),
                    press: json!(r(hi)),
                    ok: within(height, hi),
                    why: format!("the mold is {} mm high, more than the {} mm the press takes: {LOWER_MOLD}", r(height), r(hi)),
                });
            }
        }
    }
    match press.stroke {
        // The opening must let the part out and draw every side action clear on its angle pin.
        Some(s) => {
            let need = m.part_height.max(m.pins_opening);
            let why = if !within(m.pins_opening, m.part_height) {
                format!(
                    "it opens {} mm, less than the {} mm an angle pin needs to draw its side action clear: a steeper angle pin, or a press that opens further",
                    r(s),
                    r(m.pins_opening)
                )
            } else {
                format!("it opens {} mm, less than the part is high, {} mm: the part can't come out", r(s), r(m.part_height))
            };
            checks.push(Check { what: "opening", mold: json!(r(need)), press: json!(r(s)), ok: within(need, s), why })
        }
        // The most mold height is not how far it opens: unknown unless the stroke is given.
        None => unknown.push("opening stroke"),
    }
    match press.shot {
        Some(s) => checks.push(Check {
            what: "shot",
            mold: json!(r(m.shot_cm3)),
            press: json!(r(s)),
            ok: within(m.shot_cm3, s),
            why: format!(
                "a shot is {} cm³ (the parts and the feed), more than the press's {} cm³: {}",
                r(m.shot_cm3),
                r(s),
                if m.in_parting { "a smaller sprue or runner, or a press with a bigger shot" } else { "fewer cavities, or a smaller feed" }
            ),
        }),
        None => unknown.push("shot"),
    }
    match press.clamp {
        Some(c) => checks.push(Check {
            what: "clamp force",
            mold: json!(r(m.clamp_kn)),
            press: json!(r(c)),
            ok: within(m.clamp_kn, c),
            why: format!(
                "the mold needs {} kN to stay shut, more than the press's {} kN: {}a lower injection pressure",
                r(m.clamp_kn),
                r(c),
                if m.in_parting { "" } else { "fewer cavities, or " }
            ),
        }),
        None => unknown.push("clamp force"),
    }
    match press.feed {
        Some(Feed::IntoParting) if m.in_parting => checks.push(Check {
            what: "nozzle",
            mold: json!("the sprue is in the parting"),
            press: json!("the nozzle meets the parting line"),
            ok: true,
            why: String::new(),
        }),
        Some(Feed::AlongClamp) if m.in_parting => checks.push(Check {
            what: "nozzle",
            mold: json!("the sprue is in the parting"),
            press: json!("the nozzle comes in along the opening"),
            ok: false,
            why: "its clamp closes along its nozzle, and two plain blocks have the sprue in the parting: under the nozzle, the clamp would not hold them shut. Turn off Two plain blocks".into(),
        }),
        Some(Feed::IntoParting) => checks.push(Check {
            what: "nozzle",
            mold: json!("the sprue enters along the opening"),
            press: json!("the nozzle meets the parting line"),
            ok: false,
            why: "its nozzle meets the mold's parting line, from the side, and this mold's sprue enters along the opening, so the press can't fill it: such a press needs the sprue in the parting, half in each block".into(),
        }),
        Some(Feed::AlongClamp) => {}
        None => unknown.push("nozzle"),
    }
    if m.in_parting && press.backing_unknown() {
        unknown.push("distance from the backing plate to the nozzle");
    }
    let fails = checks.iter().any(|c| !c.ok);
    // Two blocks that this nozzle can't fill: what else is wrong with their size doesn't matter.
    let unfillable = m.in_parting && press.feed == Some(Feed::AlongClamp);
    // Nothing compared is never a "fits".
    let none = checks.is_empty();
    let (source, url, verdict) = match press.source {
        Source::Maker(u) => ("maker's data", json!(u), if none { "nothing checked: the maker gives no size" } else if fails { "does not fit" } else if one_way { "may fit: measure which way the vise closes" } else if press.left_out().is_some() { "may fit: check what is not known" } else { "fits" }),
        Source::Estimate(u) => (
            "estimate",
            json!(u),
            if none { "nothing checked: no size known" } else if fails { "does not fit, by our estimate" } else if one_way { "may fit, by our estimate: measure the press" } else { "fits by our estimate only: measure the press" },
        ),
        Source::Typed => ("typed in", Value::Null, if none { "nothing checked: no size typed in" } else if fails { "does not fit the sizes typed in" } else { "fits the sizes typed in" }),
    };
    let mut notes: Vec<String> = checks
        .iter()
        .filter(|c| !c.ok && (!unfillable || c.what == "nozzle"))
        .map(|c| match press.source {
            Source::Estimate(_) => format!("{} (estimate): {}", press.name, c.why),
            _ => format!("{}: {}", press.name, c.why),
        })
        .collect();
    if !unfillable {
        if let Some(what) = press.left_out() {
            notes.push(format!(
                "{}: the maker's data does not give {what}, so that is not checked. This mold takes a shot of {} cm³ and is {} x {} mm across: compare them with your press, or choose Sizes I type in",
                press.name, r(m.shot_cm3), r(across[0]), r(across[1])
            ));
        }
        // A mold that needs more than the press has fails above, and gets no advice here.
        let strong = press.clamp.is_none_or(|c| within(m.clamp_kn, c));
        if let Some(from) = press.on_nozzle.filter(|&x| m.clamp_kn >= x - TOL && strong) {
            notes.push(format!(
                "{}: the mold needs {} kN to stay shut, and from {} kN up the maker wants the press's upper platen assembly used, not the nozzle alone",
                press.name, r(m.clamp_kn), r(from)
            ));
        }
        if let (Some(air), Some(full)) = (press.air.filter(|a| !within(m.clamp_kn, a.least) && strong), press.clamp) {
            let force = |kn: f64| format!("{} kN ({} US tons)", r(kn), (kn / US_TON * 10.0).round() / 10.0);
            notes.push(format!(
                "{}: the mold needs {} to stay shut. The press gives only {} at {} psi of air, and its full {} at {} psi: check that your air reaches the press with enough pressure, or it can't hold this mold shut",
                press.name, force(m.clamp_kn), force(air.least), air.psi[0], force(full), air.psi[1]
            ));
        }
    }
    // Neither yes nor no while it hangs on the way the vise closes.
    let ok = |c: &Check| if one_way && c.what == "largest mold" { Value::Null } else { json!(c.ok) };
    let reply = json!({
        "name": press.name,
        "source": source,
        "url": url,
        "verdict": verdict,
        "checks": checks.iter().map(|c| json!({"check": c.what, "mold": c.mold, "press": c.press, "ok": ok(c)})).collect::<Vec<_>>(),
        "not_known": unknown,
    });
    (reply, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mold(size: [f64; 3], shot: f64, kn: f64) -> Mold {
        Mold { size, in_parting: false, bottom: size[2] / 2.0, part_height: 20.0, pins_opening: 0.0, shot_cm3: shot, clamp_kn: kn }
    }

    fn verdict(v: &Value) -> &str {
        v["verdict"].as_str().unwrap()
    }

    #[test]
    fn every_choice_but_none_and_typed_is_a_press_in_the_list() {
        for c in CHOICES {
            assert_eq!(listed(c).is_some(), c != "none" && c != "typed", "{c}");
        }
    }

    #[test]
    fn the_list_is_in_mm_cm3_and_kn() {
        let m = listed("morgan-mrg-c1a").unwrap();
        assert!((m.shot.unwrap() - 98.322).abs() < 0.001);
        assert!((m.clamp.unwrap() - 177.929).abs() < 0.001);
        assert_eq!(m.height, [Some(127.0), Some(190.5)]);
        assert_eq!(m.tie_bars, Some([222.25, 222.25]));
        assert!((listed("lns-150a").unwrap().shot.unwrap() - 16.387).abs() < 0.001);
    }

    #[test]
    fn a_mold_base_fits_a_morgan_press() {
        let (reply, notes) = check(&listed("morgan-mrg-c1a").unwrap(), &mold([200.0, 150.0, 140.0], 30.0, 100.0));
        assert_eq!(verdict(&reply), "fits", "{notes:?}");
        assert!(notes.is_empty());
        assert_eq!(reply["source"], "maker's data");
        assert_eq!(reply["not_known"], json!(["opening stroke"]));
    }

    #[test]
    fn a_low_mold_needs_a_riser_in_a_morgan_press() {
        let (reply, notes) = check(&listed("morgan-mrg-m1a").unwrap(), &mold([100.0, 80.0, 60.0], 10.0, 20.0));
        assert_eq!(verdict(&reply), "does not fit");
        assert_eq!(notes, ["Morgan-Press MRG-M1A: the mold is 60 mm high, less than the 127 mm the press closes to: put a riser of at least 67 mm under it"]);
    }

    #[test]
    fn a_g100t_never_fits_without_its_shot_and_largest_mold() {
        let g = listed("morgan-g-100t").unwrap();
        // 5 to 7.5 in high, 8.75 in between the posts, 20 US tons.
        assert_eq!((g.height, g.tie_bars), ([Some(127.0), Some(190.5)], Some([222.25, 222.25])));
        assert!((g.clamp.unwrap() - 177.929).abs() < 0.001 && (g.on_nozzle.unwrap() - 88.964).abs() < 0.001);
        let (reply, notes) = check(&g, &mold([200.0, 150.0, 140.0], 30.0, 80.0));
        assert_eq!(verdict(&reply), "may fit: check what is not known");
        assert_eq!(reply["not_known"], json!(["largest mold", "opening stroke", "shot"]));
        assert_eq!(notes, ["Morgan-Press G-100T: the maker's data does not give the shot or the largest mold, so that is not checked. This mold takes a shot of 30 cm³ and is 150 x 200 mm across: compare them with your press, or choose Sizes I type in"]);
        // Every limit that is known refuses, just over it, and only that one.
        for (size, kn, what) in [
            ([223.0, 223.0, 140.0], 80.0, "between the tie bars"),
            ([200.0, 150.0, 126.9], 80.0, "least mold height"),
            ([200.0, 150.0, 190.6], 80.0, "most mold height"),
            ([200.0, 150.0, 140.0], 178.0, "clamp force"),
        ] {
            let (reply, _) = check(&g, &mold(size, 30.0, kn));
            assert_eq!(verdict(&reply), "does not fit", "{what}");
            let fails: Vec<&Value> = reply["checks"].as_array().unwrap().iter().filter(|c| c["ok"] == false).map(|c| &c["check"]).collect();
            assert_eq!(fails, [what]);
        }
        // From 10 US tons (page 8: "10 tons or greater") up to 20 it needs the upper platen; under 10, and over 20, no such note.
        let says = |kn: f64, what: &str| check(&g, &mold([200.0, 150.0, 140.0], 30.0, kn)).1.iter().any(|n| n.contains(what));
        assert_eq!([88.9, 10.0 * US_TON, 89.0, 177.9, 178.0].map(|kn| says(kn, "upper platen assembly")), [false, true, true, true, false]);
        // It has its 20 tons at 160 psi only, and 12.5 (111.206 kN) at 100 psi: over that the air is named.
        assert_eq!([111.2, 111.3, 177.9, 178.0].map(|kn| says(kn, "160 psi")), [false, true, true, false]);
        let (_, notes) = check(&g, &mold([200.0, 150.0, 140.0], 30.0, 150.2));
        assert_eq!(notes[2], "Morgan-Press G-100T: the mold needs 150.2 kN (16.9 US tons) to stay shut. The press gives only 111.206 kN (12.5 US tons) at 100 psi of air, and its full 177.929 kN (20 US tons) at 160 psi: check that your air reaches the press with enough pressure, or it can't hold this mold shut");
        // Two blocks: only the reason that matters.
        let (reply, notes) = check(&g, &Mold { in_parting: true, ..mold([100.0, 100.0, 140.0], 5.0, 100.0) });
        assert!(too_big(&reply) && notes.len() == 1 && notes[0].contains("Turn off Two plain blocks"), "{notes:?}");
        // The others have both.
        for c in CHOICES.iter().filter(|c| **c != "morgan-g-100t") {
            assert_eq!(listed(c).and_then(|p| p.left_out()), None, "{c}");
        }
    }

    #[test]
    fn a_vise_press_cannot_feed_a_sprue_along_the_opening() {
        let (reply, notes) = check(&listed("lns-150a").unwrap(), &mold([60.0, 50.0, 40.0], 5.0, 10.0));
        assert_eq!(verdict(&reply), "does not fit");
        assert_eq!(notes.len(), 1);
        assert!(notes[0].starts_with("LNS 150A: its nozzle meets the mold's parting line"));
        assert_eq!(reply["not_known"], json!(["opening stroke", "clamp force"]));
    }

    #[test]
    fn two_blocks_stand_with_the_sprue_up_to_the_nozzle() {
        let blocks = |size| Mold { in_parting: true, ..mold(size, 5.0, 10.0) };
        let lns = listed("lns-150a").unwrap();
        let (reply, notes) = check(&lns, &blocks([127.0, 127.0, 40.0]));
        assert_eq!(verdict(&reply), "fits", "{notes:?}");
        assert_eq!(reply["checks"][0]["ok"], true);
        assert_eq!(reply["checks"][0]["press"], json!([127.0, 127.0, 203.2]));
        // Turned any way it would go in, but not with the sprue up.
        let (reply, notes) = check(&lns, &blocks([140.0, 60.0, 40.0]));
        assert_eq!(verdict(&reply), "does not fit");
        assert_eq!(notes, ["LNS 150A: the blocks are 140 mm along the sprue and 40 x 60 mm across it, more than the 127 mm along the nozzle and 127 x 203.2 mm across it that it takes: another gate side, a thinner wall or a shorter runner"]);
        // A platen press has its nozzle along the opening.
        let (reply, notes) = check(&listed("morgan-mrg-c1a").unwrap(), &blocks([100.0, 100.0, 40.0]));
        assert_eq!(verdict(&reply), "does not fit");
        assert!(notes.len() == 1 && notes[0].contains("Turn off Two plain blocks"), "{notes:?}");
        // An estimate still never fits alone.
        let emco = listed("emco-999").unwrap();
        assert_eq!(verdict(&check(&emco, &blocks([50.0, 35.0, 30.0])).0), "fits by our estimate only: measure the press");
        assert_eq!(verdict(&check(&emco, &blocks([50.0, 60.0, 30.0])).0), "may fit, by our estimate: measure the press");
        assert!(emco.closing(&blocks([50.0, 60.0, 30.0])).unwrap().starts_with("EMCO 999 (estimate): our estimate gives 38.1 x 114.3 mm"));
    }

    #[test]
    fn blocks_that_go_in_one_way_only_are_never_a_plain_fits() {
        // The review's cases: along the sprue, wide, closed, and the side the vise must close along.
        for (press, size, jaws) in [
            ("galomb-b-100", [44.0, 44.0, 74.0], "101.6"),
            ("galomb-b-100", [54.0, 84.0, 30.0], "63.5"),
            ("lns-150a", [60.0, 42.0, 130.0], "203.2"),
            ("lns-150a", [60.0, 130.0, 42.0], "127"),
        ] {
            let p = listed(press).unwrap();
            let (reply, notes) = check(&p, &Mold { in_parting: true, ..mold(size, 5.0, 10.0) });
            assert_eq!(verdict(&reply), "may fit: measure which way the vise closes", "{press} {size:?}");
            assert_eq!(reply["checks"][0]["ok"], Value::Null);
            // Not known to fail, so nothing here refuses the blocks.
            assert!(notes.is_empty(), "{notes:?}");
            let note = p.closing(&mold(size, 5.0, 10.0)).unwrap();
            assert!(note.contains(&format!("only if it closes along the {jaws} mm")), "{note}");
        }
        let g = listed("galomb-b-100").unwrap();
        // Either way, or neither: nothing to measure.
        for size in [[60.0, 60.0, 40.0], [60.0, 84.0, 74.0], [70.0, 84.0, 30.0]] {
            assert_eq!(g.closing(&mold(size, 5.0, 10.0)), None, "{size:?}");
        }
        // A shot too big still does not fit.
        let (reply, notes) = check(&g, &Mold { in_parting: true, ..mold([44.0, 44.0, 74.0], 20.0, 10.0) });
        assert_eq!(verdict(&reply), "does not fit");
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn two_blocks_get_only_advice_that_can_help() {
        let m = Mold { in_parting: true, ..mold([60.0, 50.0, 40.0], 200.0, 500.0) };
        // Too low, too big a shot and too little clamp as well: only the nozzle matters.
        let (_, notes) = check(&listed("morgan-mrg-c1a").unwrap(), &m);
        assert!(notes.len() == 1 && notes[0].contains("Turn off Two plain blocks"), "{notes:?}");
        let p = read(&json!({"press": "typed", "press_shot": 5, "press_clamp": 5})).unwrap().unwrap();
        let (_, notes) = check(&p, &m);
        assert!(notes.len() == 2 && notes.iter().all(|n| !n.contains("cavities")), "{notes:?}");
        let (_, notes) = check(&p, &Mold { in_parting: false, ..m });
        assert!(notes.len() == 2 && notes.iter().all(|n| n.contains("fewer cavities")), "{notes:?}");
    }

    #[test]
    fn packing_brings_the_parting_under_the_nozzle() {
        let g = listed("galomb-b-100").unwrap();
        let note = |bottom, top| g.packing(&blocks(bottom, top, 44.0)).unwrap();
        assert!(note(20.0, 20.0).contains("the bottom block is 20 mm thick, so put 11.75 mm of packing behind it"));
        assert!(note(31.75, 20.0).ends_with("so the parting is under the nozzle"));
        // Too thick for the bottom one: the top one goes against the plate. Both: the plate goes back.
        assert!(note(35.0, 20.0).contains("put the top one there, 20 mm thick, so put 11.75 mm of packing behind it"));
        assert!(note(35.0, 40.0).contains("the plate has to go back 3.25 mm"));
    }

    #[test]
    fn a_nozzle_no_source_places_is_not_known_and_has_to_be_measured() {
        let far = json!("distance from the backing plate to the nozzle");
        // The review's case, 15 + 105 mm: the verdict stays, as for any other number not known.
        let m = blocks(15.0, 105.0, 42.0);
        let lns = listed("lns-150a").unwrap();
        let (reply, notes) = check(&lns, &m);
        assert_eq!(verdict(&reply), "fits", "{notes:?}");
        assert_eq!(reply["not_known"], json!(["opening stroke", "clamp force", far]));
        let note = lns.packing(&m).unwrap();
        assert!(note.starts_with("LNS 150A: the maker's data does not give the distance"), "{note}");
        assert!(note.contains("The bottom block is 15 mm thick and the top one 105 mm: measure that distance"), "{note}");
        // Of the others only the EMCO has the gap: the Galomb's distance is given, the Morgans' nozzle
        // comes in along the opening, and where a typed press's nozzle comes in is not known at all.
        for c in CHOICES {
            let Some(p) = read(&json!({"press": c})).unwrap() else { continue };
            let gap = ["lns-150a", "emco-999"].contains(&c);
            let named = |m: &Mold| check(&p, m).0["not_known"].as_array().unwrap().contains(&far);
            assert_eq!(named(&m), gap, "{c}");
            assert_eq!(p.packing(&m).is_some_and(|n| n.contains("measure that distance")), gap, "{c}");
            // With the sprue along the opening the distance does not matter.
            assert!(!named(&Mold { in_parting: false, ..m }), "{c}");
        }
        assert!(listed("emco-999").unwrap().packing(&m).unwrap().starts_with("EMCO 999 (estimate): our estimate does not give"));
    }

    /// Two blocks, 49 mm along the sprue.
    fn blocks(bottom: f64, top: f64, wide: f64) -> Mold {
        Mold { in_parting: true, bottom, ..mold([49.0, wide, bottom + top], 5.0, 10.0) }
    }

    #[test]
    fn the_packing_counts_in_what_the_vise_closes_on() {
        let g = listed("galomb-b-100").unwrap();
        // The review's case, either way up: 12 + 37 mm and 19.75 mm of packing are 68.75 mm.
        for (bottom, top) in [(12.0, 37.0), (37.0, 12.0)] {
            let m = blocks(bottom, top, 44.0);
            let (reply, notes) = check(&g, &m);
            assert_eq!(verdict(&reply), "may fit: measure which way the vise closes");
            assert_eq!(reply["checks"][0]["ok"], Value::Null);
            assert!(notes.is_empty(), "{notes:?}");
            let note = g.closing(&m).unwrap();
            assert!(note.contains("49 mm closed (68.75 mm with the packing) and 44 mm wide, go in only if it closes along the 101.6 mm"), "{note}");
        }
        // With neither block over 31.75 mm the packed blocks are never over 63.5 mm.
        assert_eq!(verdict(&check(&g, &blocks(12.0, 31.0, 44.0)).0), "fits");
        // Too wide to turn as well: they go in, but never with the parting under the nozzle.
        let (reply, notes) = check(&g, &blocks(12.0, 37.0, 84.0));
        assert_eq!(verdict(&reply), "does not fit");
        assert!(too_big(&reply));
        assert_eq!(notes, ["Galomb B-100: the blocks are 49 mm along the sprue and 49 x 84 mm across it, 49 mm closed, and need 19.75 mm of packing behind them to bring the parting under the nozzle: together more than the 66.802 mm along the nozzle and 63.5 x 101.6 mm across it that it takes: a parting nearer the middle of the blocks, another gate side, a thinner wall or a shorter runner"]);
    }

    #[test]
    fn only_a_mold_or_a_shot_too_big_is_too_big() {
        let m = Mold { in_parting: true, ..mold([60.0, 50.0, 40.0], 5.0, 10.0) };
        let big = |field: &str, x: f64| {
            let mut p = json!({"press": "typed"});
            p[field] = json!(x);
            let (reply, notes) = check(&read(&p).unwrap().unwrap(), &m);
            assert_eq!(notes.len(), 1, "{field}");
            too_big(&reply)
        };
        // The review's case, a mold too low, needs a riser only.
        for (field, x) in [("press_min_height", 50.0), ("press_clamp", 5.0), ("press_stroke", 10.0)] {
            assert!(!big(field, x), "{field}");
        }
        for (field, x) in [("press_max_height", 30.0), ("press_shot", 2.0), ("press_mold_width", 40.0), ("press_tie_bars_front", 40.0)] {
            assert!(big(field, x), "{field}");
        }
        assert!(too_big(&check(&listed("morgan-mrg-c1a").unwrap(), &m).0));
    }

    #[test]
    fn an_estimate_never_says_fits_alone() {
        let (reply, notes) = check(&listed("emco-999").unwrap(), &mold([200.0, 30.0, 40.0], 5.0, 10.0));
        assert_eq!(verdict(&reply), "does not fit, by our estimate");
        assert_eq!(reply["source"], "estimate");
        assert!(notes.iter().all(|n| n.starts_with("EMCO 999 (estimate): ")), "{notes:?}");
        assert!(notes[0].contains("bigger than the largest it takes"));
    }

    #[test]
    fn typed_sizes_check_each_reason() {
        let p = read(&json!({
            "press": "typed", "press_mold_length": 100, "press_mold_width": 90, "press_tie_bars_across": 70,
            "press_min_height": 80, "press_max_height": 100, "press_stroke": 10, "press_shot": 2, "press_clamp": 5
        }))
        .unwrap()
        .unwrap();
        let (reply, notes) = check(&p, &mold([110.0, 75.0, 60.0], 3.0, 6.0));
        assert_eq!(verdict(&reply), "does not fit the sizes typed in");
        let what: Vec<&str> = reply["checks"].as_array().unwrap().iter().filter(|c| c["ok"] == false).map(|c| c["check"].as_str().unwrap()).collect();
        assert_eq!(what, ["mold across the clamp", "between the tie bars", "least mold height", "opening", "shot", "clamp force"]);
        assert_eq!(notes.len(), 6);
        assert_eq!(reply["not_known"], json!(["nozzle"]));
        let (reply, notes) = check(&p, &Mold { part_height: 8.0, ..mold([60.0, 50.0, 90.0], 1.0, 1.0) });
        assert_eq!(verdict(&reply), "fits the sizes typed in");
        assert!(notes.is_empty());
    }

    #[test]
    fn typed_sizes_left_at_0_are_not_checked() {
        let p = read(&json!({"press": "typed", "press_shot": 2})).unwrap().unwrap();
        let (reply, _) = check(&p, &mold([500.0, 500.0, 500.0], 1.0, 1000.0));
        assert_eq!(verdict(&reply), "fits the sizes typed in");
        assert_eq!(reply["checks"].as_array().unwrap().len(), 1);
        assert_eq!(reply["not_known"], json!(["largest mold", "tie bars", "mold height", "opening stroke", "clamp force", "nozzle"]));
    }

    #[test]
    fn no_size_typed_in_checks_nothing_and_never_fits() {
        let p = read(&json!({"press": "typed", "press_shot": 0, "press_max_height": 0})).unwrap().unwrap();
        let (reply, notes) = check(&p, &mold([500.0, 500.0, 500.0], 1.0, 1000.0));
        assert_eq!(verdict(&reply), "nothing checked: no size typed in");
        assert_eq!(reply["checks"], json!([]));
        assert!(notes.is_empty());
        assert_eq!(reply["not_known"], json!(["largest mold", "tie bars", "mold height", "opening stroke", "shot", "clamp force", "nozzle"]));
    }

    #[test]
    fn a_riser_is_only_offered_when_the_raised_mold_still_fits() {
        // Room for a whole millimetre: as before.
        assert!(riser(60.0, 127.0, Some(190.5)).ends_with("put a riser of at least 67 mm under it"));
        // The review's case: 40.05 mm in a press taking 40.5 to 40.6 mm. 1 mm would make it 41.05.
        let n = riser(40.05, 40.5, Some(40.6));
        assert!(n.ends_with("put a riser of 0.5 mm under it (higher, and the mold is more than the 40.6 mm it takes)"), "{n}");
        assert!(riser(40.05, 40.5, Some(40.7)).contains("a riser of 0.5 to 0.6 mm"));
        // No riser to a tenth fits between 40.45 and 40.48 mm: one to a hundredth does.
        assert!(riser(40.0, 40.45, Some(40.48)).contains("a riser of 0.45 to 0.48 mm"));
        // The review's case: 0.45 mm brings 40.05 mm exactly to the least, 40.5 mm.
        let n = riser(40.05, 40.5, Some(40.52));
        assert!(n.contains("put a riser of 0.45 to 0.47 mm under it"), "{n}");
        // Between 40.503 and 40.507 mm no hundredth fits: 0.45 leaves it low, 0.46 too high.
        let n = riser(40.05, 40.503, Some(40.507));
        assert!(n.ends_with("and the press takes no more than 40.507 mm: no riser to a hundredth of a mm helps, so make the mold between 40.503 and 40.507 mm high (a thicker base or wall)"), "{n}");
        assert!(!n.contains("put a riser"));
    }

    #[test]
    fn the_opening_stroke_is_checked_or_not_known() {
        // The most mold height alone says nothing of the stroke.
        let p = read(&json!({"press": "typed", "press_max_height": 100})).unwrap().unwrap();
        let (reply, _) = check(&p, &mold([50.0, 50.0, 50.0], 1.0, 1.0));
        assert!(reply["not_known"].as_array().unwrap().contains(&json!("opening stroke")));
        assert!(reply["checks"].as_array().unwrap().iter().all(|c| c["check"] != "opening"));
        for m in ["morgan-mrg-c1a", "morgan-mrg-m1a"] {
            let (reply, _) = check(&listed(m).unwrap(), &mold([200.0, 150.0, 140.0], 30.0, 100.0));
            assert_eq!(reply["not_known"], json!(["opening stroke"]), "{m}");
        }
    }

    #[test]
    fn the_widest_tie_bar_gap_is_the_one_named() {
        let p = read(&json!({"press": "typed", "press_tie_bars_across": 30, "press_tie_bars_front": 45})).unwrap().unwrap();
        let (reply, notes) = check(&p, &mold([60.0, 50.0, 40.0], 1.0, 1.0));
        assert_eq!(verdict(&reply), "does not fit the sizes typed in");
        assert_eq!(notes, ["the press typed in: the mold's narrower side, 50 mm, doesn't pass between the tie bars: the widest gap is 45 mm"]);
        let (reply, _) = check(&p, &mold([60.0, 40.0, 40.0], 1.0, 1.0));
        assert_eq!(verdict(&reply), "fits the sizes typed in");
    }

    #[test]
    fn the_opening_counts_what_the_angle_pins_need() {
        // The review's case: a 13 mm stroke, and an angle pin needing 16.358 mm.
        let p = read(&json!({"press": "typed", "press_stroke": 13})).unwrap().unwrap();
        let m = Mold { part_height: 10.0, pins_opening: 16.358, ..mold([60.0, 50.0, 40.0], 1.0, 1.0) };
        let (reply, notes) = check(&p, &m);
        assert_eq!(verdict(&reply), "does not fit the sizes typed in");
        let opening = reply["checks"].as_array().unwrap().iter().find(|c| c["check"] == "opening").unwrap().clone();
        assert_eq!(opening["mold"], json!(16.358));
        assert_eq!(
            notes,
            ["the press typed in: it opens 13 mm, less than the 16.358 mm an angle pin needs to draw its side action clear: a steeper angle pin, or a press that opens further"]
        );
        // No side action: the part's height, as before.
        assert_eq!(verdict(&check(&p, &Mold { pins_opening: 0.0, ..m }).0), "fits the sizes typed in");
        let (_, notes) = check(&p, &Mold { part_height: 14.0, pins_opening: 0.0, ..m });
        assert_eq!(notes, ["the press typed in: it opens 13 mm, less than the part is high, 14 mm: the part can't come out"]);
    }

    #[test]
    fn every_check_allows_for_rounding() {
        assert!(within(1.0005, 1.0) && !within(1.002, 1.0));
        // The review's case: 40.05 mm in a press taking 40.45 to 40.46 mm: 0.4 mm brings it to 40.45.
        let n = riser(40.05, 40.45, Some(40.46));
        assert!(n.ends_with("put a riser of 0.4 mm under it (higher, and the mold is more than the 40.46 mm it takes)"), "{n}");
        let n = riser(40.0, 41.0, None);
        assert!(n.ends_with("put a riser of at least 1 mm under it"), "{n}");
        // A mold a rounding over (or under) each typed size still fits.
        let p = read(&json!({
            "press": "typed", "press_mold_length": 100, "press_mold_width": 90, "press_tie_bars_across": 90,
            "press_min_height": 40.1, "press_max_height": 40.3, "press_stroke": 20.1, "press_shot": 2.1, "press_clamp": 5.3
        }))
        .unwrap()
        .unwrap();
        let e = 0.0004;
        let m = Mold { size: [100.0 + e, 90.0 + e, 40.1 - e], in_parting: false, bottom: 0.0, part_height: 20.1 + e, pins_opening: 0.0, shot_cm3: 2.1 + e, clamp_kn: 5.3 + e };
        let (reply, notes) = check(&p, &m);
        assert_eq!(verdict(&reply), "fits the sizes typed in", "{notes:?}");
        assert_eq!(reply["checks"].as_array().unwrap().len(), 7);
        let (_, notes) = check(&p, &Mold { size: [100.0, 90.0, 40.3 + e], pins_opening: 20.1 + e, ..m });
        assert!(notes.is_empty(), "{notes:?}");
        // The vise press's box, a rounding over.
        let b = listed("galomb-b-100").unwrap().largest.unwrap();
        let (reply, _) = check(&listed("galomb-b-100").unwrap(), &mold([b[0] + e, b[1] + e, b[2] + e], 1.0, 1.0));
        assert_eq!(reply["checks"][0]["ok"], true);
        // Gaps a rounding apart are one gap, and a least height a rounding over the most is no error.
        let p = read(&json!({"press": "typed", "press_tie_bars_across": 30, "press_tie_bars_front": 30.0004})).unwrap().unwrap();
        let (_, notes) = check(&p, &mold([60.0, 50.0, 40.0], 1.0, 1.0));
        assert!(notes[0].ends_with("the gap is 30 mm"), "{notes:?}");
        assert!(read(&json!({"press": "typed", "press_min_height": 50.0004, "press_max_height": 50})).is_ok());
    }

    #[test]
    fn a_lone_second_dimension_stays_in_its_slot() {
        let p = read(&json!({"press": "typed", "press_tie_bars_front": 60})).unwrap().unwrap();
        let (reply, _) = check(&p, &mold([80.0, 50.0, 40.0], 1.0, 1.0));
        assert_eq!(reply["checks"][0]["press"], json!([null, 60.0]));
        assert_eq!(verdict(&reply), "fits the sizes typed in");
        let p = read(&json!({"press": "typed", "press_tie_bars_across": 60})).unwrap().unwrap();
        assert_eq!(check(&p, &mold([80.0, 50.0, 40.0], 1.0, 1.0)).0["checks"][0]["press"], json!([60.0, null]));
        let p = read(&json!({"press": "typed", "press_mold_width": 70})).unwrap().unwrap();
        let (reply, notes) = check(&p, &mold([80.0, 75.0, 40.0], 1.0, 1.0));
        assert_eq!(reply["checks"][0]["press"], json!([null, 70.0]));
        assert_eq!(notes, ["the press typed in: the mold is 75 x 80 mm across, more than the any x 70 mm it takes"]);
        assert_eq!(verdict(&check(&p, &mold([300.0, 70.0, 40.0], 1.0, 1.0)).0), "fits the sizes typed in");
        let p = read(&json!({"press": "typed", "press_mold_length": 70})).unwrap().unwrap();
        assert_eq!(check(&p, &mold([60.0, 50.0, 40.0], 1.0, 1.0)).0["checks"][0]["press"], json!([70.0, null]));
    }

    #[test]
    fn no_press_is_none_and_a_wrong_one_is_refused() {
        assert_eq!(read(&json!({})).unwrap(), None);
        assert_eq!(read(&json!({"press": "none", "press_shot": 3})).unwrap(), None);
        assert!(read(&json!({"press": "a-big-one"})).is_err());
        assert!(read(&json!({"press": "typed", "press_min_height": 100, "press_max_height": 50})).is_err());
        assert!(read(&json!({"press": "typed", "press_stroke": -1})).is_err());
    }
}
