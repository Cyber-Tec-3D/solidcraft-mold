//! Mold Base (trial): can a plugin make a mold base that stays parametric? A complete small base
//! (clamp plates, risers, support plate, B, X-1 and A plate, one insert in its pocket, four guide
//! pins, four clamping screws) whose sizes are user parameters of the design. A changed parameter
//! moves the steel without this tool. The default sizes are made up, from no maker's catalog.
//!
//! [`steps`] says once what the base is made of, in expressions ([`E`]) over the sizes. [`make`]
//! builds it either as sketches and extrudes that keep the expressions, or, to compare the cost,
//! as plain boxes and cylinders from the numbers.
//!
//! SolidCraft rebuilds without asking whether the base still makes sense: a pocket wider than its
//! plate cuts the plate in two and says nothing. So [`checks`] are used twice: they refuse a run,
//! and each one is left in the design as a parameter, the square root of the room left, which can't
//! be worked out with no room left. A parameter in error is easy to miss, so an empty sketch named
//! `CHECK ...` stands on it and fails in the timeline. (Several parameters changed in one command
//! are refused together instead, with the name of the check's parameter.)
//!
//! Places are measured from the middle of the mold. Z 0 is the underside of the bottom clamp plate.

use crate::casting::flag;
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::plan::round;
use serde_json::{Value, json};
use std::f64::consts::PI;
use std::ops::{Add, Sub};

/// The sizes: the parameter (and field), its made-up default in mm, and its note in the design's
/// parameter table.
const SIZES: [(&str, f64, &str); 25] = [
    ("mold_width", 200.0, "Width of all plates, along X"),
    ("mold_length", 240.0, "Length of all plates, along Y"),
    ("plate_a", 50.0, "Thickness of the A plate"),
    ("plate_x1", 20.0, "Thickness of the X-1 plate, between A and B"),
    ("plate_b", 60.0, "Thickness of the B plate"),
    ("support_plate", 30.0, "Thickness of the support plate"),
    ("riser", 70.0, "Height of the risers"),
    ("riser_width", 35.0, "Width of each riser, along X"),
    ("clamp_top", 25.0, "Thickness of the top clamp plate"),
    ("clamp_bottom", 25.0, "Thickness of the bottom clamp plate"),
    ("insert_width", 90.0, "Insert, along X"),
    ("insert_length", 110.0, "Insert, along Y"),
    ("insert_a", 25.0, "How deep the insert sits in the A plate"),
    ("insert_b", 30.0, "How deep the insert sits in the B plate"),
    ("insert_clear", 0.05, "Gap between the insert and its pocket, each side"),
    ("guide_pin_dia", 18.0, "Diameter of the guide pins"),
    ("guide_pin_x", 78.0, "Guide pins, from the middle along X"),
    ("guide_pin_y", 98.0, "Guide pins, from the middle along Y"),
    ("screw_dia", 12.0, "Diameter of the clamping screws"),
    ("screw_head_dia", 18.0, "Diameter of the screw heads"),
    ("screw_head_height", 12.0, "Height of the screw heads, sunk in the bottom clamp plate"),
    ("screw_depth", 24.0, "How far the screws go into the B plate"),
    ("screw_x1", 82.0, "Clamping screws, from the middle along X"),
    ("screw_y", 60.0, "Clamping screws, from the middle along Y"),
    ("hole_clear", 0.1, "Gap round the guide pins and screws, each side"),
];

/// The least steel or room a check asks for, mm: enough that no wall comes out as nothing. It is
/// no rule for strength.
const ROOM: f64 = 1.0;

/// The least a size may be, mm: a gap may be nothing.
fn least(name: &str) -> f64 {
    if name.ends_with("_clear") { 0.0 } else { 0.1 }
}

/// The columns a table may have (names from the mold maker's explanation in #74) and the size
/// each one fills.
const COLUMNS: [(&str, &str); 7] = [
    ("Width", "mold_width"),
    ("Length", "mold_length"),
    ("X GP", "guide_pin_x"),
    ("Y GP", "guide_pin_y"),
    ("Pin 25", "guide_pin_dia"),
    ("UAS-X1", "screw_x1"),
    ("UAS-Y", "screw_y"),
];
/// The places of the 5th to 8th screw: read, but this trial has four screws.
const MORE_SCREWS: [&str; 2] = ["UAS-X2", "UAS-X3"];
const DEFAULT_COLUMNS: &str = "Size,Width,Length,X GP,Y GP,Pin 25,UAS-X1,UAS-X2,UAS-X3,UAS-Y,End";

const PLATES: [&str; 3] = ["A plate", "X-1 plate", "B plate"];
const BELOW_B: [&str; 4] = ["Bottom clamp plate", "Riser left", "Riser right", "Support plate"];
const PINS: [&str; 4] = ["Guide pin 1", "Guide pin 2", "Guide pin 3", "Guide pin 4"];
const SCREWS: [&str; 4] = ["Clamping screw 1", "Clamping screw 2", "Clamping screw 3", "Clamping screw 4"];

