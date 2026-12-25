//! "Check the part first": asks the Moldability plugin, if the user has it, whether the part can be
//! molded (#16), and tells its findings in plain words, worst first. It never blocks a mold.
//!
//! A failed command ends the run on SolidCraft 0.68.0, so everything that can be looked up is looked
//! up before Moldability is called: is it there and on (`plugin.list`), has it the entry for other
//! plugins (`plugin.tools`), and is this very package approved (`plugin.grants`). The one thing no
//! command tells a plugin is the folder Moldability is installed in, which `plugin.run` needs. So the
//! user gives it once, in the button's dialog, and it is kept in MoldCraft's own user settings after
//! a call that worked. docs/moldability.md has the smallest example of each case.
//!
//! The build tools make the same check ([`Check`]) once the button has worked. Before that they ask
//! for nothing: `plugin.list` itself ends the run of a user who did not allow the permission. A check
//! can still end a run: the folder moved, or the permission was taken back. SolidCraft then drops what
//! the run wrote to the settings, so the run itself can't note it. The only trace is
//! `plugin.last_failure`, which needs no permission, lasts as long as the session, and is gone after a
//! run that works. So every tool of MoldCraft looks at it ([`Check::run`], [`after`]) and forgets the
//! folder that failed.
//!
//! Moldability is asked about the bare part with a flat parting, which is not always the mold that is
//! made: an insert or a filled hollow closes what looks open, and a parting that follows the outline
//! frees what a flat one holds. So MoldCraft looks closely, at each place where Moldability finds an
//! undercut, at the cavity and the parting it really uses ([`crate::look`]) and at what its side actions
//! take out ([`Undercuts`]). Only where that shows the place to be free is the finding told as less than
//! Moldability says, with the reason. What the look can't tell stays a failure.
//!
//! Reading the replies and the wording are pure, and unit tested.

use crate::casting::{self, flat_height};
use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::user_storage;
use crate::host::{self, run, step};
use crate::invalid;
use crate::look::{self, Closeness, Gap, Look, Place};
use crate::mesh::Mesh;
use crate::plan::{self, Bounds, Frame, Parting};
use crate::survey::Survey;
use serde_json::{Value, json};
use std::cell::Cell;

const ID: &str = "moldability";
const ENTRY: &str = "check-part";
const WHERE: &str = "https://github.com/mkinney/solidcraft-moldability";
/// The key in MoldCraft's user settings.
const KEY: &str = "moldability";
/// The reply's version this reads (Moldability's docs/tools/moldability-reply.md).
const SCHEMA: u64 = 1;
/// The memory a plugin may use without asking (SolidCraft's own limit), MiB.
const FREE_MEMORY: u64 = 128;
/// The most findings a mold's notes list; the reply's `moldability` has them all.
const IN_NOTES: usize = 5;
const GRID: usize = 32;
const HOST_CALLS: usize = 256;
/// Host calls of a check beside the one for each part: reading the settings, the last failure, the
/// preview, the step, and the three questions about Moldability.
const CALLS: usize = 7;

/// This package's plugin.json, as a number. The tools check by themselves only with the package the
/// button last worked in: a new one has its permissions approved anew, and maybe not this one.
const PACKAGE: u64 = fnv(include_bytes!("../plugin.json"));

const fn fnv(bytes: &[u8]) -> u64 {
    let (mut h, mut i) = (0xcbf2_9ce4_8422_2325, 0);
    while i < bytes.len() {
        h = (h ^ bytes[i] as u64).wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}

/// What the mold is for, which decides which findings matter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Plastic pressed into metal: every finding. Whether the mold tool makes side actions.
    Injection { slides: bool },
    /// Resin, plaster or wax poured into a rigid mold: only whether it comes out.
    Poured,
    /// Silicone in a rigid mother mold: only undercuts, which the silicone bends past.
    Silicone,
}

const MATERIALS: [&str; 12] = ["abs", "hdpe", "ldpe", "pa6", "pa6-gf", "pa66", "pa66-gf", "pc", "pom", "pp", "ps", "tpu"];

impl Kind {
    /// The material Moldability is asked about. For a poured part a stiff one: polystyrene, the one
    /// it lets strip off the least undercut.
    fn material(self, chosen: &str) -> &str {
        if matches!(self, Kind::Injection { .. }) { chosen } else { "ps" }
    }

    fn matters(self, rule: &str) -> bool {
        match self {
            Kind::Injection { .. } => true,
            Kind::Poured => rule == "MOLD-UNDERCUT" || rule.starts_with("MOLD-DRAFT"),
            Kind::Silicone => rule == "MOLD-UNDERCUT",
        }
    }
}

/// Whether Moldability can be called.
#[derive(Clone, Debug, PartialEq)]
enum Status {
    Missing,
    Off(String),
    Older(String),
    NotApproved(String),
    /// Its version, and the approval to call it with.
    Ready(String, String),
}

impl Status {
    fn name(&self) -> &'static str {
        match self {
            Status::Missing => "missing",
            Status::Off(_) => "off",
            Status::Older(_) => "older",
            Status::NotApproved(_) => "not_approved",
            Status::Ready(..) => "ready",
        }
    }

    /// Why it can't be called and what to do about it, in one line.
    fn why(&self) -> String {
        match self {
            Status::Missing => format!("Moldability is not installed. It is a free plugin that checks whether a part can be molded; MoldCraft works without it. Get it at {WHERE}"),
            Status::Off(v) => format!("Moldability {v} is installed but turned off: turn it on in Preferences > Plugins"),
            Status::Older(v) => format!("Moldability {v} is too old to answer another plugin: update it in Preferences > Plugins, or get the newest at {WHERE}"),
            Status::NotApproved(v) => format!("Moldability {v} is installed but its memory request is not approved: install it again and allow the request"),
            Status::Ready(v, _) => format!("Moldability {v} is ready"),
        }
    }
}

/// Moldability's manifest in a reply of `plugin.list`, and whether it is turned off.
fn installed(list: &Value) -> Option<(&Value, bool)> {
    let p = list["plugins"].as_array()?.iter().find(|p| p["manifest"]["id"] == ID)?;
    Some((&p["manifest"], p["disabled"] == true))
}

/// The approval `plugin.run` wants, in a reply of `plugin.tools`: none if this version has no entry
/// for other plugins.
fn approval(tools: &Value) -> Option<String> {
    let t = tools["tools"].as_array()?.iter().find(|t| t["plugin"] == ID && t["entry"] == ENTRY)?;
    t["approval"].as_str().map(str::to_string)
}

/// Whether the package with this approval is allowed the memory its manifest asks for, in a reply of
/// `plugin.grants`. The check needs no command group and no folder.
fn approved(grants: &Value, manifest: &Value, approval: &str) -> bool {
    let needs = manifest["runtime"]["limits"]["memory_mib"].as_u64().unwrap_or(0);
    grants["grants"].as_array().into_iter().flatten().any(|g| {
        g["id"] == ID
            && g["status"] == "current"
            && g["package_hash"] == approval
            && (needs <= FREE_MEMORY || g["memory_mib"].as_u64().is_some_and(|m| m >= needs))
    })
}

/// Looks up whether Moldability can be called: at most three host calls, none of which fails for a
/// user who allowed MoldCraft to run plugins.
fn status() -> Result<Status, PluginError> {
    let list = run("plugin.list", json!({}))?;
    let Some((manifest, off)) = installed(&list) else {
        return Ok(Status::Missing);
    };
    let version = manifest["version"].as_str().unwrap_or("?").to_string();
    if off {
        return Ok(Status::Off(version));
    }
    let Some(approval) = approval(&run("plugin.tools", json!({"name": format!("{ID}.{ENTRY}")}))?) else {
        return Ok(Status::Older(version));
    };
    if !approved(&run("plugin.grants", json!({}))?, manifest, &approval) {
        return Ok(Status::NotApproved(version));
    }
    Ok(Status::Ready(version, approval))
}

