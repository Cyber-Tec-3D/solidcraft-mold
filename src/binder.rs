//! The sand core's binder: which sodium silicate for the way the core is hardened, the amounts to
//! weigh, and the job sheet with its safety lines. Text and a sum, no host calls.
//!
//! Numbers are from US Navy, Molder 3 & 2, NAVPERS 10584-C (1969), by printed page. Our own choices
//! and one user's experience are marked so in the text. `docs/sand-core-binder.md` is the help page.

use serde_json::{Value, json};

/// Sand weighed beyond what fills the core box, per cent: some stays in the tub, some is struck off
/// the box. Our choice.
const SPARE_PERCENT: f64 = 10.0;
/// The default weight of packed sand, g/cm³. Our choice, the same as the sand frames'.
pub const SAND_DENSITY: f64 = 1.6;
/// Parts of sodium silicate to 100 of sand, by weight (p. 216).
const ALUMINUM_PARTS: f64 = 3.0;
const BRASS_PARTS: f64 = 4.5;
/// Rounding in the sum, in grams, that does not push an amount up to the next step.
const ROUNDING_G: f64 = 1e-6;

/// How the core is hardened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hardening {
    Co2,
    Air,
}

impl Hardening {
    pub fn read(key: &str) -> Option<Self> {
        match key {
            "co2" => Some(Hardening::Co2),
            "air" => Some(Hardening::Air),
            _ => None,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Hardening::Co2 => "co2",
            Hardening::Air => "air",
        }
    }
}

/// What to weigh, in grams, the spare included.
#[derive(Debug, PartialEq)]
pub struct Amounts {
    /// Rounded up to a whole gram.
    pub sand: f64,
    /// For that sand, rounded up to a tenth.
    pub aluminum: f64,
    pub brass: f64,
}

/// The amounts for a core of `core_cm3`, with sand that weighs `density` g/cm³ when packed.
pub fn amounts(core_cm3: f64, density: f64) -> Amounts {
    let up = |g: f64, per_gram: f64| ((g - ROUNDING_G) * per_gram).ceil() / per_gram;
    let sand = up(core_cm3 * density * (100.0 + SPARE_PERCENT) / 100.0, 1.0);
    let silicate = |parts: f64| up(sand * parts / 100.0, 10.0);
    Amounts { sand, aluminum: silicate(ALUMINUM_PARTS), brass: silicate(BRASS_PARTS) }
}

/// What the reply says of the binder.
pub struct Sheet {
    pub figures: Value,
    /// The job sheet, line by line, the safety lines first.
    pub lines: Vec<String>,
    /// The short form, for the reply's notes.
    pub note: String,
}