#[derive(Clone, Debug)]
pub struct Sizes([f64; SIZES.len()]);

impl Sizes {
    fn index(name: &str) -> usize {
        SIZES.iter().position(|s| s.0 == name).expect("a size of the base")
    }

    fn get(&self, name: &str) -> f64 {
        self.0[Self::index(name)]
    }

    fn set(&mut self, name: &str, value: f64) {
        self.0[Self::index(name)] = value;
    }
}

/// An expression over the sizes: text for SolidCraft, a number here.
#[derive(Clone, Debug)]
enum E {
    Mm(f64),
    P(&'static str),
    Sum(Box<E>, Box<E>),
    Less(Box<E>, Box<E>),
    Half(Box<E>),
    Twice(Box<E>),
    Neg(Box<E>),
    Min(Vec<E>),
    Max(Vec<E>),
    Hypot(Box<E>, Box<E>),
}
use E::{Max, Min, Mm, P};

impl Add for E {
    type Output = E;
    fn add(self, b: E) -> E {
        E::Sum(self.into(), b.into())
    }
}

impl Sub for E {
    type Output = E;
    fn sub(self, b: E) -> E {
        E::Less(self.into(), b.into())
    }
}

fn half(e: E) -> E {
    E::Half(e.into())
}
fn twice(e: E) -> E {
    E::Twice(e.into())
}
fn neg(e: E) -> E {
    E::Neg(e.into())
}
fn hypot(a: E, b: E) -> E {
    E::Hypot(a.into(), b.into())
}

impl E {
    fn value(&self, s: &Sizes) -> f64 {
        match self {
            Mm(x) => *x,
            P(name) => s.get(name),
            E::Sum(a, b) => a.value(s) + b.value(s),
            E::Less(a, b) => a.value(s) - b.value(s),
            E::Half(a) => a.value(s) / 2.0,
            E::Twice(a) => a.value(s) * 2.0,
            E::Neg(a) => -a.value(s),
            Min(all) => all.iter().map(|e| e.value(s)).fold(f64::INFINITY, f64::min),
            Max(all) => all.iter().map(|e| e.value(s)).fold(f64::NEG_INFINITY, f64::max),
            E::Hypot(a, b) => a.value(s).hypot(b.value(s)),
        }
    }

    fn text(&self) -> String {
        let tight = |e: &E| if matches!(e, E::Sum(..) | E::Less(..) | E::Neg(..)) { format!("({})", e.text()) } else { e.text() };
        let list = |all: &[E]| all.iter().map(E::text).collect::<Vec<_>>().join(", ");
        match self {
            Mm(x) => format!("{x} mm"),
            P(name) => name.to_string(),
            E::Sum(a, b) => format!("{} + {}", a.text(), b.text()),
            E::Less(a, b) => format!("{} - {}", a.text(), tight(b)),
            E::Half(a) => format!("{}/2", tight(a)),
            E::Twice(a) => format!("2*{}", tight(a)),
            E::Neg(a) => format!("-{}", tight(a)),
            Min(all) => format!("min({})", list(all)),
            Max(all) => format!("max({})", list(all)),
            E::Hypot(a, b) => format!("hypot({}, {})", a.text(), b.text()),
        }
    }
}

fn stack(thicknesses: &[&'static str]) -> E {
    thicknesses.iter().map(|t| P(t)).reduce(E::add).unwrap_or(Mm(0.0))
}

/// The height of the B plate's underside, and of its top.
fn under_b() -> E {
    stack(&["clamp_bottom", "riser", "support_plate"])
}
fn top_of_b() -> E {
    stack(&["clamp_bottom", "riser", "support_plate", "plate_b"])
}

#[derive(Clone, Debug)]
enum Shape {
    /// Two opposite corners.
    Rect([E; 2], [E; 2]),
    /// The middle and the diameter.
    Circle([E; 2], E),
}

#[derive(Clone, Copy, Debug)]
enum Op {
    /// A new body of each shape, with these names.
    New(&'static [&'static str]),
    /// Each shape joined to the body with the same place in the list.
    Join(&'static [&'static str]),
    /// All shapes cut out of all these bodies.
    Cut(&'static [&'static str]),
}

/// One sketch and its extrude.
#[derive(Clone, Debug)]
struct Step {
    name: &'static str,
    shapes: Vec<Shape>,
    from: E,
    height: E,
    op: Op,
}

fn centred(width: E, length: E) -> Shape {
    Shape::Rect([neg(half(width.clone())), neg(half(length.clone()))], [half(width), half(length)])
}

