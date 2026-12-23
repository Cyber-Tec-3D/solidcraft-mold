//! Color amounts: how much resin, and how much mica, dye or metal powder, for a set of pieces
//! cast from the part. A job sheet only: the run measures the part's volume and changes nothing.
//! `docs/color-and-release.md` is the help page; every number here names its source, and the
//! data sheet of the user's own resin and color wins over all of them.
//!
//! Sources (all opened and read):
//! - TotalBoat, Mica Powder technical data sheet, October 20, 2025, p. 1 (mica coverage, when to
//!   add it, too much).
//! - Just Resin, Art Resin epoxy technical data sheet, 2021, pp. 1-2 (densities, mix ratio, the
//!   most pigment, paste and ink it allows).
//! - Douglas and Sturgess, Cold Casting With Atomized Metal Powders, pp. 1-2 (metal to resin by
//!   weight, copper and polyester, the brushed coat).
//! - Bohnart, Welding: Principles and Practices (2018), Table A-13, p. 1069 (metal densities).
//! - Douglas and Sturgess, Luster Pigments safety data sheet, p. 5; Royal Metal Powders, brass
//!   powder safety data sheet, p. 2; Smooth-On, Aluminum Powder safety data sheet, pp. 2-3.

use crate::casting::{num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, step};
use crate::invalid;
use serde_json::{Value, json};

/// One US fluid ounce, mL (a definition, not a measurement).
const FL_OZ_ML: f64 = 29.5735;

/// 1 g of mica "can color up to as much as 6-10 fl. oz. of mixed epoxy (depending on the desired
/// opacity)" (TotalBoat, Mica Powder technical data sheet, p. 1).
pub const MICA_FL_OZ_PER_G: (f64, f64) = (6.0, 10.0);

/// The most color Art Resin allows, in per cent: pigment pastes, inks and glitters under 10, pigment
/// powders under 20 (Just Resin, Art Resin technical data sheet, p. 2). The sheet does not say of
/// what; the job sheet takes it of the resin's weight.
pub const DYE_PASTE_INK_MAX_PERCENT: f64 = 10.0;
pub const DYE_POWDER_MAX_PERCENT: f64 = 20.0;

/// The default resin density, g/cm³: Art Resin's part A is 1.12 to 1.15 and part B 0.96 to 0.98,
/// mixed 100 to 50 by volume (Just Resin, Art Resin technical data sheet, p. 1). The middles, mixed
/// 2 to 1: (2 x 1.135 + 0.97) / 3 = 1.08.
pub const RESIN_DENSITY: f64 = 1.08;

/// Extra for what stays in the cup, per cent. Our choice, not a maker's.
pub const EXTRA_PERCENT: f64 = 10.0;

/// Under this many grams, a scale that reads in whole grams can't weigh the amount.
const WHOLE_GRAM: f64 = 1.0;

/// Under this many grams, a scale that reads 0.01 g can't weigh the amount either.
const CENTIGRAM: f64 = 0.01;

/// Under this many grams, a scale that reads 0.001 g can't weigh the amount either.
const MILLIGRAM: f64 = 0.001;

/// Under this many grams, not even a scale that reads 0.0001 g can.
const TENTH_MILLIGRAM: f64 = 0.0001;

/// A metal powder for cold casting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metal {
    pub key: &'static str,
    pub name: &'static str,
    /// Parts of metal powder to 1 of resin, by weight (Douglas and Sturgess, pp. 1-2).
    pub ratio: f64,
    /// The solid metal's density, g/cm³ (Bohnart, Table A-13, p. 1069), or 0 where that table has
    /// none and the user gives it from the powder's data sheet.
    pub density: f64,
}

