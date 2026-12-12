//! Mold Maker: makes a two-part casting mold around a part in the open design.
//!
//! A command plugin: everything it builds, it builds with SolidCraft's own commands (box, combine,
//! split, sphere, cylinder), so the mold is ordinary bodies in the design, and one run is one undo
//! step. The steps, in [`mold::make`]:
//!
//! 1. copy the part (grown by the shrink allowance) as the cavity;
//! 2. find the parting plane by sampling the part's cross-section along the pull direction;
//! 3. box the cavity in with the wall all round and cut the cavity out;
//! 4. cut the pour spout (with a funnel) and air vents up from the part's high points, and the
//!    clamp bolt holes at the corners;
//! 5. split the block on the parting plane into a top and a bottom half;
//! 6. add the registration keys: bumps on the bottom half, matching sockets in the top.
//!
//! The layout (where things go) is worked out in [`plan`], from numbers alone.

wit_bindgen::generate!({ path: "wit", world: "command-plugin" });

mod base;
mod casting;
mod features;
mod host;
mod injection;
mod layout;
mod mesh;
mod parting;
mod plan;
mod silicone;
mod slots;
mod survey;

use craft::plugin::types::{FieldFailure, PluginError};
use exports::craft::plugin::entry::Guest;
use serde_json::Value;

struct Plugin;

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        match entry.as_str() {
            "casting-mold" => Ok(casting::make(&casting::Options::read(&params)?)?.to_string()),
            "injection-mold" => Ok(injection::make(&injection::Options::read(&params)?)?.to_string()),
            "silicone-box" => Ok(silicone::make(&silicone::Options::read(&params)?)?.to_string()),
            _ => Err(invalid("entry", format!("no entry `{entry}`"))),
        }
    }
}

pub(crate) fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.to_string() })
}

export!(Plugin);