fn four(x: &'static str, y: &'static str, diameter: E) -> Vec<Shape> {
    let side = |name, minus| if minus { neg(P(name)) } else { P(name) };
    [(false, false), (false, true), (true, false), (true, true)]
        .map(|(left, front)| Shape::Circle([side(x, left), side(y, front)], diameter.clone()))
        .to_vec()
}

/// What the base is made of, in the order of the timeline.
fn steps() -> Vec<Step> {
    let plate = || vec![centred(P("mold_width"), P("mold_length"))];
    let (x, y) = (half(P("mold_width")), half(P("mold_length")));
    let risers = vec![
        Shape::Rect([neg(x.clone()), neg(y.clone())], [P("riser_width") - x.clone(), y.clone()]),
        Shape::Rect([x.clone() - P("riser_width"), neg(y.clone())], [x, y]),
    ];
    let clear = |d| P(d) + twice(P("hole_clear"));
    let gap = || twice(P("insert_clear"));
    let pocket = || vec![centred(P("insert_width") + gap(), P("insert_length") + gap())];
    let insert = || stack(&["insert_b", "plate_x1", "insert_a"]);
    let pins = |d| four("guide_pin_x", "guide_pin_y", d);
    let screws = |d| four("screw_x1", "screw_y", d);
    let head = || P("screw_head_height");
    let new = |name, shapes, from, height, bodies| Step { name, shapes, from, height, op: Op::New(bodies) };
    let cut = |name, shapes, from, height, bodies| Step { name, shapes, from, height, op: Op::Cut(bodies) };
    vec![
        new("Bottom clamp plate", plate(), Mm(0.0), P("clamp_bottom"), &["Bottom clamp plate"]),
        new("Risers", risers, stack(&["clamp_bottom"]), P("riser"), &["Riser left", "Riser right"]),
        new("Support plate", plate(), stack(&["clamp_bottom", "riser"]), P("support_plate"), &["Support plate"]),
        new("B plate", plate(), under_b(), P("plate_b"), &["B plate"]),
        new("X-1 plate", plate(), top_of_b(), P("plate_x1"), &["X-1 plate"]),
        new("A plate", plate(), top_of_b() + P("plate_x1"), P("plate_a"), &["A plate"]),
        new("Top clamp plate", plate(), top_of_b() + P("plate_x1") + P("plate_a"), P("clamp_top"), &["Top clamp plate"]),
        new("Insert", vec![centred(P("insert_width"), P("insert_length"))], top_of_b() - P("insert_b"), insert(), &["Insert"]),
        cut("Insert pocket", pocket(), top_of_b() - P("insert_b"), insert(), &PLATES),
        new("Guide pins", pins(P("guide_pin_dia")), under_b(), stack(&["plate_b", "plate_x1", "plate_a"]), &PINS),
        cut("Guide pin holes", pins(clear("guide_pin_dia")), under_b(), stack(&["plate_b", "plate_x1", "plate_a"]), &PLATES),
        new("Screw heads", screws(P("screw_head_dia")), Mm(0.0), head(), &SCREWS),
        Step { name: "Screw shanks", shapes: screws(P("screw_dia")), from: head(), height: under_b() - head() + P("screw_depth"), op: Op::Join(&SCREWS) },
        cut("Screw head holes", screws(clear("screw_head_dia")), Mm(0.0), head(), &["Bottom clamp plate"]),
        cut("Screw holes", screws(clear("screw_dia")), head(), under_b() - head(), &BELOW_B),
        cut("Screw threads", screws(P("screw_dia")), under_b(), P("screw_depth"), &["B plate"]),
    ]
}

/// Something that must hold for the base to make sense: the room there is, which must be more than
/// [`ROOM`], the field to change first, and what to do.
struct Check {
    /// The parameter's name.
    parameter: &'static str,
    /// The sketch's name.
    name: &'static str,
    room: E,
    field: &'static str,
    fix: &'static str,
}