/// The metals of the Douglas and Sturgess loading table, with Bohnart's density where it has one:
/// brass as 70 copper 30 zinc, bronze as 90 copper 10 tin, steel as open-hearth steel.
pub const METALS: [Metal; 8] = [
    Metal { key: "aluminum", name: "aluminum", ratio: 1.0, density: 2.7 },
    Metal { key: "brass", name: "brass", ratio: 2.0, density: 8.44 },
    Metal { key: "bronze", name: "bronze", ratio: 2.0, density: 8.78 },
    Metal { key: "copper", name: "copper", ratio: 2.0, density: 8.89 },
    Metal { key: "nickel-silver", name: "nickel silver", ratio: 2.0, density: 0.0 },
    Metal { key: "stainless", name: "stainless steel", ratio: 2.0, density: 0.0 },
    Metal { key: "steel", name: "steel", ratio: 1.5, density: 7.8 },
    Metal { key: "zinc", name: "zinc", ratio: 2.0, density: 7.19 },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Color {
    None,
    Mica,
    Dye,
    Metal(Metal),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resin {
    Epoxy,
    Polyester,
    Other,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub pieces: u32,
    pub extra_percent: f64,
    pub color: Color,
    pub resin: Resin,
    pub resin_density: f64,
    /// The metal's density, g/cm³; 0 takes the table's.
    pub metal_density: f64,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let pieces = num(p, "pieces", 1.0);
        if !(pieces.is_finite() && pieces >= 1.0 && pieces.fract() == 0.0 && pieces <= 10_000.0) {
            return Err(invalid("pieces", "give a whole number of pieces, 1 or more"));
        }
        let extra_percent = num(p, "extra_percent", EXTRA_PERCENT);
        if !(extra_percent.is_finite() && (0.0..=100.0).contains(&extra_percent)) {
            return Err(invalid("extra_percent", "give 0 to 100 per cent"));
        }
        let metal_density = num(p, "metal_density", 0.0);
        if !(metal_density.is_finite() && metal_density >= 0.0) {
            return Err(invalid("metal_density", "give the metal's density in g/cm³, or 0 for the table's"));
        }
        let color = match p.get("color").and_then(Value::as_str).unwrap_or("mica") {
            "none" => Color::None,
            "mica" => Color::Mica,
            "dye" => Color::Dye,
            "metal" => {
                let key = p.get("metal").and_then(Value::as_str).unwrap_or("brass");
                let metal = METALS.iter().find(|m| m.key == key).ok_or_else(|| invalid("metal", format!("`{key}` is not a metal on the list")))?;
                Color::Metal(*metal)
            }
            other => return Err(invalid("color", format!("`{other}` is not none, mica, dye or metal"))),
        };
        let resin = match p.get("resin").and_then(Value::as_str).unwrap_or("epoxy") {
            "epoxy" => Resin::Epoxy,
            "polyester" => Resin::Polyester,
            "other" => Resin::Other,
            other => return Err(invalid("resin", format!("`{other}` is not epoxy, polyester or other"))),
        };
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            pieces: pieces as u32,
            extra_percent,
            color,
            resin,
            resin_density: positive(p, "resin_density", RESIN_DENSITY)?,
            metal_density,
        })
    }
}

/// The volume to mix, cm³: the pieces and the extra.
pub fn pour_volume(piece_cm3: f64, pieces: u32, extra_percent: f64) -> f64 {
    piece_cm3 * f64::from(pieces) * (1.0 + extra_percent / 100.0)
}

/// Grams of mica to start with for `volume` cm³ of mixed resin, as (least, most).
pub fn mica_grams(volume: f64) -> (f64, f64) {
    (volume / (MICA_FL_OZ_PER_G.1 * FL_OZ_ML), volume / (MICA_FL_OZ_PER_G.0 * FL_OZ_ML))
}

/// A metal powder mix, by weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MetalMix {
    pub resin_g: f64,
    pub metal_g: f64,
}

/// What fills `volume` cm³ with `ratio` parts of metal powder to 1 of resin by weight, from the
/// two densities in g/cm³ (the metal's own, not the loose powder's). The powder takes up room, so
/// there is less resin than the volume alone would hold. Thickener and trapped air are left out.
pub fn metal_mix(volume: f64, ratio: f64, resin_density: f64, metal_density: f64) -> MetalMix {
    // 1 g of resin and `ratio` g of metal take up this much.
    let resin_g = volume / (1.0 / resin_density + ratio / metal_density);
    MetalMix { resin_g, metal_g: ratio * resin_g }
}