/// Where SolidCraft keeps plugins unless it is told otherwise, from its own documentation.
const FOLDERS: &str = "Windows: C:\\Users\\<you>\\AppData\\Local\\SolidCraft\\plugins\\moldability. macOS: /Users/<you>/Library/Application Support/SolidCraft/plugins/moldability. Linux: /home/<you>/.local/share/solidcraft/plugins/moldability";

/// Moldability's folder as `plugin.run` wants it, from what the user typed: the whole path, ending in
/// the plugin's own folder. The folder of all plugins will do too.
fn folder(typed: &str) -> Result<String, String> {
    let t = typed.trim().trim_matches(|c| c == '"' || c == '\'').trim_end_matches(['/', '\\']);
    let b = t.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if !(t.starts_with('/') || t.starts_with("\\\\") || drive) {
        return Err(format!("give the whole path of Moldability's folder. {FOLDERS}"));
    }
    match t.rsplit(['/', '\\']).next() {
        Some(ID) => Ok(t.to_string()),
        Some("plugins") => Ok(format!("{t}{}{ID}", if t.contains('\\') { '\\' } else { '/' })),
        _ => Err(format!("Moldability's folder is called `{ID}`, and `{t}` is another one. {FOLDERS}")),
    }
}

/// What MoldCraft keeps in its own user settings between runs.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    /// Moldability's folder and the plastic, from the last check that worked.
    folder: Option<String>,
    material: Option<String>,
    /// The MoldCraft package that check was made by.
    package: String,
}

impl Kept {
    fn read(v: &Value) -> Kept {
        Kept {
            folder: v["folder"].as_str().and_then(|f| folder(f).ok()),
            material: v["material"].as_str().filter(|m| MATERIALS.contains(m)).map(str::to_string),
            package: v["package"].as_str().unwrap_or_default().into(),
        }
    }

    fn json(&self) -> Value {
        json!({"folder": self.folder, "material": self.material, "package": self.package})
    }

    /// What the tools check with: only what this very package has kept.
    fn ready(&self) -> Option<(String, String)> {
        self.folder.clone().zip(self.material.clone()).filter(|_| self.package == PACKAGE.to_string())
    }

    /// Settings that can't be read are none.
    fn load() -> Kept {
        host::count_setting();
        let text = user_storage::get(KEY).ok().flatten().unwrap_or_default();
        Kept::read(&serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Settings that can't be written must not end a mold's run.
    fn save(&self) {
        host::count_setting();
        let _ = user_storage::set(KEY, &self.json().to_string());
    }
}

/// Whether MoldCraft's last run was ended by asking Moldability in the kept `folder`, in a reply of
/// `plugin.last_failure`. A message that names another folder is about one typed in the button. One that
/// names none, from the button, may be: only the `button` itself then takes it for the kept one.
fn ended_by(last: &Value, folder: &str, button: bool) -> bool {
    let last = &last["failure"];
    let message = last["message"].as_str().unwrap_or_default();
    if !["plugin.list", "plugin.tools", "plugin.grants", "plugin.run"].iter().any(|c| message.contains(&format!("command {c}"))) {
        return false;
    }
    message.contains(folder) || (!message.contains("plugin.json") && (button || last["entry"] != ENTRY))
}

thread_local! {
    /// Whether this run has looked at the last failure.
    static LOOKED: Cell<bool> = const { Cell::new(false) };
}

/// Starts a run.
pub fn start_run() {
    LOOKED.with(|l| l.set(false));
}

/// Looks at the last failure, and forgets the kept folder if asking there was what failed.
fn forget_if_failed(kept: &mut Kept, button: bool) -> Result<bool, PluginError> {
    LOOKED.with(|l| l.set(true));
    let Some(folder) = &kept.folder else {
        return Ok(false);
    };
    let failed = ended_by(&run("plugin.last_failure", json!({}))?, folder, button);
    if failed {
        kept.folder = None;
        kept.save();
    }
    Ok(failed)
}

/// After a tool that has not looked at the last failure itself: a run that works clears it, so this is
/// the last chance to see that a check failed before. Only with host calls to spare.
pub fn after() -> Result<(), PluginError> {
    if !LOOKED.with(Cell::get) && host::spent() + 3 <= HOST_CALLS {
        forget_if_failed(&mut Kept::load(), false)?;
    }
    Ok(())
}

/// Whether this run is a dialog's preview, where plugins can't be called.
fn previewing() -> Result<bool, PluginError> {
    Ok(run("plugin.preview", json!({}))?["preview"] == true)
}

/// How the mold differs from the bare part and the flat parting that Moldability is asked about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Own {
    AsAsked,
    /// The mold closes on the part with its insert.
    WithInsert,
    /// The part's closed hollow is filled in the mold.
    HollowFilled,
    /// The mold's parting follows the outline.
    FollowsOutline,
}

impl Own {
    /// Said before the findings.
    fn context(self) -> Option<&'static str> {
        match self {
            Own::AsAsked => None,
            Own::WithInsert => Some("Moldability looked at the part without its insert: a finding where the insert sits does not count"),
            Own::HollowFilled => Some("Moldability looked at the part with its closed hollow, which this mold fills: a finding inside the hollow does not count"),
            Own::FollowsOutline => Some("Moldability checked with a flat parting at the part's widest section; the mold's parting follows the outline"),
        }
    }

    /// Why Moldability finds an undercut that this mold does not have.
    fn why_free(self) -> &'static str {
        match self {
            Own::AsAsked => "the two plugins disagree here",
            Own::WithInsert => "the insert fills what looks open on the bare part",
            Own::HollowFilled => "the closed hollow is filled",
            Own::FollowsOutline => "the parting follows the outline, and Moldability was asked with a flat one",
        }
    }
}

/// What is asked about: each part with the height of its flat parting plane along the pull, a
/// coordinate of the design.
#[derive(Clone, Debug)]
pub struct Asked {
    pub parts: Vec<(String, f64)>,
    pub frame: Frame,
    pub kind: Kind,
    pub own: Own,
    /// The tool's own Least draft, degrees.
    pub draft: Option<f64>,
}

/// A height on a cavity grown by `shrink` % about the middle of its box, back on the part itself.
/// Rounded, so a plane at the part's base is at its base.
pub fn on_part(h: f64, low: f64, high: f64, shrink: f64) -> f64 {
    let middle = (low + high) / 2.0;
    ((middle + (h - middle) / (1.0 + shrink / 100.0)) * 1e6).round() / 1e6
}

/// The other way: a place of the design (None if Moldability gave none) on the cavity in the box `grown`,
/// which is the part grown by `shrink` % about its middle, in the frame.
pub fn on_cavity(at: Option<[f64; 3]>, frame: Frame, grown: &Bounds, shrink: f64) -> Option<[f64; 3]> {
    at.map(|p| {
        let p = frame.local(p);
        [0, 1, 2].map(|i| grown.mid(i) + (p[i] - grown.mid(i)) * (1.0 + shrink / 100.0))
    })
}

/// What Moldability's `severity` means, worst first.
const SEVERITIES: [(&str, &str); 4] = [("unsafe", "Unsafe"), ("will_fail", "Will fail"), ("costly", "Costly"), ("note", "Note")];