fn checks() -> Vec<Check> {
    let radius = |d| half(P(d)) + P("hole_clear");
    let (x, y) = (|| half(P("mold_width")), || half(P("mold_length")));
    // How far a round thing in the middle of (px, py) is from the insert's pocket.
    let off_pocket = |px, py, r: E| {
        let beyond = |at, size| Max(vec![P(at) - half(P(size)) - P("insert_clear"), Mm(0.0)]);
        hypot(beyond(px, "insert_width"), beyond(py, "insert_length")) - r
    };
    // More than ROOM when the size is more than its least.
    let sizes = SIZES.iter().map(|s| P(s.0) + Mm(ROOM + 0.001 - least(s.0))).collect();
    vec![
        Check { parameter: "check_sizes", name: "CHECK every size is above 0", room: Min(sizes), field: "mold_width", fix: "make every size bigger" },
        Check {
            parameter: "check_insert_size", name: "CHECK the insert fits inside the plates",
            room: Min(vec![x() - half(P("insert_width")), y() - half(P("insert_length"))]) - P("insert_clear"),
            field: "insert_width",
            fix: "make the insert smaller or the plates bigger",
        },
        Check {
            parameter: "check_insert_depth", name: "CHECK the insert is less deep than plates A and B",
            room: Min(vec![P("plate_a") - P("insert_a"), P("plate_b") - P("insert_b")]),
            field: "insert_a",
            fix: "make the plates thicker, or the insert less deep in them",
        },
        Check { parameter: "check_risers", name: "CHECK the risers leave room between them", room: P("mold_width") - twice(P("riser_width")), field: "riser_width", fix: "make the risers narrower" },
        Check {
            parameter: "check_guide_pins", name: "CHECK the guide pins stay inside the plates",
            room: Min(vec![x() - P("guide_pin_x"), y() - P("guide_pin_y"), P("guide_pin_x"), P("guide_pin_y")]) - radius("guide_pin_dia"),
            field: "guide_pin_x",
            fix: "move the guide pins, or make them thinner",
        },
        Check {
            parameter: "check_guide_pins_insert", name: "CHECK the guide pins stay clear of the insert",
            room: off_pocket("guide_pin_x", "guide_pin_y", radius("guide_pin_dia")),
            field: "guide_pin_x",
            fix: "move the guide pins outwards, or make the insert smaller",
        },
        Check {
            parameter: "check_screws_risers", name: "CHECK the screws go through the risers",
            room: Min(vec![P("screw_x1") - (x() - P("riser_width")), x() - P("screw_x1"), y() - P("screw_y")]) - radius("screw_dia"),
            field: "screw_x1",
            fix: "move the screws over the risers, or make the risers wider",
        },
        Check {
            parameter: "check_screw_heads", name: "CHECK the screw heads fit the bottom clamp plate",
            room: Min(vec![
                Min(vec![x() - P("screw_x1"), y() - P("screw_y"), P("screw_x1"), P("screw_y")]) - radius("screw_head_dia"),
                P("clamp_bottom") - P("screw_head_height"),
                half(P("screw_head_dia")) - half(P("screw_dia")) - P("hole_clear"),
            ]),
            field: "screw_head_height",
            fix: "make the clamp plate thicker than the heads, keep the heads inside it, and make them wider than the screws",
        },
        Check {
            parameter: "check_screws_guide_pins", name: "CHECK the screws stay clear of the guide pins",
            room: hypot(P("guide_pin_x") - P("screw_x1"), P("guide_pin_y") - P("screw_y")) - radius("guide_pin_dia") - half(P("screw_dia")),
            field: "screw_y",
            fix: "move the screws away from the guide pins",
        },
        Check {
            parameter: "check_screw_ends", name: "CHECK the screws end in the B plate, clear of the insert",
            room: Min(vec![
                P("plate_b") - P("screw_depth"),
                Max(vec![P("plate_b") - P("insert_b") - P("screw_depth"), off_pocket("screw_x1", "screw_y", half(P("screw_dia")))]),
            ]),
            field: "screw_depth",
            fix: "make the screws less deep in the B plate",
        },
    ]
}

/// The first size that is too small, else the first check that does not hold.
fn refuse(s: &Sizes) -> Result<(), (&'static str, String)> {
    for (name, ..) in SIZES {
        if s.get(name) < least(name) {
            return Err((name, format!("is {} mm: it must be at least {} mm", round(s.get(name)), least(name))));
        }
    }
    for c in checks() {
        let room = c.room.value(s);
        if room.is_nan() || room <= ROOM {
            let what = c.name.trim_start_matches("CHECK ");
            return Err((c.field, format!("this must hold, with more than {ROOM} mm to spare: {what}. Now there is {} mm: {}", round(room), c.fix)));
        }
    }
    Ok(())
}