/// `slender` is how many times as long as it is thick the core is between its prints.
pub fn sheet(core_cm3: f64, density: f64, hardening: Hardening, slender: f64, vent: bool) -> Sheet {
    let a = amounts(core_cm3, density);
    let weigh = format!("{} g of sand, and {:.1} g of sodium silicate for aluminum or {:.1} g for brass or bronze", a.sand, a.aluminum, a.brass);
    let (buy, short) = match hardening {
        Hardening::Co2 => (
            "Binder: sodium silicate sold as a CO2 core binder, with a silica to soda ratio near 2 to 1 (1.9 to 1 is satisfactory, p. 215). Type N or plain water glass is not suitable: at about 3.25 to 1 it generally does not set while the gas is on (pp. 215-216). If that is what you have, choose air dried",
            "for CO2 use sodium silicate with a ratio near 2 to 1, not Type N or plain water glass",
        ),
        Hardening::Air => (
            "Binder: sodium silicate of any grade, Type N too, left overnight in a dry place. This is from one user's experience, not a cited rule",
            "sodium silicate of any grade, left overnight in a dry place, worked for one user (not a cited rule)",
        ),
    };
    let grade = match hardening {
        Hardening::Co2 => "The amounts were written for the 1.9 to 1 grade",
        Hardening::Air => "The amounts were written for the 1.9 to 1 grade and CO2, and there is no source for another grade dried in the air: judge by the test core",
    };
    let harden = match hardening {
        Hardening::Co2 => "Pack the core box, then gas the core as the data sheet of your own binder says",
        Hardening::Air => "Pack the core box, then leave the core overnight in a dry place",
    };
    let vented = if vent { "this core has its vent channel" } else { "the Vent channel setting makes one" };
    let lines = vec![
        "SAFETY. Fine silica dust damages the lungs: wear a proper respirator when you handle dry sand, break out a core or clean up".into(),
        "SAFETY. Sodium silicate is alkaline: wear gloves and eye protection".into(),
        "SAFETY. Do not mix or store sodium silicate in aluminum, galvanized or tinned containers: it gives off hydrogen, which can explode (from a maker's safety data sheet)".into(),
        match hardening {
            Hardening::Co2 => "SAFETY. CO2 can displace the air in a closed room: use it outside or with strong ventilation".into(),
            Hardening::Air => "SAFETY. If you use CO2 after all, it can displace the air in a closed room".into(),
        },
        "SAFETY. A damp core can make molten metal erupt: if you are not sure that it is dry right through, do not pour".into(),
        buy.into(),
        format!("Weigh: {weigh}. That is 100 parts of sand to {ALUMINUM_PARTS:.1} or {BRASS_PARTS:.1} by weight (p. 216), with {SPARE_PERCENT}% spare (our choice) and sand at {density} g/cm³ packed (weigh your own). {grade}. They are for mixing by machine: mixing by hand takes more binder (p. 214). The data sheet of your own binder wins"),
        "Sand: clean and cold, with no clay and less than 1/2 percent moisture. More moisture makes a weak core, and warm sand hardens too early. Finer sand gives a smoother surface (p. 215)".into(),
        "Mix: 2 to 4 minutes, only what you need, and keep it covered. If it gets hot, throw it away (p. 216)".into(),
        "Sugar syrup in the binder helps the core break up after casting (p. 216). The manual gives no amount, so buy a binder that already has it. When you pour, the sugar can form carbon monoxide, a poisonous gas: pour outside or with strong ventilation".into(),
        harden.into(),
        "Make a small test core first, and harden it the same way".into(),
        format!("A long or thin core needs a wire or rod through it for strength (p. 213) and a vent (p. 218): this one is {slender} times as long as it is thick between its prints, and {vented}"),
        "Pages are of US Navy, Molder 3 & 2, NAVPERS 10584-C (1969). The help page, docs/sand-core-binder.md, has the other sources and more on safety".into(),
    ];
    Sheet {
        figures: json!({
            "hardening": hardening.key(),
            "sand_g": a.sand,
            "silicate_g": {"aluminum": a.aluminum, "brass_or_bronze": a.brass},
            "sand_density": density,
            "spare_percent": SPARE_PERCENT,
        }),
        lines,
        note: format!("to make the core, weigh {weigh} (spare included); {short}. Read the job sheet first: silica dust, sodium silicate, CO2 and a damp core are dangerous"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A core 25 mm across and 100 mm long, as on the help page: 49.09 cm³ x 1.6 x 1.1 = 86.39 g, so
    /// 87 g of sand. 87 x 3 / 100 = 2.61 and 87 x 4.5 / 100 = 3.915.
    #[test]
    fn the_help_pages_example_by_hand() {
        let core = std::f64::consts::PI * 1.25 * 1.25 * 10.0;
        assert_eq!(amounts(core, 1.6), Amounts { sand: 87.0, aluminum: 2.7, brass: 4.0 });
    }

    #[test]
    fn an_exact_amount_is_not_rounded_up() {
        // 625 x 1.6 x 1.1 = 1100; 100 x 1.6 x 1.1 comes out a hair over 176.
        assert_eq!(amounts(625.0, 1.6), Amounts { sand: 1100.0, aluminum: 33.0, brass: 49.5 });
        assert_eq!(amounts(100.0, 1.6).sand, 176.0);
        // 200 x 1.5 x 1.1 = 330.
        assert_eq!(amounts(200.0, 1.5), Amounts { sand: 330.0, aluminum: 9.9, brass: 14.9 });
    }

    #[test]
    fn each_way_of_hardening_names_its_binder_and_both_carry_the_safety_lines() {
        let text = |h| sheet(50.0, 1.6, h, 4.0, false).lines.join("\n");
        let (co2, air) = (text(Hardening::Co2), text(Hardening::Air));
        assert!(co2.contains("near 2 to 1") && co2.contains("Type N or plain water glass is not suitable"), "{co2}");
        assert!(air.contains("Type N too") && air.contains("one user's experience, not a cited rule"), "{air}");
        assert!(air.contains("no source for another grade"), "{air}");
        for sheet in [co2, air] {
            for must in ["silica dust", "respirator", "gloves and eye protection", "displace the air", "molten metal erupt", "1.9 to 1", "by hand takes more binder", "hydrogen", "carbon monoxide", "Pack the core box", "test core", "wire or rod"] {
                assert!(sheet.contains(must), "{must}: {sheet}");
            }
        }
    }
}