#[derive(Clone, Debug)]
struct Finding {
    /// Its place in [`SEVERITIES`].
    rank: usize,
    /// Moldability's own word for how bad it is.
    said: String,
    rule: String,
    part: String,
    what: String,
    near: Option<[f64; 3]>,
    fix: Option<String>,
    /// Told as less than Moldability says.
    lowered: bool,
}

impl Finding {
    /// In plain words; `named` says which part it is on.
    fn line(&self, named: bool) -> String {
        let mut s = SEVERITIES[self.rank].1.to_string();
        if named {
            s += &format!(" on `{}`", self.part);
        }
        s += &format!(": {}", self.what);
        if let Some([x, y, z]) = self.near {
            s += &format!(", near ({x}, {y}, {z})");
        }
        if let Some(fix) = &self.fix {
            s += &format!(". {fix}");
        }
        s
    }

    fn json(&self) -> Value {
        json!({"severity": SEVERITIES[self.rank].0, "part": self.part, "what": self.what, "near": self.near, "fix": self.fix, "rule": self.rule, "moldability_severity": self.said})
    }
}

/// Moldability's advice without the command it adds for scripts.
fn advice(fix: &str) -> &str {
    match fix.find("{\"command\"") {
        Some(at) => {
            let text = &fix[..at];
            text.rfind(';').map_or(text, |semi| &text[..semi]).trim_end()
        }
        None => fix.trim_end(),
    }
}

/// The widest hook (mm) that a look may miss and still speak against Moldability: smaller ones are
/// hardly made to hold anything.
const SURE: f64 = 0.35;

/// What MoldCraft sees where Moldability finds an undercut, on the mold it made or would make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Undercuts {
    /// Something holds a half there.
    Held,
    /// A side action takes out all that would.
    Freed,
    /// Nothing there wider than this (mm) holds a half.
    None { sees: f64 },
    /// It sees nothing, but would miss a hook up to this wide (mm), more than [`SURE`].
    TooCoarse { sees: f64 },
    /// A strip this wide (mm) that may be only the rounding of a parting between its rays, or may not.
    Unsure { wide: f64 },
}

impl Undercuts {
    /// What `look` saw at each finding, against the mold's own parting; `flat` looks again, against the
    /// flat one Moldability was asked with.
    pub fn seen(look: &Look, flat: impl Fn() -> Look) -> Vec<Self> {
        let flat = look.places.contains(&Place::Unsure).then(flat);
        let none = |sees: f64| if sees <= SURE { Undercuts::None { sees } } else { Undercuts::TooCoarse { sees } };
        look.places
            .iter()
            .enumerate()
            .map(|(i, place)| match (place, &flat) {
                (Place::Held, _) => Undercuts::Held,
                (Place::Freed, _) => Undercuts::Freed,
                (Place::Free, _) => none(look.sees),
                (Place::Unsure, Some(flat)) if look.sees <= SURE && look.only_rounding(flat, i) => Undercuts::None { sees: look.wide[i].max(look.sees) },
                (Place::Unsure, _) => Undercuts::Unsure { wide: look.wide[i] },
            })
            .collect()
    }

    /// With what the mold's own reply says. One that reports undercuts itself speaks against no finding,
    /// but for those a side action is seen to free.
    fn beside(self, reply: &Value) -> Self {
        let reports = reply["undercuts"].as_array().is_some_and(|a| !a.is_empty());
        if reports && self != Undercuts::Freed { Undercuts::Held } else { self }
    }
}

/// Whether `v` is an undercut of Moldability's to look at in the mold, and where it is.
fn undercut(v: &Value, kind: Kind) -> Option<Option<[f64; 3]>> {
    let rule = v["rule_id"].as_str().unwrap_or_default();
    let looked = kind != Kind::Silicone && kind.matters(rule) && matches!(rule, "MOLD-UNDERCUT" | "MOLD-STRIP") && v["severity"] != "note";
    looked.then(|| host::triple(&v["at"]))
}

/// A width for the user, rounded up.
fn tenths(mm: f64) -> f64 {
    plan::round((mm * 10.0 - 1e-6).ceil() / 10.0)
}

/// One finding of Moldability's. `own` says what MoldCraft sees there, for an [`undercut`].
fn finding(v: &Value, part: &str, asked: &Asked, own: Undercuts) -> Option<Finding> {
    let kind = asked.kind;
    let rule = v["rule_id"].as_str().unwrap_or_default();
    if !kind.matters(rule) {
        return None;
    }
    let mut rank = SEVERITIES.iter().position(|s| v["severity"] == s.0).unwrap_or(SEVERITIES.len() - 1);
    let was = rank;
    let mut fix = v["fix"].as_str().map(advice).filter(|f| !f.is_empty()).map(str::to_string);
    let note = SEVERITIES.len() - 1;
    let costly = note - 1;
    if own == Undercuts::Freed && rank < costly {
        rank = costly;
        fix = Some("A side action of this mold frees this place, and side actions cost money".into());
    } else if let Undercuts::None { sees } = own {
        fix = Some(format!(
            "Moldability calls this \"{}\", but MoldCraft looked at this place in the mold's own cavity and parting and found nothing wider than {} mm that holds: {}. Look at the place yourself before you change the part",
            SEVERITIES[rank].1.to_lowercase(),
            tenths(sees),
            asked.own.why_free()
        ));
        rank = note;
    } else if rule == "MOLD-UNDERCUT" {
        let more = match kind {
            Kind::Injection { slides: true } => "Or leave it to a side action or lifter: MoldCraft makes one where it can",
            Kind::Injection { slides: false } => "Or turn on Side actions, which free it where they can",
            Kind::Poured => "Or cast a flexible material, which bends out",
            Kind::Silicone => "The silicone bends past it, but the rigid mold round it may lock there: keep Removable doors on",
        };
        if kind == Kind::Silicone {
            (rank, fix) = (note, Some(more.into()));
        } else {
            let first = fix.map(|f| format!("{}. ", f.trim_end_matches('.'))).unwrap_or_default();
            let unseen = match own {
                Undercuts::TooCoarse { sees } => format!(". MoldCraft itself sees nothing that holds there, but on this part it could miss a hook up to {} mm wide", tenths(sees)),
                Undercuts::Unsure { wide } => format!(". MoldCraft itself can't tell: what it sees there is {} mm wide, at a parting it knows only roughly", tenths(wide)),
                _ => String::new(),
            };
            fix = Some(format!("{first}{more}{unseen}"));
        }
    }
    Some(Finding {
        lowered: rank > was,
        said: v["severity"].as_str().unwrap_or(SEVERITIES[rank].0).into(),
        rank,
        rule: rule.into(),
        part: part.into(),
        what: v["what"].as_str().unwrap_or(rule).into(),
        near: host::triple(&v["at"]).map(|p| p.map(|x| plan::round(x) + 0.0)),
        fix,
    })
}

/// What came of asking.
#[derive(Debug)]
struct Found {
    /// How far it got, for the reply.
    status: &'static str,
    /// Why nothing, or not every part, was checked.
    why: Vec<String>,
    version: Option<String>,
    /// The parts that were checked.
    checked: Vec<String>,
    findings: Vec<Finding>,
    left_out: u64,
    /// Outside and inside, degrees.
    draft: Option<(f64, f64)>,
    material: String,
}

impl Found {
    fn nothing(status: &'static str, why: String) -> Self {
        Found { status, why: vec![why], version: None, checked: Vec::new(), findings: Vec::new(), left_out: 0, draft: None, material: String::new() }
    }