/// Each body's volume worked out by hand, mm³, for sizes that pass the checks.
fn volumes(s: &Sizes) -> Vec<(&'static str, f64)> {
    let g = |n| s.get(n);
    let round_of = |d: f64| PI / 4.0 * d * d;
    let (plate, gap) = (g("mold_width") * g("mold_length"), 2.0 * g("hole_clear"));
    let pocket = (g("insert_width") + 2.0 * g("insert_clear")) * (g("insert_length") + 2.0 * g("insert_clear"));
    let pin_holes = 4.0 * round_of(g("guide_pin_dia") + gap);
    let screw_hole = round_of(g("screw_dia") + gap);
    let head = g("screw_head_height");
    let riser = (g("riser_width") * g("mold_length") - 2.0 * screw_hole) * g("riser");
    let pin = round_of(g("guide_pin_dia")) * (g("plate_a") + g("plate_x1") + g("plate_b"));
    let screw = round_of(g("screw_head_dia")) * head + round_of(g("screw_dia")) * (g("clamp_bottom") + g("riser") + g("support_plate") - head + g("screw_depth"));
    let mut all = vec![
        ("Bottom clamp plate", plate * g("clamp_bottom") - 4.0 * round_of(g("screw_head_dia") + gap) * head - 4.0 * screw_hole * (g("clamp_bottom") - head)),
        ("Riser left", riser),
        ("Riser right", riser),
        ("Support plate", (plate - 4.0 * screw_hole) * g("support_plate")),
        ("B plate", (plate - pin_holes) * g("plate_b") - pocket * g("insert_b") - 4.0 * round_of(g("screw_dia")) * g("screw_depth")),
        ("X-1 plate", (plate - pin_holes - pocket) * g("plate_x1")),
        ("A plate", (plate - pin_holes) * g("plate_a") - pocket * g("insert_a")),
        ("Top clamp plate", plate * g("clamp_top")),
        ("Insert", g("insert_width") * g("insert_length") * (g("insert_a") + g("plate_x1") + g("insert_b"))),
    ];
    all.extend(PINS.map(|n| (n, pin)));
    all.extend(SCREWS.map(|n| (n, screw)));
    all
}

/// What a pasted row gave.
#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    name: String,
    sizes: Vec<(&'static str, f64)>,
    ignored: Vec<String>,
}

/// The cells of a line, split at tabs if it has any, else at semicolons, else at commas.
fn cells(line: &str) -> Vec<&str> {
    let by = ['\t', ';', ','].into_iter().find(|c| line.contains(*c)).unwrap_or(',');
    line.split(by).map(|c| c.trim().trim_matches('"').trim()).collect()
}

/// Reads a pasted row. The row may bring its own line of column names above it.
fn read_row(columns: &str, row: &str) -> Result<Option<Row>, (&'static str, String)> {
    let lines: Vec<&str> = row.lines().filter(|l| !l.trim().is_empty()).collect();
    let (names, line) = match lines.as_slice() {
        [] => return Ok(None),
        [line] => (columns, *line),
        [names, line] => (*names, *line),
        _ => return Err(("table_row", format!("paste one row, with or without the line of column names above it: this has {} lines", lines.len()))),
    };
    let (names, values) = (cells(names), cells(line));
    if names.len() != values.len() {
        return Err(("table_row", format!("the row has {} cells and there are {} column names: copy the whole row, and make Column names match it", values.len(), names.len())));
    }
    let mut out = Row::default();
    for (i, (name, text)) in names.iter().zip(&values).enumerate() {
        let is = |known: &str| known.eq_ignore_ascii_case(name);
        // Only a name that is used has to be there once: a real table can have others twice.
        let used = is("Size") || COLUMNS.iter().any(|c| is(c.0));
        if used && names[..i].iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return Err(("table_columns", format!("the column `{name}` is there twice: give one of them another name")));
        }
        if is("Size") {
            out.name = text.to_string();
        } else if let Some((_, size)) = COLUMNS.iter().find(|c| is(c.0)) {
            // A comma is a decimal comma where it does not split the cells.
            let number = text.replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite());
            let value = number.ok_or_else(|| ("table_row", format!("the cell under `{name}` (cell {}) is `{text}`, not a number in mm", i + 1)))?;
            out.sizes.push((size, value));
        } else if MORE_SCREWS.into_iter().any(is) {
            if !text.is_empty() {
                out.ignored.push(format!("{name} = {text} (this trial has only the four screws at UAS-X1)"));
            }
        } else if !is("End") {
            out.ignored.push(format!("{name} (not a column this trial knows)"));
        }
    }
    if out.sizes.is_empty() {
        return Err(("table_columns", format!("none of the column names is one this trial knows: {}", COLUMNS.map(|c| c.0).join(", "))));
    }
    Ok(Some(out))
}

#[derive(Clone, Debug)]
pub struct Options {
    sizes: Sizes,
    parametric: bool,
    row: Option<Row>,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let mut sizes = Sizes(SIZES.map(|s| s.1));
        for (name, ..) in SIZES {
            if let Some(x) = p.get(name).and_then(Value::as_f64) {
                sizes.set(name, x);
            }
        }
        let text = |k, d| p.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        let row = read_row(&text("table_columns", DEFAULT_COLUMNS), &text("table_row", "")).map_err(|(field, why)| invalid(field, why))?;
        for (name, value) in row.iter().flat_map(|r| &r.sizes) {
            sizes.set(name, *value);
        }
        Ok(Options { sizes, parametric: flag(p, "editable_sizes", true), row })
    }
}