/// Decimals for the job sheet: whole grams from 100 g, 1 from 10 g, 2 from 0.1 g; under 0.1 g in
/// milligrams, 1 decimal under 10 mg, and under 1 mg two significant figures, so a speck never
/// reads 0.0.
fn shown(g: f64) -> (f64, usize, &'static str) {
    if g >= 100.0 {
        (g, 0, "g")
    } else if g >= 10.0 {
        (g, 1, "g")
    } else if g >= 0.1 {
        (g, 2, "g")
    } else if g >= 0.01 {
        (g * 1000.0, 0, "mg")
    } else if g >= MILLIGRAM || g <= 0.0 {
        (g * 1000.0, 1, "mg")
    } else {
        let mg = g * 1000.0;
        (mg, (1 - mg.log10().floor() as i32).clamp(1, 9) as usize, "mg")
    }
}

/// Grams for the job sheet, rounded to the nearest.
fn grams(g: f64) -> String {
    let (v, d, unit) = shown(g);
    format!("{v:.d$} {unit}")
}

/// A limit the amount must stay under, rounded down so the figure shown is under it too.
fn under(g: f64) -> String {
    let (v, d, unit) = shown(g);
    let scale = 10f64.powi(d as i32);
    // The small nudge keeps an exact limit (10.8) from flooring to the figure below it.
    let v = (v * scale + 1e-9).floor() / scale;
    format!("under {v:.d$} {unit}")
}

/// Decimal places for grams in the reply: to 0.1 mg, and under 1 mg to three significant figures,
/// so a speck is never 0.
fn places(x: f64) -> i32 {
    if x >= MILLIGRAM || x <= 0.0 { 4 } else { (2 - x.log10().floor() as i32).clamp(4, 12) }
}

/// Grams in the reply, rounded to the nearest.
fn round4(x: f64) -> f64 {
    let scale = 10f64.powi(places(x));
    (x * scale).round() / scale
}