    /// Puts together the answers for each part. `own` says what MoldCraft sees at each of the undercuts found
    /// on a part, by the part's place in `asked`; it is asked once a part, and only if there are any.
    fn read(asked: &Asked, version: &str, material: &str, answers: &[Value], own: &dyn Fn(usize, &[Option<[f64; 3]>]) -> Vec<Undercuts>) -> Self {
        let mut f = Found { status: "ready", why: Vec::new(), version: Some(version.into()), material: material.into(), ..Found::nothing("ready", String::new()) };
        for (k, ((part, _), a)) in asked.parts.iter().zip(answers).enumerate() {
            if a["schema"] != SCHEMA {
                f.why.push(format!("Moldability {version} answers in a way this MoldCraft does not know: update MoldCraft"));
            } else if a["checked"] != true {
                let error = a["error"].as_str().unwrap_or("it gave no reason");
                f.why.push(format!("Moldability did not check `{part}`: {error}"));
            } else {
                f.checked.push(part.clone());
                let all = a["findings"].as_array().map(Vec::as_slice).unwrap_or_default();
                let at: Vec<Option<[f64; 3]>> = all.iter().filter_map(|v| undercut(v, asked.kind)).collect();
                let mut seen = if at.is_empty() { Vec::new() } else { own(k, &at) }.into_iter();
                f.findings.extend(all.iter().filter_map(|v| {
                    let own = undercut(v, asked.kind).and_then(|_| seen.next()).unwrap_or(Undercuts::Held);
                    finding(v, part, asked, own)
                }));
                f.left_out += a["findings_left_out"].as_u64().unwrap_or(0);
                let used = &a["draft_used"];
                f.draft = f.draft.or(used["outside_deg"].as_f64().zip(used["inside_deg"].as_f64()));
            }
        }
        f.why.dedup();
        f.findings.sort_by_key(|x| x.rank);
        f
    }

    /// How many of each severity: "1 will fail, 3 costly".
    fn counts(&self) -> String {
        let counts: Vec<String> = SEVERITIES
            .iter()
            .enumerate()
            .filter_map(|(rank, (_, label))| {
                let n = self.findings.iter().filter(|f| f.rank == rank).count();
                (n > 0).then(|| format!("{n} {}", label.to_lowercase()))
            })
            .collect();
        if counts.is_empty() { "nothing found".into() } else { counts.join(", ") }
    }

    /// The first line: what was checked, how, and what was found.
    fn summary(&self, asked: &Asked) -> String {
        if self.checked.is_empty() {
            return self.why.join(" ");
        }
        let names: Vec<String> = self.checked.iter().map(|p| format!("`{p}`")).collect();
        let how = match asked.kind {
            Kind::Injection { .. } => format!("molded in {}", self.material.to_uppercase()),
            Kind::Poured => "for coming out of a rigid mold".into(),
            Kind::Silicone => "for undercuts".into(),
        };
        format!(
            "Moldability {} checked {} {how}, opening along {}: {}.",
            self.version.as_deref().unwrap_or_default(),
            names.join(", "),
            asked.frame.axis_name(),
            self.counts()
        )
    }

    /// What the numbers were, after the findings.
    fn numbers(&self, asked: &Asked) -> Vec<String> {
        let mut out = Vec::new();
        if self.checked.is_empty() {
            return out;
        }
        if let (Some((outside, inside)), true) = (self.draft, asked.kind != Kind::Silicone) {
            let own = asked.draft.map(|d| format!("; this tool's own Least draft is {}°", plan::round(d))).unwrap_or_default();
            out.push(format!("Draft Moldability asked for: {outside}° outside, {inside}° inside{own}"));
        }
        if self.left_out > 0 {
            out.push(format!("{} more findings, less serious, are not listed: open Moldability on the Inspect tab to see them", self.left_out));
        }
        out
    }

    /// The lines for a mold's notes: a summary, how the mold differs from what was asked about, the
    /// worst findings, and the numbers.
    fn notes(&self, asked: &Asked) -> Vec<String> {
        let mut out = vec![self.summary(asked)];
        out.extend(asked.own.context().filter(|_| !self.findings.is_empty()).map(str::to_string));
        // Beside the worst, any that is told as less than Moldability says: never left out unseen.
        let listed: Vec<&Finding> = self.findings.iter().enumerate().filter(|(i, f)| *i < IN_NOTES || f.lowered).map(|(_, f)| f).collect();
        out.extend(listed.iter().map(|f| f.line(asked.parts.len() > 1)));
        if self.findings.len() > listed.len() {
            out.push(format!("{} more findings: Check the part first lists them all", self.findings.len() - listed.len()));
        }
        if !self.checked.is_empty() {
            out.extend(self.why.iter().cloned());
        }
        out.extend(self.numbers(asked));
        out
    }

    fn json(&self, asked: &Asked) -> Value {
        json!({
            "status": self.status,
            "version": self.version,
            "checked": self.checked,
            "not_checked": self.why,
            "findings": self.findings.iter().map(Finding::json).collect::<Vec<_>>(),
            "findings_left_out": self.left_out,
            "material": if self.checked.is_empty() { Value::Null } else { json!(self.material) },
            "pull": format!("+{}", asked.frame.axis_name()),
            "parting": asked.parts.iter().map(|(p, h)| json!({"part": p, "at": plan::round(*h)})).collect::<Vec<_>>(),
            "draft_used": self.draft.map(|(outside, inside)| json!({"outside_deg": outside, "inside_deg": inside})),
        })
    }
}

/// Calls Moldability for each part, one host call each, and gives its answers. Only for a
/// [`Status::Ready`].
fn ask(asked: &Asked, approval: &str, folder: &str, material: &str) -> Result<Vec<Value>, PluginError> {
    let pull = format!("+{}", asked.frame.axis_name().to_lowercase());
    asked
        .parts
        .iter()
        .map(|(part, h)| {
            let params = json!({"process": "injection", "material": material, "pull": pull, "parting": h, "bodies": [part]});
            let mut reply = run("plugin.run", json!({"path": folder, "approval": approval, "entry": ENTRY, "params": params, "named": true}))?;
            Ok(reply["result"].take())
        })
        .collect()
}

/// Whether the mold's side actions take out what it traps in a column (u, v) of a part, between two
/// heights, all on the cavity as the part lies.
pub type Taken<'a> = dyn Fn(usize, f64, f64, Gap) -> bool + 'a;

/// A close look at the mold's own cavity of each part, at the places given (in the design).
type Looks<'a> = dyn Fn(usize, &[Option<[f64; 3]>], &Taken) -> Vec<Undercuts> + 'a;

/// The check in a build tool. It uses only host calls the mold leaves over, so the mold is the same
/// with and without it.
pub struct Check<'a> {
    asked: Asked,
    look: Box<Looks<'a>>,
    on: bool,
    done: bool,
    came: Option<Came>,
}

/// What came of a tool's check: its answers wait for the mold's own reply ([`Check::tell`]).
enum Came {
    Nothing(Found),
    Answers { version: String, material: String, answers: Vec<Value> },
}

impl<'a> Check<'a> {
    pub fn new(on: bool, asked: Asked, look: impl Fn(usize, &[Option<[f64; 3]>], &Taken) -> Vec<Undercuts> + 'a) -> Self {
        Check { asked, look: Box::new(look), on, done: false, came: None }
    }

    /// The host calls the check takes at most.
    pub fn calls(&self) -> usize {
        CALLS + self.asked.parts.len()
    }