/// A sketch and an extrude that keep the expressions.
fn draw(s: &Step) -> Result<(), PluginError> {
    let sketch = format!("{} sketch", s.name);
    let mut plane = json!({"plane": "XY", "name": sketch});
    if !matches!(s.from, Mm(0.0)) {
        plane["offset"] = json!(s.from.text());
    }
    run("sketch.create", plane)?;
    let at = |p: &[E; 2]| [p[0].text(), p[1].text()];
    for shape in &s.shapes {
        match shape {
            Shape::Rect(a, b) => run("sketch.rectangle.two_point", json!({"p0": at(a), "p1": at(b)}))?,
            Shape::Circle(c, d) => run("sketch.circle.center", json!({"center": at(c), "diameter": d.text()}))?,
        };
    }
    run("sketch.finish", json!({}))?;
    let mut extrude = json!({"sketch": sketch, "distance": s.height.text(), "name": s.name});
    let (key, bodies, operation) = match s.op {
        Op::New(bodies) => ("body_names", bodies, "new"),
        Op::Join(bodies) => ("targets", bodies, "join"),
        Op::Cut(bodies) => ("targets", bodies, "cut"),
    };
    extrude[key] = json!(bodies);
    extrude["operation"] = json!(operation);
    run("solid.extrude", extrude)?;
    Ok(())
}

/// The same step as plain boxes and cylinders.
fn draw_plain(step: &Step, s: &Sizes) -> Result<(), PluginError> {
    let (z, height) = (step.from.value(s), step.height.value(s));
    for (i, shape) in step.shapes.iter().enumerate() {
        let (command, mut args) = match shape {
            Shape::Rect(a, b) => {
                let (a, b) = ([a[0].value(s), a[1].value(s)], [b[0].value(s), b[1].value(s)]);
                ("solid.box", json!({"length": b[0] - a[0], "width": b[1] - a[1], "height": height, "corner": [a[0], a[1], z]}))
            }
            Shape::Circle(c, d) => ("solid.cylinder", json!({"diameter": d.value(s), "height": height, "base": [c[0].value(s), c[1].value(s), z]})),
        };
        match step.op {
            Op::New(bodies) => {
                args["operation"] = json!("new");
                args["body_name"] = json!(bodies[i]);
            }
            Op::Join(bodies) => {
                args["operation"] = json!("join");
                args["targets"] = json!([bodies[i]]);
            }
            Op::Cut(bodies) => {
                args["operation"] = json!("cut");
                args["targets"] = json!(bodies);
            }
        }
        run(command, args)?;
    }
    Ok(())
}