/// A limit in the reply, rounded down.
fn floor4(x: f64) -> f64 {
    let scale = 10f64.powi(places(x));
    (x * scale + 1e-9).floor() / scale
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The note for an amount too small to weigh on the usual scales.
fn small(g: f64) -> Option<String> {
    if g < TENTH_MILLIGRAM {
        Some(format!(
            "{} is too little for any scale, even one that reads 0.0001 g: mix a bigger batch (no more than your resin's maker allows at once), colored to the same share, and pour only what you need",
            grams(g)
        ))
    } else if g < MILLIGRAM {
        Some(format!(
            "{} is too little even for a scale that reads 0.001 g: use one that reads 0.0001 g, or mix a bigger batch (no more than your resin's maker allows at once) and pour only what you need",
            grams(g)
        ))
    } else if g < CENTIGRAM {
        Some(format!(
            "{} is too little even for a scale that reads 0.01 g: use one that reads 0.001 g, or mix a bigger batch (no more than your resin's maker allows at once) and pour only what you need",
            grams(g)
        ))
    } else if g < WHOLE_GRAM {
        Some(format!("{} is too little for a scale that reads in whole grams: use one that reads 0.01 g", grams(g)))
    } else {
        None
    }
}

/// The job sheet for `piece_cm3` per piece: the reply's figures and notes. Refuses a metal with no
/// density, so no amount is given without one.
pub fn sheet(piece_cm3: f64, o: &Options) -> Result<Value, PluginError> {
    let volume = pour_volume(piece_cm3, o.pieces, o.extra_percent);
    let resin_g = volume * o.resin_density;
    let pieces = if o.pieces == 1 { "1 piece".to_string() } else { format!("{} pieces", o.pieces) };
    let mut notes = vec![format!(
        "{pieces} of {:.2} cm³, with {}% extra for what stays in the cup (our choice): {:.1} cm³ to mix",
        piece_cm3, o.extra_percent, volume
    )];
    let mut result = json!({
        "pieces": o.pieces,
        "piece_cm3": round2(piece_cm3),
        "extra_percent": o.extra_percent,
        "mix_cm3": round2(volume),
        "resin_density": o.resin_density,
    });
    let headline;
    match o.color {
        Color::None => {
            result["resin_g"] = json!(round2(resin_g));
            headline = format!("mix {} of resin", grams(resin_g));
            notes.push(format!("resin: {} at {} g/cm³", grams(resin_g), o.resin_density));
            notes.extend(small(resin_g));
        }
        Color::Mica => {
            let (least, most) = mica_grams(volume);
            result["resin_g"] = json!(round2(resin_g));
            result["mica_g"] = json!([round4(least), round4(most)]);
            // The source's ratio as a share of the resin's weight.
            let share = |g: f64| 100.0 * g / resin_g;
            headline = format!("mix {} of resin with {} to {} of mica", grams(resin_g), grams(least), grams(most));
            notes.push(format!(
                "mica: 1 g colors 6 to 10 fl oz ({:.0} to {:.0} mL) of mixed epoxy, so {} to {} here{}, about {:.1} to {:.1}% of the resin's weight (TotalBoat Mica Powder data sheet, p. 1). Start with the least and add a little at a time: far too much can weaken the resin, and some resins may not cure properly",
                MICA_FL_OZ_PER_G.0 * FL_OZ_ML, MICA_FL_OZ_PER_G.1 * FL_OZ_ML, grams(least), grams(most), if o.resin == Resin::Epoxy { "" } else { " as for epoxy" }, share(least), share(most)
            ));
            notes.extend(small(least));
            notes.push(
                "stir until there are no clumps: clumps can disturb the cure. In thin or slow resin, added too soon, mica can sink to the bottom (TotalBoat, p. 1)".into(),
            );
            notes.push(match o.resin {
                Resin::Epoxy => "epoxy: mix the resin and hardener first, then add the mica (TotalBoat, p. 1)".into(),
                Resin::Polyester => "polyester: add the mica to the resin before the catalyst (TotalBoat, p. 1)".into(),
                Resin::Other => "when to add the mica: see your resin's instructions".into(),
            });
        }
        Color::Dye => {
            let paste = resin_g * DYE_PASTE_INK_MAX_PERCENT / 100.0;
            let powder = resin_g * DYE_POWDER_MAX_PERCENT / 100.0;
            result["resin_g"] = json!(round2(resin_g));
            // Strict limits ("under"), so the reply's figures are rounded down.
            result["dye_max_g"] = json!({"paste_ink_glitter": floor4(paste), "powder": floor4(powder)});
            headline = format!("mix {} of resin; dye or paste: follow its maker, {}", grams(resin_g), under(paste));
            notes.push(format!(
                "dye, ink or pigment paste: follow its maker. As a ceiling, one epoxy sheet allows under {}% pastes, inks and glitters and under {}% pigment powders, for its own pigments (Just Resin, Art Resin data sheet, p. 2): taken of the resin's weight, {} and {} here. Other resins differ: see your resin's instructions",
                DYE_PASTE_INK_MAX_PERCENT, DYE_POWDER_MAX_PERCENT, under(paste), under(powder)
            ));
            notes.extend(small(paste.min(resin_g)));
            notes.push("only use colors made for your resin, and test a small amount first".into());
        }
        Color::Metal(m) => {
            let density = if o.metal_density > 0.0 { o.metal_density } else { m.density };
            if density <= 0.0 {
                return Err(invalid(
                    "metal_density",
                    format!("this tool has no density for {}: give the powder's density in g/cm³ from its data sheet", m.name),
                ));
            }
            let mix = metal_mix(volume, m.ratio, o.resin_density, density);
            result["resin_g"] = json!(round2(mix.resin_g));
            result["metal_g"] = json!(round2(mix.metal_g));
            result["metal"] = json!(m.key);
            result["metal_ratio"] = json!(m.ratio);
            result["metal_density"] = json!(density);
            let ratio = if m.ratio.fract() == 0.0 { format!("{}", m.ratio) } else { format!("{:.1}", m.ratio) };
            headline = format!("mix {} of resin with {} of {} powder", grams(mix.resin_g), grams(mix.metal_g), m.name);
            let density_from = if o.metal_density > 0.0 { "yours".to_string() } else { "Bohnart, Welding: Principles and Practices, Table A-13, p. 1069".to_string() };
            notes.push(format!(
                "{}: {} parts metal powder to 1 of resin by weight (Douglas and Sturgess, Cold Casting With Atomized Metal Powders, pp. 1-2): {} of resin and {} of powder fill the pieces solid. The powder takes up room, so there is less resin than the volume alone would hold: resin {} g/cm³, {} {} g/cm³ ({density_from})",
                m.name, ratio, grams(mix.resin_g), grams(mix.metal_g), o.resin_density, m.name, density
            ));
            notes.extend(small(mix.metal_g.min(mix.resin_g)));
            notes.push(
                "only the surface needs metal: brush a thin coat of the mix, thickened to about thin yogurt, into the mold, and fill the rest with cheaper resin and filler; that takes far less metal. Very small pieces can be cast solid. After curing, rub with steel wool to show the metal (Douglas and Sturgess, p. 2)".into(),
            );
            notes.push("use atomized metal powder: bronzing powder (flat flakes) and mica do not work for cold casting (Douglas and Sturgess, p. 1)".into());
            if m.key == "copper" && o.resin != Resin::Epoxy {
                notes.insert(0, "copper powder can make polyester cure too fast to work with: use epoxy (Douglas and Sturgess, p. 1)".into());
            }
        }
    }
    let mut safety = vec!["the data sheet of your own resin and color wins over these numbers; test a small amount first".to_string()];
    match o.color {
        Color::Mica | Color::Dye => safety.push(
            "do not breathe powder: wear a dust mask or respirator when there is dust (Luster Pigments safety data sheet, p. 5)".into(),
        ),
        Color::Metal(m) => {
            safety.push("do not breathe metal dust: wear a dust mask or respirator and safety glasses (brass powder safety data sheet, p. 2); also when rubbing with steel wool (Smooth-On XTC-3D technical bulletin, p. 2)".into());
            if m.key == "aluminum" {
                safety.push("aluminum powder is a flammable solid and reacts with water: keep it dry, away from heat, sparks and flames; in a fire use dry sand or dry chemical, never water or CO2 (Smooth-On Aluminum Powder safety data sheet, pp. 2-3; New Jersey Department of Health fact sheet on aluminum, p. 6)".into());
            }
        }
        Color::None => {}
    }
    safety.push("curing resin gets hot: mix no more at once than the resin's maker allows (Smooth-On XTC-3D technical bulletin, pp. 1-2)".into());
    notes.extend(safety);
    let summary = format!("For {pieces} ({:.1} cm³ with the extra): {headline}.", volume);
    // The figures sit at the top of the reply, as in the other entries.
    result["summary"] = json!(summary);
    result["notes"] = json!(notes);
    Ok(result)
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];
    step(0.0, "Measuring the part")?;
    let (_, _, volume_mm3) = host::solid_box(part)?;
    let mut reply = sheet(volume_mm3 / 1000.0, o)?;
    reply["part"] = json!(part);
    reply["host_calls"] = json!(host::calls());
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.001
    }

    fn options(p: Value) -> Options {
        Options::read(&p).unwrap()
    }

    #[test]
    fn a_gram_of_mica_colors_6_to_10_fl_oz() {
        let (least, most) = mica_grams(10.0 * FL_OZ_ML * 3.0);
        assert!(near(least, 3.0) && near(most, 5.0), "{least} {most}");
    }

    #[test]
    fn the_metal_powder_takes_the_place_of_some_resin() {
        // Round numbers: 10 g of resin take 10 cm³ and 20 g of metal take 2.5 cm³.
        let m = metal_mix(12.5, 2.0, 1.0, 8.0);
        assert!(near(m.resin_g, 10.0) && near(m.metal_g, 20.0), "{m:?}");
        // Brass, 2 to 1: 4.7 / (1 / 1.08 + 2 / 8.44) = 4.7 / 1.16290 = 4.0416.
        let m = metal_mix(4.7, 2.0, 1.08, 8.44);
        assert!(near(m.resin_g, 4.0416) && near(m.metal_g, 8.0833), "{m:?}");
    }

    #[test]
    fn the_volume_counts_every_piece_and_the_extra() {
        assert!(near(pour_volume(4.7, 12, 10.0), 62.04));
        assert!(near(pour_volume(4.7, 1, 0.0), 4.7));
    }

    #[test]
    fn twelve_checkers_pieces_in_brass() {
        let o = options(json!({"pieces": 12, "color": "metal", "metal": "brass"}));
        let s = sheet(4.7, &o).unwrap();
        // 62.04 / (1 / 1.08 + 2 / 8.44) = 53.349.
        assert_eq!(s["resin_g"], json!(53.35));
        assert_eq!(s["metal_g"], json!(106.7));
        assert!(s["summary"].as_str().unwrap().contains("53.3 g of resin with 107 g of brass powder"), "{}", s["summary"]);
    }

    #[test]
    fn one_piece_of_mica_is_too_little_to_weigh() {
        let s = sheet(4.7, &options(json!({}))).unwrap();
        let notes = s["notes"].to_string();
        assert!(notes.contains("too little for a scale that reads in whole grams"), "{notes}");
        assert!(notes.contains("TotalBoat"));
        assert!(notes.contains("dust mask"));
        assert!(notes.contains("mix the resin and hardener first") && !notes.contains("as for epoxy"));
        let polyester = sheet(4.7, &options(json!({"resin": "polyester"}))).unwrap()["notes"].to_string();
        assert!(polyester.contains("here as for epoxy"), "{polyester}");
        // 5.17 cm³: 5.17 / 295.7 to 5.17 / 177.4.
        assert_eq!(s["mica_g"], json!([0.0175, 0.0291]));
        assert!(s["summary"].as_str().unwrap().contains("17 mg to 29 mg of mica"), "{}", s["summary"]);
    }

    /// An 8 mm cube: 0.512 cm³, 0.5632 cm³ with the extra, 0.608 g of resin.
    const CUBE_8MM: f64 = 0.512;

    #[test]
    fn a_speck_of_mica_is_shown_in_milligrams_with_the_scale_to_use() {
        let s = sheet(CUBE_8MM, &options(json!({}))).unwrap();
        // 0.5632 / 295.7 = 0.0019 g and 0.5632 / 177.4 = 0.0032 g.
        assert_eq!(s["mica_g"], json!([0.0019, 0.0032]));
        let summary = s["summary"].as_str().unwrap();
        assert!(summary.contains("1.9 mg to 3.2 mg of mica") && !summary.contains("0.00 g"), "{summary}");
        assert!(s["notes"].to_string().contains("reads 0.001 g"), "{}", s["notes"]);
    }

    #[test]
    fn under_a_milligram_keeps_two_figures_and_names_a_finer_scale() {
        // A 4 mm cube: 0.064 cm³, 0.0704 with the extra: 0.0704 / 295.7 = 0.238 mg, / 177.4 = 0.397 mg.
        let s = sheet(0.064, &options(json!({}))).unwrap();
        assert_eq!(s["mica_g"], json!([0.000238, 0.000397]));
        let summary = s["summary"].as_str().unwrap();
        assert!(summary.contains("0.24 mg to 0.40 mg of mica"), "{summary}");
        let notes = s["notes"].to_string();
        assert!(notes.contains("use one that reads 0.0001 g") && !notes.contains("use one that reads 0.001 g"), "{notes}");
        // A 2 mm cube: 0.0088 cm³: 0.0298 mg to 0.0496 mg, too little for any scale.
        let s = sheet(0.008, &options(json!({}))).unwrap();
        assert_eq!(s["mica_g"], json!([0.0000298, 0.0000496]));
        let summary = s["summary"].as_str().unwrap();
        assert!(summary.contains("0.030 mg to 0.050 mg of mica") && !summary.contains(" 0.0 mg"), "{summary}");
        assert!(s["notes"].to_string().contains("too little for any scale"), "{}", s["notes"]);
        assert!(under(0.00009999) == "under 0.099 mg" && grams(0.0) == "0.0 mg");
    }

    #[test]
    fn the_dye_ceiling_is_rounded_down_and_strict() {
        // One checkers piece: 5.17 cm³, 5.58 g of resin; under 10% is under 0.558 g.
        let s = sheet(4.7, &options(json!({"color": "dye"}))).unwrap();
        let summary = s["summary"].as_str().unwrap();
        assert!(summary.contains("under 0.55 g") && !summary.contains("at most"), "{summary}");
        assert_eq!(s["dye_max_g"]["paste_ink_glitter"], json!(0.5583));
        assert!(under(10.8) == "under 10.8 g" && under(0.0608) == "under 60 mg" && under(0.00199) == "under 1.9 mg");
    }

    #[test]
    fn a_small_pour_says_what_scale_weighs_it() {
        for color in ["none", "dye"] {
            let s = sheet(CUBE_8MM, &options(json!({"color": color}))).unwrap();
            assert!(s["notes"].to_string().contains("use one that reads 0.01 g"), "{color}: {}", s["notes"]);
        }
    }

    #[test]
    fn the_dye_ceiling_is_a_share_of_the_resin() {
        let s = sheet(100.0, &options(json!({"color": "dye", "extra_percent": 0}))).unwrap();
        assert_eq!(s["resin_g"], json!(108.0));
        assert_eq!(s["dye_max_g"], json!({"paste_ink_glitter": 10.8, "powder": 21.6}));
        assert!(s["summary"].as_str().unwrap().contains("under 10.8 g"), "{}", s["summary"]);
        assert!(s["notes"].to_string().contains("see your resin's instructions"));
    }

    #[test]
    fn copper_in_polyester_is_warned_first_and_aluminum_is_a_fire_risk() {
        let s = sheet(10.0, &options(json!({"color": "metal", "metal": "copper", "resin": "polyester"}))).unwrap();
        assert!(s["notes"][0].as_str().unwrap().contains("use epoxy"));
        let s = sheet(10.0, &options(json!({"color": "metal", "metal": "aluminum"}))).unwrap();
        assert!(s["notes"].to_string().contains("flammable solid"));
        assert!(s["notes"].to_string().contains("never water"));
        assert_eq!(s["metal_ratio"], json!(1.0));
    }

    #[test]
    fn a_metal_with_no_density_is_refused_until_one_is_given() {
        let o = options(json!({"color": "metal", "metal": "nickel-silver"}));
        let PluginError::InvalidInput(f) = sheet(10.0, &o).unwrap_err() else { panic!() };
        assert!(f.field == "metal_density" && f.reason.contains("data sheet"), "{}", f.reason);
        let o = options(json!({"color": "metal", "metal": "nickel-silver", "metal_density": 8.7}));
        assert_eq!(sheet(10.0, &o).unwrap()["metal_density"], json!(8.7));
    }

    #[test]
    fn what_cannot_work_is_refused() {
        for bad in [json!({"pieces": 0}), json!({"pieces": 1.5}), json!({"extra_percent": -1}), json!({"resin_density": 0}), json!({"metal_density": -1}), json!({"color": "paint"}), json!({"color": "metal", "metal": "gold"}), json!({"resin": "wax"})] {
            assert!(Options::read(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_metal_has_its_sources_ratio() {
        for m in METALS {
            assert!(m.ratio > 0.0 && m.density >= 0.0, "{m:?}");
        }
    }
}
