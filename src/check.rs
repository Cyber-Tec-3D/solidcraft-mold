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
//! for nothing: `plugin.list` itself ends the run of a user who did not allow the permission. If a
//! check does end a run (the folder moved, or the permission was taken back), the next run sees it in
//! `plugin.last_failure`, which needs no permission, and forgets the folder.
//!
//! Reading the replies and the wording are pure, and unit tested.

use crate::casting::{self, flat_height};
use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::user_storage;
use crate::host::{self, run, step};
use crate::invalid;
use crate::plan::{self, Bounds, Frame, Parting};
use crate::survey::Survey;
use serde_json::{Value, json};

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
/// Host calls of a check beside the one for each part: the preview, the last failure, the step, the
/// three questions about Moldability, and one to spare. SolidCraft does not count reading the settings.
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

/// What a check that worked leaves for the next one.
struct Remembered {
    folder: String,
    material: String,
    /// By this very package of MoldCraft.
    here: bool,
}

fn remembered() -> Result<Option<Remembered>, PluginError> {
    let Some(text) = user_storage::get(KEY)? else {
        return Ok(None);
    };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(recalled(&v))
}

fn recalled(v: &Value) -> Option<Remembered> {
    let material = v["material"].as_str().filter(|m| MATERIALS.contains(m))?;
    Some(Remembered { folder: folder(v["folder"].as_str()?).ok()?, material: material.to_string(), here: v["package"] == PACKAGE.to_string() })
}

fn remember(folder: &str, material: &str) -> Result<(), PluginError> {
    user_storage::set(KEY, &json!({"folder": folder, "material": material, "package": PACKAGE.to_string()}).to_string())
}

fn forget() -> Result<(), PluginError> {
    user_storage::remove(KEY).map(|_| ())
}

/// Whether MoldCraft's last run was ended by asking about or calling Moldability, in a reply of
/// `plugin.last_failure`.
fn ended_by_the_check(last: &Value) -> bool {
    let message = last["failure"]["message"].as_str().unwrap_or_default();
    ["plugin.list", "plugin.tools", "plugin.grants", "plugin.run"].iter().any(|c| message.contains(&format!("command {c}")))
}

/// Whether this run is a dialog's preview, where plugins can't be called.
fn previewing() -> Result<bool, PluginError> {
    Ok(run("plugin.preview", json!({}))?["preview"] == true)
}

/// What is asked about: each part with the height of its flat parting plane along the pull, a
/// coordinate of the design.
#[derive(Clone, Debug)]
pub struct Asked {
    pub parts: Vec<(String, f64)>,
    pub frame: Frame,
    pub kind: Kind,
    /// The mold's parting follows the outline, so the flat one asked about is not the mold's.
    pub follows: bool,
    /// The tool's own Least draft, degrees.
    pub draft: Option<f64>,
}

/// A height on a cavity grown by `shrink` % about the middle of its box, back on the part itself.
/// Rounded, so a plane at the part's base is at its base.
pub fn on_part(h: f64, low: f64, high: f64, shrink: f64) -> f64 {
    let middle = (low + high) / 2.0;
    ((middle + (h - middle) / (1.0 + shrink / 100.0)) * 1e6).round() / 1e6
}

/// What Moldability's `severity` means, worst first.
const SEVERITIES: [(&str, &str); 4] = [("unsafe", "Unsafe"), ("will_fail", "Will fail"), ("costly", "Costly"), ("note", "Note")];