/// Refuses a design that already has a parameter or a body with one of the base's names: the
/// parameter can't be added twice, and the cuts find their plates by name.
fn refuse_taken_names(parametric: bool) -> Result<(), PluginError> {
    let bodies = host::names()?;
    if let Some((name, _)) = volumes(&Sizes(SIZES.map(|s| s.1))).iter().find(|v| bodies.iter().any(|b| b == v.0)) {
        return Err(PluginError::Unsupported(format!("the design already has a body `{name}`: use a new design for this mold base")));
    }
    if parametric {
        let list = run("parameters.list", json!({"filter": "user"}))?;
        let taken = list["parameters"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str()).find(|n| SIZES.iter().any(|s| s.0 == *n));
        if let Some(name) = taken {
            return Err(PluginError::Unsupported(format!("the design already has a parameter `{name}`: change it in the parameter table, or use a new design for another mold base")));
        }
    }
    Ok(())
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let s = &o.sizes;
    refuse(s).map_err(|(field, why)| invalid(field, why))?;
    step(0.0, "Looking at the design")?;
    refuse_taken_names(o.parametric)?;

    step(0.1, "Making the mold base")?;
    if o.parametric {
        // `parameters.import` would add them all in one call, but it can also read a file, so it
        // needs the `file` permission, which every user of the plugin would have to approve.
        let group = run("parameters.group.create", json!({"name": "Mold base"}))?["group"]["id"].clone();
        for (name, _, note) in SIZES {
            run("parameters.add", json!({"name": name, "expression": format!("{} mm", s.get(name)), "comment": note}))?;
            run("parameters.group.assign", json!({"name": name, "group": group}))?;
        }
        for step in steps() {
            draw(&step)?;
        }
        step(0.8, "Adding the checks")?;
        let group = run("parameters.group.create", json!({"name": "Mold base checks"}))?["group"]["id"].clone();
        for c in checks() {
            let room = format!("sqrt(({} - {ROOM} mm) / 1 mm)", c.room.text());
            let comment = format!("Do not change. An error here means that this no longer holds: {}", c.name.trim_start_matches("CHECK "));
            run("parameters.add", json!({"name": c.parameter, "expression": room, "unit": "", "comment": comment}))?;
            run("parameters.group.assign", json!({"name": c.parameter, "group": group}))?;
            run("sketch.create", json!({"plane": "XY", "name": c.name, "offset": format!("{} * 0 mm", c.parameter)}))?;
            run("sketch.finish", json!({}))?;
        }
    } else {
        for step in steps() {
            draw_plain(&step, s)?;
        }
    }

    step(0.9, "Checking the volumes")?;
    let expected = volumes(s);
    let names: Vec<&str> = expected.iter().map(|v| v.0).collect();
    let measured = run("inspect.measure", json!({"bodies": names}))?;
    let mut bodies = serde_json::Map::new();
    for (name, meant) in &expected {
        let body = measured["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name);
        let made = body.and_then(|b| b["volume_mm3"].as_f64()).unwrap_or(0.0);
        if (made - meant).abs() > 1e-5 * meant {
            return Err(PluginError::Trap(format!("the mold base did not come out right: `{name}` is {made} mm³, not {meant}")));
        }
        bodies.insert(name.to_string(), json!(round(made)));
    }
    run("appearance.assign", json!({"bodies": ["Insert"], "color": "#328bd3"}))?;
    let steel: Vec<&str> = PINS.into_iter().chain(SCREWS).collect();
    run("appearance.assign", json!({"bodies": steel, "color": "#8e9faf"}))?;
    host::reveal(&names)?;
    step(1.0, "Done")?;

    let mut notes = vec!["a trial: the default sizes are made up, and nothing is checked for strength, ejection or a press".to_string()];
    if o.parametric {
        notes.push("change the sizes in the parameter table, group Mold base; this tool is not needed again".into());
        notes.push("a size that can't work makes a sketch named CHECK fail in the timeline, and its name says what is wrong. Without that red mark SolidCraft may show a wrong body and say nothing, so look there after a change".into());
    } else {
        notes.push("made of plain boxes and cylinders: no parameters to change".into());
    }
    if let Some(row) = &o.row {
        notes.push(format!("the row's sizes were used instead of those in the fields: {}", row.sizes.iter().map(|(n, x)| format!("{n} {x}")).collect::<Vec<_>>().join(", ")));
        if !row.ignored.is_empty() {
            notes.push(format!("not used from the row: {}", row.ignored.join("; ")));
        }
    }
    let of = o.row.as_ref().filter(|r| !r.name.is_empty()).map(|r| format!(" {}", r.name)).unwrap_or_default();
    Ok(json!({
        "summary": format!(
            "Made mold base{of}, {} x {} mm, {} mm high, {}.",
            round(s.get("mold_width")), round(s.get("mold_length")),
            round((top_of_b() + P("plate_x1") + P("plate_a") + P("clamp_top")).value(s)),
            if o.parametric { format!("with {} sizes to change in the parameter table", SIZES.len()) } else { "as plain bodies".into() }
        ),
        "editable_sizes": o.parametric,
        "sizes_mm": SIZES.iter().map(|x| (x.0.to_string(), json!(s.get(x.0)))).collect::<serde_json::Map<_, _>>(),
        "volumes_mm3": bodies,
        "host_calls": host::calls(),
        "notes": notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(changes: &[(&str, f64)]) -> Sizes {
        let mut s = Options::read(&json!({})).unwrap().sizes;
        for (name, x) in changes {
            s.set(name, *x);
        }
        s
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
    }

    #[test]
    fn the_default_base_has_the_volumes_worked_out_by_hand() {
        let v: std::collections::HashMap<_, _> = volumes(&sizes(&[])).into_iter().collect();
        close(v["Top clamp plate"], 1_200_000.0);
        close(v["Insert"], 90.0 * 110.0 * 75.0);
        close(v["Guide pin 1"], PI * 81.0 * 130.0);
        // Head 18 x 12, shank 12 from there to 24 mm into the B plate: 25 + 70 + 30 - 12 + 24.
        close(v["Clamping screw 1"], PI * 81.0 * 12.0 + PI * 36.0 * 137.0);
        close(v["B plate"], (48_000.0 - PI * 18.2 * 18.2) * 60.0 - 90.1 * 110.1 * 30.0 - 4.0 * PI * 36.0 * 24.0);
    }

    /// The steps, added up shape by shape, must give the volumes the run is checked against.
    #[test]
    fn the_steps_add_up_to_the_volumes() {
        for s in [sizes(&[]), sizes(&[("mold_width", 260.0), ("riser_width", 45.0), ("screw_x1", 108.0), ("guide_pin_x", 105.0), ("insert_width", 120.0)])] {
            refuse(&s).unwrap();
            let total: f64 = steps()
                .iter()
                .map(|step| {
                    let area: f64 = step
                        .shapes
                        .iter()
                        .map(|shape| match shape {
                            Shape::Rect(a, b) => (b[0].value(&s) - a[0].value(&s)) * (b[1].value(&s) - a[1].value(&s)),
                            Shape::Circle(_, d) => PI / 4.0 * d.value(&s).powi(2),
                        })
                        .sum();
                    area * step.height.value(&s) * if matches!(step.op, Op::Cut(_)) { -1.0 } else { 1.0 }
                })
                .sum();
            close(total, volumes(&s).iter().map(|v| v.1).sum());
        }
    }

    #[test]
    fn expressions_are_written_so_that_they_mean_what_they_are() {
        assert_eq!((P("a") - (P("b") - P("c"))).text(), "a - (b - c)");
        assert_eq!(neg(half(P("a") + Mm(2.0))).text(), "-(a + 2 mm)/2");
        assert_eq!(twice(neg(P("a"))).text(), "2*(-a)");
        assert_eq!(Max(vec![P("a"), Mm(0.0)]).text(), "max(a, 0 mm)");
    }

    #[test]
    fn sizes_that_make_no_sense_are_refused_by_the_check_that_names_them() {
        refuse(&sizes(&[])).unwrap();
        for (change, name) in [
            (vec![("plate_a", 0.0)], "every size is above 0"),
            (vec![("insert_clear", -0.1)], "every size is above 0"),
            (vec![("insert_width", 250.0)], "the insert fits inside the plates"),
            (vec![("insert_width", 199.9)], "the insert fits inside the plates"),
            (vec![("insert_b", 60.0)], "the insert is less deep than plates A and B"),
            (vec![("riser_width", 100.0)], "the risers leave room between them"),
            (vec![("guide_pin_x", 98.0)], "the guide pins stay inside the plates"),
            (vec![("insert_width", 180.0), ("insert_length", 220.0)], "the guide pins stay clear of the insert"),
            (vec![("screw_x1", 40.0)], "the screws go through the risers"),
            (vec![("mold_width", 230.0)], "the screws go through the risers"),
            (vec![("screw_head_height", 25.0)], "the screw heads fit the bottom clamp plate"),
            (vec![("screw_y", 95.0)], "the screws stay clear of the guide pins"),
            (vec![("screw_depth", 60.0)], "the screws end in the B plate"),
        ] {
            // Two may see the same mistake: the one named must be among those that do.
            let s = sizes(&change);
            let failing: Vec<_> = checks().into_iter().filter(|c| c.room.value(&s) <= ROOM).map(|c| c.name).collect();
            assert!(failing.iter().any(|n| n.contains(name)), "{change:?}: {failing:?}");
            assert!(refuse(&s).is_err());
        }
    }

    #[test]
    fn a_pasted_row_fills_the_sizes() {
        let row = "made-up 1,220,260,88,108,20,92,,,70,1";
        let o = Options::read(&json!({"table_row": row})).unwrap();
        assert_eq!(["mold_width", "mold_length", "guide_pin_x", "guide_pin_y", "guide_pin_dia", "screw_x1", "screw_y"].map(|n| o.sizes.get(n)), [220.0, 260.0, 88.0, 108.0, 20.0, 92.0, 70.0]);
        assert_eq!(o.sizes.get("plate_a"), 50.0);
        let r = o.row.unwrap();
        assert_eq!((r.name.as_str(), r.ignored.len()), ("made-up 1", 0));
        // From a spreadsheet: tabs, a decimal comma, and the names above the row.
        let r = read_row("", "Width\tuas-y\tUAS-X3\tColor\n220,5\t70\t30\tred\n").unwrap().unwrap();
        assert_eq!(r.sizes, [("mold_width", 220.5), ("screw_y", 70.0)]);
        assert_eq!(r.ignored.len(), 2);
        assert_eq!(read_row(DEFAULT_COLUMNS, " \n").unwrap(), None);
        // Columns that are not used may have the same name.
        assert_eq!(read_row("Width,Stripper Plate,Stripper Plate", "220,20,x").unwrap().unwrap().ignored.len(), 2);
    }

    #[test]
    fn a_row_that_cannot_be_read_says_which_cell() {
        let why = |columns: &str, row: &str| read_row(columns, row).unwrap_err().1;
        assert!(why("Width,X GP", "220,8x").contains("under `X GP` (cell 2) is `8x`"));
        assert!(why("Width,X GP", "220").contains("1 cells and there are 2 column names"));
        assert!(why("Width,Width", "220,230").contains("`Width` is there twice"));
        assert!(why("Color", "red").contains("none of the column names"));
        assert!(why("Width", "1\n2\n3").contains("3 lines"));
    }

    #[test]
    fn a_run_stays_under_the_host_call_limit() {
        let drawn: usize = steps().iter().map(|s| s.shapes.len() + 3).sum();
        // For each size: add it and put it in the group. For each check: the same and its sketch.
        // And at most 15 more.
        assert!(drawn + 4 * checks().len() + 2 * SIZES.len() + 15 < 220);
    }
}