    /// Checks, once, if this run has the host calls for it beside the `left` that the mold still
    /// needs; a later try may have. `at` is how far the run is.
    pub fn run(&mut self, at: f32, left: usize) -> Result<(), PluginError> {
        if !self.on || self.done || host::spent() + self.calls() + left > HOST_CALLS {
            return Ok(());
        }
        self.done = true;
        let mut kept = Kept::load();
        let Some((folder, material)) = kept.ready() else {
            return Ok(());
        };
        if forget_if_failed(&mut kept, false)? {
            let why = "The part was not checked first: asking Moldability stopped the last run, so its folder is forgotten. Use Check the part first again, with Moldability's folder";
            self.came = Some(Came::Nothing(Found::nothing("last_check_failed", why.into())));
            return Ok(());
        }
        if previewing()? {
            return Ok(());
        }
        step(at, "Checking the part with Moldability")?;
        self.came = Some(match status()? {
            Status::Ready(version, approval) => {
                let material = self.asked.kind.material(&material).to_string();
                Came::Answers { answers: ask(&self.asked, &approval, &folder, &material)?, version, material }
            }
            other => Came::Nothing(Found::nothing(other.name(), format!("The part was not checked first. {}", other.why()))),
        });
        Ok(())
    }

    /// The last try, with `left` host calls still to come, and the findings into the tool's reply:
    /// first in its `notes`, and all of them in `moldability`.
    pub fn last(&mut self, at: f32, left: usize) -> Result<(), PluginError> {
        self.run(at, left)?;
        // Reading the settings is a call too.
        if self.on && !self.done && host::spent() + 1 + left <= HOST_CALLS && Kept::load().ready().is_some() {
            let why = "The part was not checked first: this mold takes all the steps a run may make. Use Check the part first";
            self.came = Some(Came::Nothing(Found::nothing("no_steps_left", why.into())));
        }
        Ok(())
    }

    /// For a mold whose side actions take out what `taken` says.
    pub fn tell(&self, reply: &mut Value, taken: &Taken) {
        let read;
        let found = match &self.came {
            None => return,
            Some(Came::Nothing(found)) => found,
            Some(Came::Answers { version, material, answers }) => {
                read = Found::read(&self.asked, version, material, answers, &|k, at| (self.look)(k, at, taken).into_iter().map(|u| u.beside(reply)).collect());
                &read
            }
        };
        if let Some(notes) = reply["notes"].as_array_mut() {
            notes.splice(0..0, found.notes(&self.asked).into_iter().map(Value::from));
        }
        reply["moldability"] = found.json(&self.asked);
    }
}

/// The button's dialog.
#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub frame: Frame,
    pub parting: Parting,
    pub parting_face: Option<(String, [f64; 3])>,
    pub kind: Kind,
    pub material: String,
    pub folder: String,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let (parting, parting_face) = casting::flat_parting(p, p.get("parting").and_then(Value::as_str).unwrap_or("widest"))?;
        let material = p.get("material").and_then(Value::as_str).unwrap_or("pp");
        if !MATERIALS.contains(&material) {
            return Err(invalid("material", format!("`{material}` is not one of {}", MATERIALS.join(", "))));
        }
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            frame: casting::frame(p)?,
            parting,
            parting_face,
            kind: match p.get("mold").and_then(Value::as_str).unwrap_or("injection") {
                "injection" => Kind::Injection { slides: true },
                "poured" => Kind::Poured,
                "silicone" => Kind::Silicone,
                other => return Err(invalid("mold", format!("`{other}` is not injection, poured or silicone"))),
            },
            material: material.into(),
            folder: p.get("moldability_folder").and_then(Value::as_str).unwrap_or_default().trim().into(),
        })
    }
}

/// A mold tool with no side actions.
pub fn none_taken(_: usize, _: f64, _: f64, _: Gap) -> bool {
    false
}

/// A close look, one of so many `looks` in the run, at places of the design on the cavity `local` in the box
/// `within`, the part grown by `shrink` %, split by the plane at `h`.
pub fn look_flat(local: &Mesh, within: &Bounds, h: f64, (frame, shrink): (Frame, f64), looks: usize, at: &[Option<[f64; 3]>], taken: &dyn Fn(f64, f64, Gap) -> bool) -> Look {
    let at: Vec<_> = at.iter().map(|&p| on_cavity(p, frame, within, shrink)).collect();
    look::look(local, within, |_, _| (h, h, h), Closeness::flat(h, host::meshed_within()).one_of(looks), &at, taken, &|_, _| None)
}

/// What a tool with a flat parting and no side actions sees there.
pub fn seen_flat(local: &Mesh, within: &Bounds, h: f64, grown: (Frame, f64), looks: usize, at: &[Option<[f64; 3]>]) -> Vec<Undercuts> {
    let look = look_flat(local, within, h, grown, looks, at, &|_, _, _| false);
    Undercuts::seen(&look, || look.clone())
}

/// The part's name and the height of the parting plane, found the way the casting mold does; and its
/// mesh and box in the frame, and the plane there.
fn plane(o: &Options) -> Result<((String, f64), Mesh, Bounds, f64), PluginError> {
    let part = host::parts(&o.body, false)?.remove(0);
    let (min, max, _) = host::solid_box(&part)?;
    let (a, b) = (o.frame.local(min), o.frame.local(max));
    let bounds = Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) };
    let local = host::part_mesh(&part, min, max)?.local(o.frame);
    let survey = Survey::new(&local, bounds, GRID);
    let h = flat_height(o.parting, &o.parting_face, o.frame, &survey)?;
    Ok(((part, on_part(h, bounds.min[2], bounds.max[2], 0.0)), local, bounds, h))
}

