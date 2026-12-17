//! Profiles and groups (`plugin-api.md` 6.1, 6.2) in the API's profile schema, which is separate
//! from the configuration file's: fields the SDK does not know are kept in `extra` and written
//! back as they were.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Error, ErrorCode, Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// A profile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// None for a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    /// `local`, `ssh`, `telnet`, `serial`, `<plugin id>:<type id>`, …
    #[serde(rename = "type")]
    pub kind: String,
    /// The group's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The fields of the type; secret fields can be written, not read.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub options: Map<String, Value>,
    /// Read only: the plugin that wrote the profile; none when the user made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Fields of later 1.x versions.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Profile {
    pub fn new(name: impl Into<String>, kind: impl Into<String>) -> Self {
        Profile { name: name.into(), kind: kind.into(), ..Default::default() }
    }

    pub fn option(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.options.insert(name.to_string(), value.into());
        self
    }
}

/// A group of profiles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileGroup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// All profiles and groups: the JSON object `{"profiles": [...], "groups": [...]}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileList {
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub groups: Vec<ProfileGroup>,
}

/// A profile or a group (a profile has a `type`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProfileEntry {
    Profile(Profile),
    Group(ProfileGroup),
}

/// A change of [`apply`]: a JSON merge patch onto the profile or group with the patch's `id` (a
/// new one without an id or with an unknown one), or a removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileChange {
    Upsert(String),
    Remove(String),
}

impl ProfileChange {
    /// Creates or updates `profile`.
    pub fn upsert(profile: &Profile) -> Self {
        ProfileChange::Upsert(serde_json::to_string(profile).expect("profiles serialize"))
    }

    pub fn upsert_group(group: &ProfileGroup) -> Self {
        ProfileChange::Upsert(serde_json::to_string(group).expect("groups serialize"))
    }

    /// A merge patch of only some fields (`{"id": "…", "name": "…"}`).
    pub fn patch(patch: &Value) -> Self {
        ProfileChange::Upsert(patch.to_string())
    }

    pub fn remove(id: impl Into<String>) -> Self {
        ProfileChange::Remove(id.into())
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| Error::new(ErrorCode::Failed, format!("the host's profiles do not parse: {e}")))
}

/// Capability `profiles`: profiles and groups, without secret fields.
pub fn list() -> Result<ProfileList> {
    parse(&host::with(|h| h.profiles_list())?)
}

/// Capability `profiles`: one profile or group.
pub fn get(id: &str) -> Result<ProfileEntry> {
    parse(&host::with(|h| h.profiles_get(id))?)
}

/// Capability `profiles-write`: applies the changes in one write, none when one is invalid;
/// returns the id of each.
pub fn apply(changes: &[ProfileChange]) -> Result<Vec<String>> {
    host::with(|h| h.profiles_apply(changes))
}

/// Capability `profiles-write`: asks the host to call
/// [`Plugin::provide_profiles`](crate::Plugin::provide_profiles) again.
pub fn provider_changed() -> Result<()> {
    host::with(|h| h.profiles_provider_changed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unknown_fields() {
        let json = r#"{"profiles": [{"id": "p1", "name": "Web", "type": "ssh", "options": {"host": "h"}, "weight": 3}], "groups": [{"id": "g", "name": "G"}]}"#;
        let list: ProfileList = serde_json::from_str(json).unwrap();
        let p = &list.profiles[0];
        assert_eq!((p.kind.as_str(), p.options["host"].as_str()), ("ssh", Some("h")));
        assert_eq!(p.extra["weight"], 3);
        let back: Value = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
        assert_eq!(back["weight"], 3);
        let entry: ProfileEntry = serde_json::from_str(r#"{"id": "g", "name": "G", "parent": "top"}"#).unwrap();
        assert!(matches!(entry, ProfileEntry::Group(g) if g.parent.as_deref() == Some("top")));
        let change = ProfileChange::upsert(&Profile::new("Box", "local").option("cwd", "/tmp"));
        assert_eq!(change, ProfileChange::Upsert(r#"{"name":"Box","type":"local","options":{"cwd":"/tmp"}}"#.into()));
    }
}