#[derive(Clone, Debug)]
struct Finding {
    /// Its place in [`SEVERITIES`].
    rank: usize,
    rule: String,
    part: String,
    what: String,
    near: Option<[f64; 3]>,
    fix: Option<String>,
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
        json!({"severity": SEVERITIES[self.rank].0, "part": self.part, "what": self.what, "near": self.near, "fix": self.fix, "rule": self.rule})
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

fn finding(v: &Value, part: &str, kind: Kind) -> Option<Finding> {
    let rule = v["rule_id"].as_str().unwrap_or_default();
    if !kind.matters(rule) {
        return None;
    }
    let mut rank = SEVERITIES.iter().position(|s| v["severity"] == s.0).unwrap_or(SEVERITIES.len() - 1);
    let mut fix = v["fix"].as_str().map(advice).filter(|f| !f.is_empty()).map(str::to_string);
    if rule == "MOLD-UNDERCUT" {
        let more = match kind {
            Kind::Injection { slides: true } => "Or leave it to a side action or lifter: MoldCraft makes one where it can",
            Kind::Injection { slides: false } => "Or turn on Side actions, which free it where they can",
            Kind::Poured => "Or cast a flexible material, which bends out",
            Kind::Silicone => "The silicone bends past it, but the rigid mold round it may lock there: keep Removable doors on",
        };
        if kind == Kind::Silicone {
            (rank, fix) = (SEVERITIES.len() - 1, Some(more.into()));
        } else {
            let first = fix.map(|f| format!("{}. ", f.trim_end_matches('.'))).unwrap_or_default();
            fix = Some(format!("{first}{more}"));
        }
    }
    Some(Finding {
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

    /// Puts together the answers for each part.
    fn read(asked: &Asked, version: &str, material: &str, answers: &[Value]) -> Self {
        let mut f = Found { status: "ready", why: Vec::new(), version: Some(version.into()), material: material.into(), ..Found::nothing("ready", String::new()) };
        for ((part, _), a) in asked.parts.iter().zip(answers) {
            if a["schema"] != SCHEMA {
                f.why.push(format!("Moldability {version} answers in a way this MoldCraft does not know: update MoldCraft"));
            } else if a["checked"] != true {
                let error = a["error"].as_str().unwrap_or("it gave no reason");
                f.why.push(format!("Moldability did not check `{part}`: {error}"));
            } else {
                f.checked.push(part.clone());
                f.findings.extend(a["findings"].as_array().into_iter().flatten().filter_map(|v| finding(v, part, asked.kind)));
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
        if asked.follows {
            out.push("Moldability checked with a flat parting at the part's widest section; the mold's parting follows the outline".into());
        }
        if self.left_out > 0 {
            out.push(format!("{} more findings, less serious, are not listed: open Moldability on the Inspect tab to see them", self.left_out));
        }
        out
    }

    /// The lines for a mold's notes: a summary, the worst findings, and the numbers.
    fn notes(&self, asked: &Asked) -> Vec<String> {
        let mut out = vec![self.summary(asked)];
        out.extend(self.findings.iter().take(IN_NOTES).map(|f| f.line(asked.parts.len() > 1)));
        if self.findings.len() > IN_NOTES {
            out.push(format!("{} more findings: Check the part first lists them all", self.findings.len() - IN_NOTES));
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

/// Calls Moldability for each part, one host call each. Only for a [`Status::Ready`].
fn ask(asked: &Asked, version: &str, approval: &str, folder: &str, chosen: &str) -> Result<Found, PluginError> {
    let material = asked.kind.material(chosen);
    let pull = format!("+{}", asked.frame.axis_name().to_lowercase());
    let answers = asked
        .parts
        .iter()
        .map(|(part, h)| {
            let params = json!({"process": "injection", "material": material, "pull": pull, "parting": h, "bodies": [part]});
            let mut reply = run("plugin.run", json!({"path": folder, "approval": approval, "entry": ENTRY, "params": params, "named": true}))?;
            Ok(reply["result"].take())
        })
        .collect::<Result<Vec<_>, PluginError>>()?;
    Ok(Found::read(asked, version, material, &answers))
}

/// The check in a build tool. It uses only host calls the mold leaves over, so the mold is the same
/// with and without it.
pub struct Check {
    asked: Asked,
    on: bool,
    done: bool,
    found: Option<Found>,
}

impl Check {
    pub fn new(on: bool, asked: Asked) -> Self {
        Check { asked, on, done: false, found: None }
    }

    /// The host calls the check takes at most.
    pub fn calls(&self) -> usize {
        CALLS + self.asked.parts.len()
    }

    /// Checks, once, if this run has the host calls for it beside the `left` that the mold still
    /// needs; a later try may have. `at` is how far the run is.
    pub fn run(&mut self, at: f32, left: usize) -> Result<(), PluginError> {
        if !self.on || self.done || host::calls() + self.calls() + left > HOST_CALLS {
            return Ok(());
        }
        self.done = true;
        let Some(r) = remembered()?.filter(|r| r.here) else {
            return Ok(());
        };
        if previewing()? {
            return Ok(());
        }
        if ended_by_the_check(&run("plugin.last_failure", json!({}))?) {
            forget()?;
            let why = "The part was not checked first: asking Moldability stopped the last run. Use Check the part first again, with Moldability's folder";
            self.found = Some(Found::nothing("last_check_failed", why.into()));
            return Ok(());
        }
        step(at, "Checking the part with Moldability")?;
        self.found = Some(match status()? {
            Status::Ready(version, approval) => ask(&self.asked, &version, &approval, &r.folder, &r.material)?,
            other => Found::nothing(other.name(), format!("The part was not checked first. {}", other.why())),
        });
        Ok(())
    }

    /// The last try, with `left` host calls still to come, and the findings into the tool's reply:
    /// first in its `notes`, and all of them in `moldability`.
    pub fn last(&mut self, at: f32, left: usize) -> Result<(), PluginError> {
        self.run(at, left)?;
        if self.on && !self.done && host::calls() + left <= HOST_CALLS && remembered()?.is_some_and(|r| r.here) {
            self.found = Some(Found::nothing("no_steps_left", "The part was not checked first: this mold takes all the steps a run may make. Use Check the part first".into()));
        }
        Ok(())
    }

    pub fn tell(&self, reply: &mut Value) {
        let Some(found) = &self.found else {
            return;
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

/// The part's name and the height of the parting plane, found the way the casting mold does.
fn plane(o: &Options) -> Result<(String, f64), PluginError> {
    let part = host::parts(&o.body, false)?.remove(0);
    let (min, max, _) = host::solid_box(&part)?;
    let (a, b) = (o.frame.local(min), o.frame.local(max));
    let bounds = Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) };
    let local = host::part_mesh(&part, min, max)?.local(o.frame);
    let h = flat_height(o.parting, &o.parting_face, o.frame, &Survey::new(&local, bounds, GRID))?;
    Ok((part, on_part(h, bounds.min[2], bounds.max[2], 0.0)))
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
    let at = if o.folder.is_empty() {
        match remembered()? {
            Some(r) => r.folder,
            None => {
                return Ok(not_checked(
                    "folder_needed",
                    format!("Moldability {version} is ready. SolidCraft does not tell MoldCraft where it is installed, so give Moldability's folder once in this dialog. {FOLDERS}"),
                ));
            }
        }
    } else {
        match folder(&o.folder) {
            Ok(at) => at,
            Err(why) => return Ok(not_checked("wrong_folder", format!("Moldability's folder: {why}"))),
        }
    };
    step(0.2, "Finding the parting plane")?;
    let part = match plane(o) {
        Ok(part) => part,
        Err(PluginError::Unsupported(why)) => return Ok(not_checked("part", why)),
        Err(PluginError::InvalidInput(f)) => return Ok(not_checked("part", f.reason)),
        Err(e) => return Err(e),
    };
    let asked = Asked { parts: vec![part], frame: o.frame, kind: o.kind, follows: false, draft: None };
    step(0.4, "Checking the part with Moldability")?;
    let found = ask(&asked, &version, &approval, &at, &o.material)?;
    // The call worked, so the folder is right.
    remember(&at, &o.material)?;
    step(1.0, "Done")?;
    let mut notes: Vec<String> = found.findings.iter().map(|f| f.line(false)).collect();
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

    fn list(version: &str, disabled: bool) -> Value {
        json!({"plugins": [
            {"manifest": {"id": "solidcraft-mold", "version": "1.0.0"}, "commands": [], "disabled": false},
            {"manifest": {"id": "moldability", "version": version, "runtime": {"limits": {"memory_mib": 512}}}, "commands": [], "disabled": disabled}
        ]})
    }

    fn asked(kind: Kind) -> Asked {
        Asked { parts: vec![("Box".into(), 0.0)], frame: Frame::new(2), kind, follows: false, draft: Some(1.0) }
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

    #[test]
    fn the_tools_wait_for_the_button_after_an_update() {
        let v = json!({"folder": "/a/plugins/moldability", "material": "abs", "package": PACKAGE.to_string()});
        assert!(recalled(&v).is_some_and(|r| r.folder == "/a/plugins/moldability" && r.material == "abs" && r.here));
        // Another package remembered it: the button still knows the folder.
        let mut other = v.clone();
        other["package"] = json!("1");
        assert!(recalled(&other).is_some_and(|r| r.folder == "/a/plugins/moldability" && !r.here));
        for (k, bad) in [("material", json!("wood")), ("folder", json!("here")), ("folder", Value::Null)] {
            let mut v = v.clone();
            v[k] = bad;
            assert!(recalled(&v).is_none(), "{k}");
        }
        assert!(recalled(&Value::Null).is_none());
    }

    #[test]
    fn a_run_that_the_check_ended_is_told_from_another() {
        let last = |m: &str| json!({"failure": {"entry": "casting-mold", "at_ms": 1, "message": m}});
        assert!(ended_by_the_check(&last("MoldCraft: command plugin.run failed: No such file or directory")));
        assert!(ended_by_the_check(&last("MoldCraft: command plugin.list is not granted")));
        assert!(!ended_by_the_check(&last("MoldCraft: command solid.combine failed")));
        assert!(!ended_by_the_check(&json!({"failure": null})));
    }

    #[test]
    fn the_worst_finding_comes_first_in_plain_words() {
        let a = asked(Kind::Injection { slides: true });
        let f = Found::read(&a, "0.3.8", "pp", &[window()]);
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
        let f = Found::read(&a, "0.3.8", "ps", &[window()]);
        assert_eq!(f.counts(), "1 will fail, 1 costly");
        assert!(f.findings[0].line(false).ends_with("Or cast a flexible material, which bends out"));
        // Silicone bends past an undercut, so it is no failure there.
        let a = asked(Kind::Silicone);
        let f = Found::read(&a, "0.3.8", "ps", &[window()]);
        assert_eq!(f.counts(), "1 note");
        assert!(f.findings[0].line(false).contains("silicone bends past it"));
        assert!(f.numbers(&a).is_empty());
    }

    #[test]
    fn a_part_that_was_not_checked_is_not_called_good() {
        let a = Asked { parts: vec![("Lid".into(), 0.0), ("Knob".into(), 2.0)], ..asked(Kind::Injection { slides: true }) };
        let no = json!({"schema": 1, "checked": false, "error": "The design has no body `Knob`.", "what_to_do": "x"});
        let f = Found::read(&a, "0.3.8", "pp", &[window(), no.clone()]);
        let notes = f.notes(&a);
        assert!(notes[0].contains("checked `Lid` molded") && !notes[0].contains("Knob"), "{}", notes[0]);
        assert!(notes[1].starts_with("Will fail on `Lid`: "));
        assert!(notes.iter().any(|n| n == "Moldability did not check `Knob`: The design has no body `Knob`."));
        // Neither of them: no count, and no draft.
        let f = Found::read(&a, "0.3.8", "pp", &[no.clone(), no]);
        assert!(f.notes(&a).iter().all(|n| !n.contains("nothing found") && !n.contains("Draft")));
        // A reply from a later Moldability is not guessed at.
        let f = Found::read(&a, "9.0.0", "pp", &[json!({"schema": 2}), json!({"schema": 2})]);
        assert_eq!(f.notes(&a).len(), 1);
        assert!(f.summary(&a).contains("update MoldCraft"));
    }

    #[test]
    fn long_lists_are_cut_in_the_notes_only() {
        let many: Vec<Value> = (0..9).map(|k| json!({"rule_id": "MOLD-RIB", "severity": "costly", "what": format!("rib {k}")})).collect();
        let a = asked(Kind::Injection { slides: false });
        let f = Found::read(&a, "0.3.8", "pp", &[json!({"schema": 1, "checked": true, "findings": many, "findings_left_out": 3})]);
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