/// The button. Whatever keeps the part from being checked is a normal reply that says what to do.
pub fn make(o: &Options) -> Result<Value, PluginError> {
    let not_checked = |status: &str, why: String| {
        json!({"summary": format!("Not checked. {why}"), "checked": false, "status": status, "findings": [], "notes": [], "host_calls": host::calls()})
    };
    if previewing()? {
        return Ok(not_checked("preview", "A preview can't ask Moldability".into()));
    }
    step(0.0, "Looking for Moldability")?;
    let (version, approval) = match status()? {
        Status::Ready(version, approval) => (version, approval),
        other => return Ok(not_checked(other.name(), other.why())),
    };
    let mut kept = Kept::load();
    let at = if o.folder.is_empty() {
        let stopped = forget_if_failed(&mut kept, true)?;
        match &kept.folder {
            Some(folder) => folder.clone(),
            None => {
                let why = if stopped {
                    "The last check with the folder kept from before stopped its run, so that folder is forgotten: give Moldability's folder again in this dialog"
                } else {
                    "SolidCraft does not tell MoldCraft where it is installed, so give Moldability's folder once in this dialog"
                };
                return Ok(not_checked("folder_needed", format!("Moldability {version} is ready. {why}. {FOLDERS}")));
            }
        }
    } else {
        // Typed: it is tried whatever failed before, and kept if it works.
        LOOKED.with(|l| l.set(true));
        match folder(&o.folder) {
            Ok(at) => at,
            Err(why) => return Ok(not_checked("wrong_folder", format!("Moldability's folder: {why}"))),
        }
    };
    step(0.2, "Finding the parting plane")?;
    let (part, local, bounds, h) = match plane(o) {
        Ok(found) => found,
        Err(PluginError::Unsupported(why)) => return Ok(not_checked("part", why)),
        Err(PluginError::InvalidInput(f)) => return Ok(not_checked("part", f.reason)),
        Err(e) => return Err(e),
    };
    let asked = Asked { parts: vec![part], frame: o.frame, kind: o.kind, own: Own::AsAsked, draft: None };
    step(0.4, "Checking the part with Moldability")?;
    let material = o.kind.material(&o.material);
    let answers = ask(&asked, &approval, &at, material)?;
    let found = Found::read(&asked, &version, material, &answers, &|_, at| seen_flat(&local, &bounds, h, (o.frame, 0.0), 1, at));
    // The call worked, so the folder is right.
    Kept { folder: Some(at), material: Some(o.material.clone()), package: PACKAGE.to_string() }.save();
    step(1.0, "Done")?;
    let mut notes: Vec<String> = found.findings.iter().map(|f| f.line(false)).collect();
    let plastic = matches!(o.kind, Kind::Injection { .. });
    if plastic && found.findings.iter().any(|f| f.rule == "MOLD-UNDERCUT" && f.rank < SEVERITIES.len() - 1) {
        notes.push("This was asked with a flat parting. The injection mold's parting follows the outline unless you choose a flat one, and that can free an undercut found here".into());
    }
    notes.extend(found.numbers(&asked));
    let mut reply = found.json(&asked);
    reply["checked"] = json!(!found.checked.is_empty());
    reply["part"] = json!(asked.parts[0].0);
    reply["notes"] = json!(notes);
    reply["host_calls"] = json!(host::calls());
    let mut out = json!({"summary": if found.checked.is_empty() { format!("Not checked. {}", found.summary(&asked)) } else { found.summary(&asked) }});
    if let (Some(out), Value::Object(rest)) = (out.as_object_mut(), reply) {
        out.extend(rest);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "f7ea";
    const HELD: Undercuts = Undercuts::Held;
    const FREE: Undercuts = Undercuts::None { sees: 0.15 };

    /// The same at every place.
    fn all(own: Undercuts) -> impl Fn(usize, &[Option<[f64; 3]>]) -> Vec<Undercuts> {
        move |_, at| vec![own; at.len()]
    }

    fn list(version: &str, disabled: bool) -> Value {
        json!({"plugins": [
            {"manifest": {"id": "solidcraft-mold", "version": "1.0.0"}, "commands": [], "disabled": false},
            {"manifest": {"id": "moldability", "version": version, "runtime": {"limits": {"memory_mib": 512}}}, "commands": [], "disabled": disabled}
        ]})
    }

    fn asked(kind: Kind) -> Asked {
        Asked { parts: vec![("Box".into(), 0.0)], frame: Frame::new(2), kind, own: Own::AsAsked, draft: Some(1.0) }
    }

    /// Moldability's answer on the box with a window, shortened.
    fn window() -> Value {
        json!({"schema": 1, "checked": true, "draft_used": {"outside_deg": 0.5, "inside_deg": 1.0}, "findings_left_out": 0, "findings": [
            {"rule_id": "MOLD-CORNER", "severity": "note", "what": "Corner radius: 8 sharp inside edges", "at": null, "fix": "Round the inside corner.", "row": null},
            {"rule_id": "MOLD-DRAFT", "severity": "costly", "what": "Face without enough draft: outside faces have 0.00 deg", "at": [0.0, 0.0, 10.15],
             "fix": "Add draft to 0.5 deg about the parting plane; SolidCraft step: {\"command\":\"solid.draft\",\"params\":{}}"},
            {"rule_id": "MOLD-UNDERCUT", "severity": "will_fail", "what": "Face that the pull cannot release: faces F11, F12", "at": [-2.5e-16, 19.152, 10.923],
             "fix": "Open the feature toward the pull (a slot through the wall, or an inclined wall)."}
        ]})
    }

    #[test]
    fn moldability_is_found_in_the_list_or_not() {
        assert!(installed(&json!({"plugins": []})).is_none());
        assert!(installed(&json!({"plugins": [{"manifest": {"id": "other"}}]})).is_none());
        let there = list("0.3.8", false);
        assert!(installed(&there).is_some_and(|(m, off)| m["version"] == "0.3.8" && !off));
        assert!(installed(&list("0.3.8", true)).is_some_and(|(_, off)| off));
    }

    #[test]
    fn an_older_moldability_has_no_entry_for_other_plugins() {
        assert_eq!(approval(&json!({"tools": []})), None);
        assert_eq!(approval(&json!({"tools": [{"plugin": "moldability", "entry": "check", "approval": HASH}]})), None);
        assert_eq!(approval(&json!({"tools": [{"plugin": "moldability", "entry": "check-part", "approval": HASH}]})), Some(HASH.into()));
    }

    #[test]
    fn only_this_package_with_its_memory_approved_is_called() {
        let l = list("0.3.8", false);
        let m = installed(&l).unwrap().0;
        let grants = |id: &str, status: &str, hash: &str, memory: Value| json!({"grants": [{"id": id, "status": status, "package_hash": hash, "memory_mib": memory}]});
        assert!(approved(&grants(ID, "current", HASH, json!(512)), m, HASH));
        // No record (revoked), installed without approving, too little, another package, an old record.
        assert!(!approved(&json!({"grants": []}), m, HASH));
        assert!(!approved(&grants(ID, "current", HASH, Value::Null), m, HASH));
        assert!(!approved(&grants(ID, "current", HASH, json!(256)), m, HASH));
        assert!(!approved(&grants(ID, "current", "0000", json!(512)), m, HASH));
        assert!(!approved(&grants(ID, "stale", HASH, json!(512)), m, HASH));
        assert!(!approved(&grants("other", "current", HASH, json!(512)), m, HASH));
        // One that asks for no more than any plugin may use needs no approval of it.
        let small = json!({"runtime": {"limits": {"memory_mib": 64}}});
        assert!(approved(&grants(ID, "current", HASH, Value::Null), &small, HASH));
    }

    #[test]
    fn every_status_says_what_to_do() {
        let v = || "0.3.3".to_string();
        assert!(Status::Missing.why().contains(WHERE));
        assert!(Status::Off(v()).why().contains("turn it on"));
        assert!(Status::Older(v()).why().contains("update it"));
        assert!(Status::NotApproved(v()).why().contains("install it again"));
    }

    #[test]
    fn a_folder_is_a_whole_path_to_moldability() {
        let ok = |t: &str, want: &str| assert_eq!(folder(t).as_deref(), Ok(want), "{t}");
        ok("/a/plugins/moldability", "/a/plugins/moldability");
        ok(" \"/a b/plugins/moldability/\" ", "/a b/plugins/moldability");
        ok("/a/plugins", "/a/plugins/moldability");
        ok("C:\\x\\plugins\\moldability\\", "C:\\x\\plugins\\moldability");
        ok("C:\\x\\plugins", "C:\\x\\plugins\\moldability");
        ok("\\\\server\\plugins\\moldability", "\\\\server\\plugins\\moldability");
        for t in ["moldability", "~/plugins/moldability", "/a/plugins/solidcraft-mold", "/", "C:", "%LOCALAPPDATA%\\SolidCraft\\plugins\\moldability"] {
            assert!(folder(t).is_err(), "{t}");
        }
    }

    const HERE: &str = "/a/plugins/moldability";

    fn kept() -> Kept {
        Kept { folder: Some(HERE.into()), material: Some("abs".into()), package: PACKAGE.to_string() }
    }

    #[test]
    fn the_tools_wait_for_the_button_after_an_update() {
        assert_eq!(Kept::read(&kept().json()), kept());
        assert_eq!(kept().ready(), Some((HERE.into(), "abs".into())));
        // Another package kept it: the button still knows the folder.
        let other = Kept { package: "1".into(), ..kept() };
        assert!(other.ready().is_none() && other.folder.is_some());
        for (k, bad) in [("material", json!("wood")), ("folder", json!("here")), ("folder", Value::Null)] {
            let mut v = kept().json();
            v[k] = bad;
            assert!(Kept::read(&v).ready().is_none(), "{k}");
        }
        assert_eq!(Kept::read(&Value::Null), Kept::default());
    }

    #[test]
    fn a_check_that_ended_its_run_loses_the_kept_folder_and_no_other() {
        let last = |entry: &str, m: &str| json!({"failure": {"entry": entry, "at_ms": 1, "message": m}});
        let at = |folder: &str| format!("MoldCraft: command plugin.run failed: plugin: {folder}/plugin.json: No such file or directory");
        for button in [false, true] {
            for entry in ["casting-mold", ENTRY] {
                assert!(ended_by(&last(entry, &at(HERE)), HERE, button));
                // A wrong folder typed in the button: the good one stays.
                assert!(!ended_by(&last(entry, &at("/b/plugins/moldability")), HERE, button));
                assert!(!ended_by(&last(entry, "MoldCraft: command solid.combine failed"), HERE, button));
            }
            assert!(!ended_by(&json!({"failure": null}), HERE, button));
            assert!(ended_by(&last("casting-mold", "MoldCraft: command plugin.list is not granted"), HERE, button));
        }
        // From the button and naming no folder: it may have been a typed one.
        let unnamed = last(ENTRY, "MoldCraft: command plugin.run failed: No such file or directory");
        assert!(!ended_by(&unnamed, HERE, false) && ended_by(&unnamed, HERE, true));
    }

    #[test]
    fn an_undercut_this_mold_does_not_have_is_a_note_that_says_why() {
        let slides = Kind::Injection { slides: true };
        for (own, why, context) in [
            (Own::AsAsked, "the two plugins disagree", false),
            (Own::WithInsert, "the insert fills", true),
            (Own::HollowFilled, "hollow is filled", true),
            (Own::FollowsOutline, "follows the outline", true),
        ] {
            let a = Asked { own, ..asked(slides) };
            let f = Found::read(&a, "0.3.8", "pp", &[window()], &all(FREE));
            assert_eq!(f.counts(), "1 costly, 2 note");
            let notes = f.notes(&a);
            // How the mold differs comes before the findings.
            assert_eq!(notes[1].starts_with("Moldability "), context, "{}", notes[1]);
            let line = notes.iter().find(|n| n.contains("cannot release")).unwrap();
            assert!(line.starts_with("Note: ") && line.contains("calls this \"will fail\"") && line.contains("wider than 0.2 mm") && line.contains(why), "{line}");
            assert!(!line.contains("Open the feature"), "{line}");
            let undercut = f.findings.iter().find(|x| x.rule == "MOLD-UNDERCUT").unwrap().json();
            assert_eq!((undercut["severity"].as_str(), undercut["moldability_severity"].as_str()), (Some("note"), Some("will_fail")));
            // Something does hold, or the look can't tell: it stays a failure, whatever the mold.
            for (own, says) in [(HELD, None), (Undercuts::TooCoarse { sees: 0.61 }, Some("could miss a hook up to 0.7 mm wide")), (Undercuts::Unsure { wide: 1.0 }, Some("is 1 mm wide"))] {
                let f = Found::read(&a, "0.3.8", "pp", &[window()], &all(own));
                assert_eq!(f.counts(), "1 will fail, 1 costly, 1 note");
                let line = f.findings[0].line(false);
                assert!(line.contains("Open the feature") && line.contains("MoldCraft itself") == says.is_some() && line.contains(says.unwrap_or_default()), "{line}");
            }
        }
    }

    #[test]
    fn a_look_that_could_miss_a_small_hook_does_not_speak_against_moldability() {
        use Place::*;
        let look = |place: Place, wide: f64, sees: f64| Look { places: vec![place], wide: vec![wide], sees };
        let seen = |own: Look, flat: Look| Undercuts::seen(&own, || flat.clone())[0];
        let flat = || look(Held, 5.0, 0.15);
        assert_eq!(seen(look(Free, 0.0, 0.15), flat()), Undercuts::None { sees: 0.15 });
        assert_eq!(seen(look(Free, 0.0, 0.6), flat()), Undercuts::TooCoarse { sees: 0.6 });
        assert_eq!(seen(look(Held, 0.5, 0.15), flat()), Undercuts::Held);
        assert_eq!(seen(look(Freed, 0.0, 0.6), flat()), Undercuts::Freed);
        // A narrow strip of what a flat parting holds is its rounding; one as wide is a hook.
        assert_eq!(seen(look(Unsure, 0.5, 0.15), flat()), Undercuts::None { sees: 0.5 });
        assert_eq!(seen(look(Unsure, 0.9, 0.15), look(Held, 1.0, 0.15)), Undercuts::Unsure { wide: 0.9 });
        assert_eq!(seen(look(Unsure, 1.2, 0.15), flat()), Undercuts::Unsure { wide: 1.2 });
        assert_eq!(seen(look(Unsure, 0.5, 0.15), look(Free, 0.0, 0.15)), Undercuts::Unsure { wide: 0.5 });
        // One flat look for all, and only if it is needed.
        let l = Look { places: vec![Unsure, Free, Unsure], wide: vec![0.5, 0.0, 0.5], sees: 0.15 };
        let looks = Cell::new(0);
        let flat = || {
            looks.set(looks.get() + 1);
            Look { places: vec![Held; 3], wide: vec![5.0; 3], sees: 0.15 }
        };
        assert_eq!((Undercuts::seen(&l, flat).len(), looks.get()), (3, 1));
    }

    #[test]
    fn a_mold_that_reports_undercuts_itself_speaks_against_none_but_a_freed_one() {
        let cut = json!({"undercuts": [{"near": [0, 0, 0]}]});
        assert_eq!(FREE.beside(&cut), HELD);
        assert_eq!(Undercuts::Freed.beside(&cut), Undercuts::Freed);
        assert_eq!(FREE.beside(&json!({"undercuts": []})), FREE);
    }

    #[test]
    fn a_side_action_for_one_undercut_does_not_play_down_another() {
        // The window has a slide, the bead inside the other wall has none.
        let mut v = window();
        let bead = json!({"rule_id": "MOLD-UNDERCUT", "severity": "will_fail", "what": "Face that the pull cannot release: faces F20", "at": [0.0, -17.6, 2.5], "fix": "x"});
        v["findings"].as_array_mut().unwrap().push(bead);
        let a = asked(Kind::Injection { slides: true });
        let look = |_: usize, at: &[Option<[f64; 3]>]| at.iter().map(|p| if p.unwrap()[1] > 0.0 { Undercuts::Freed } else { HELD }).collect();
        let f = Found::read(&a, "0.3.8", "pp", &[v], &look);
        assert_eq!(f.counts(), "1 will fail, 2 costly, 1 note");
        assert!(f.findings[0].what.contains("F20"));
    }

    #[test]
    fn a_finding_told_as_less_is_never_left_out_of_the_notes() {
        let mut v = window();
        let ribs = (0..8).map(|k| json!({"rule_id": "MOLD-RIB", "severity": "costly", "what": format!("rib {k}")}));
        v["findings"].as_array_mut().unwrap().extend(ribs);
        let a = asked(Kind::Injection { slides: true });
        let notes = Found::read(&a, "0.3.8", "pp", &[v], &all(FREE)).notes(&a);
        assert!(notes.iter().any(|n| n.contains("calls this \"will fail\"")), "{notes:?}");
        assert!(notes.iter().any(|n| n.starts_with("5 more findings: ")), "{notes:?}");
    }

    #[test]
    fn a_place_of_the_design_is_found_on_the_grown_cavity() {
        // A part from 0 to 100 grown by 2 % about its middle.
        let grown = Bounds { min: [-1.0; 3], max: [101.0; 3] };
        assert_eq!(on_cavity(Some([100.0, 50.0, 0.0]), Frame::new(2), &grown, 2.0), Some([101.0, 50.0, -1.0]));
        assert_eq!(on_cavity(None, Frame::new(2), &grown, 2.0), None);
    }

    #[test]
    fn an_undercut_that_side_actions_free_costs_money_and_does_not_fail() {
        let a = asked(Kind::Injection { slides: true });
        let f = Found::read(&a, "0.3.8", "pp", &[window()], &all(Undercuts::Freed));
        assert_eq!(f.counts(), "2 costly, 1 note");
        let line = f.findings.iter().find(|x| x.rule == "MOLD-UNDERCUT").unwrap().line(false);
        assert!(line.starts_with("Costly: ") && line.contains("side actions cost money") && !line.contains("Open the feature"), "{line}");
    }

    #[test]
    fn each_part_is_looked_at_by_itself_and_only_for_an_undercut() {
        let a = Asked { parts: vec![("Lid".into(), 0.0), ("Knob".into(), 2.0)], ..asked(Kind::Poured) };
        let f = Found::read(&a, "0.3.8", "ps", &[window(), window()], &|k, at| vec![if k == 1 { HELD } else { FREE }; at.len()]);
        let failing: Vec<&str> = f.findings.iter().filter(|x| x.rank == 1).map(|x| x.part.as_str()).collect();
        assert_eq!(failing, ["Knob"]);
        let looks = std::cell::Cell::new(0);
        let look = |_: usize, at: &[Option<[f64; 3]>]| {
            looks.set(looks.get() + 1);
            vec![FREE; at.len()]
        };
        let costly = json!({"schema": 1, "checked": true, "findings": [{"rule_id": "MOLD-DRAFT", "severity": "costly", "what": "x"}]});
        let f = Found::read(&a, "0.3.8", "ps", &[costly.clone(), costly], &look);
        assert_eq!((f.counts().as_str(), looks.get()), ("2 costly", 0));
        // An undercut that the plastic strips off is one too, and two on a part are one look.
        let strip = json!({"schema": 1, "checked": true, "findings": [
            {"rule_id": "MOLD-STRIP", "severity": "costly", "what": "x"}, {"rule_id": "MOLD-UNDERCUT", "severity": "will_fail", "what": "y"}]});
        let f = Found::read(&asked(Kind::Injection { slides: false }), "0.3.8", "pp", &[strip], &look);
        assert_eq!((f.counts().as_str(), looks.get()), ("2 note", 1));
    }

    #[test]
    fn the_worst_finding_comes_first_in_plain_words() {
        let a = asked(Kind::Injection { slides: true });
        let f = Found::read(&a, "0.3.8", "pp", &[window()], &all(HELD));
        assert_eq!(f.counts(), "1 will fail, 1 costly, 1 note");
        let notes = f.notes(&a);
        assert_eq!(notes[0], "Moldability 0.3.8 checked `Box` molded in PP, opening along Z: 1 will fail, 1 costly, 1 note.");
        assert!(notes[1].starts_with("Will fail: Face that the pull cannot release: faces F11, F12, near (0, 19.152, 10.923). Open the feature"), "{}", notes[1]);
        assert!(notes[1].ends_with("an inclined wall). Or leave it to a side action or lifter: MoldCraft makes one where it can"), "{}", notes[1]);
        assert!(notes[2].starts_with("Costly: ") && notes[2].ends_with("Add draft to 0.5 deg about the parting plane"), "{}", notes[2]);
        assert_eq!(notes[3], "Note: Corner radius: 8 sharp inside edges. Round the inside corner.");
        assert_eq!(notes[4], "Draft Moldability asked for: 0.5° outside, 1° inside; this tool's own Least draft is 1°");
        assert_eq!(notes.len(), 5);
    }

    #[test]
    fn a_poured_or_silicone_mold_leaves_out_what_only_plastic_needs() {
        let a = asked(Kind::Poured);
        let f = Found::read(&a, "0.3.8", "ps", &[window()], &all(HELD));
        assert_eq!(f.counts(), "1 will fail, 1 costly");
        assert!(f.findings[0].line(false).ends_with("Or cast a flexible material, which bends out"));
        // Silicone bends past an undercut, so it is no failure there.
        let a = asked(Kind::Silicone);
        let f = Found::read(&a, "0.3.8", "ps", &[window()], &all(HELD));
        assert_eq!(f.counts(), "1 note");
        assert!(f.findings[0].line(false).contains("silicone bends past it"));
        assert!(f.numbers(&a).is_empty());
    }

    #[test]
    fn a_part_that_was_not_checked_is_not_called_good() {
        let a = Asked { parts: vec![("Lid".into(), 0.0), ("Knob".into(), 2.0)], ..asked(Kind::Injection { slides: true }) };
        let no = json!({"schema": 1, "checked": false, "error": "The design has no body `Knob`.", "what_to_do": "x"});
        let f = Found::read(&a, "0.3.8", "pp", &[window(), no.clone()], &all(HELD));
        let notes = f.notes(&a);
        assert!(notes[0].contains("checked `Lid` molded") && !notes[0].contains("Knob"), "{}", notes[0]);
        assert!(notes[1].starts_with("Will fail on `Lid`: "));
        assert!(notes.iter().any(|n| n == "Moldability did not check `Knob`: The design has no body `Knob`."));
        // Neither of them: no count, and no draft.
        let f = Found::read(&a, "0.3.8", "pp", &[no.clone(), no], &all(HELD));
        assert!(f.notes(&a).iter().all(|n| !n.contains("nothing found") && !n.contains("Draft")));
        // A reply from a later Moldability is not guessed at.
        let f = Found::read(&a, "9.0.0", "pp", &[json!({"schema": 2}), json!({"schema": 2})], &all(HELD));
        assert_eq!(f.notes(&a).len(), 1);
        assert!(f.summary(&a).contains("update MoldCraft"));
    }

    #[test]
    fn long_lists_are_cut_in_the_notes_only() {
        let many: Vec<Value> = (0..9).map(|k| json!({"rule_id": "MOLD-RIB", "severity": "costly", "what": format!("rib {k}")})).collect();
        let a = asked(Kind::Injection { slides: false });
        let f = Found::read(&a, "0.3.8", "pp", &[json!({"schema": 1, "checked": true, "findings": many, "findings_left_out": 3})], &all(HELD));
        let notes = f.notes(&a);
        assert_eq!(notes.iter().filter(|n| n.starts_with("Costly")).count(), IN_NOTES);
        assert!(notes.iter().any(|n| n.starts_with("4 more findings: ")) && notes.iter().any(|n| n.starts_with("3 more findings, less serious")));
        assert_eq!(f.json(&a)["findings"].as_array().unwrap().len(), 9);
    }

    #[test]
    fn a_height_on_the_grown_cavity_goes_back_to_the_part() {
        // A part from 0 to 20 grown by 2 %: from -0.2 to 20.2.
        assert_eq!(on_part(-0.2, -0.2, 20.2, 2.0), 0.0);
        assert_eq!(on_part(20.2, -0.2, 20.2, 2.0), 20.0);
        assert_eq!(on_part(10.0, -0.2, 20.2, 2.0), 10.0);
        assert_eq!(on_part(1e-13, 0.0, 20.0, 0.0), 0.0);
    }

    #[test]
    fn the_dialog_offers_the_materials_the_code_takes() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entry = manifest["runtime"]["entries"].as_array().unwrap().iter().find(|e| e["name"] == "check-part").unwrap().clone();
        let offered: Vec<&str> = entry["input_schema"]["properties"]["material"]["oneOf"].as_array().unwrap().iter().map(|m| m["const"].as_str().unwrap()).collect();
        assert_eq!(offered, MATERIALS);
    }
}
