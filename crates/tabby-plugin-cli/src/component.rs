//! What a built component imports and exports, read from its WIT world.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use tabby_plugin_manifest::catalog;
use wit_parser::{WorldItem, WorldKey};

/// The plugin API part of a component's world.
#[derive(Debug, Default, PartialEq)]
pub struct ComponentInfo {
    /// The API interfaces exported, by short name (`commands`).
    pub exports: BTreeSet<String>,
    /// The API functions imported, by interface short name, then function name.
    pub imports: BTreeMap<String, BTreeSet<String>>,
    /// Fully qualified Tabby interfaces, with their declared WIT versions.
    pub interfaces: BTreeSet<String>,
    /// Exports and imports that are not of the plugin API 1.x (WASI imports are not listed).
    pub foreign: Vec<String>,
}

impl ComponentInfo {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Self::decode(&bytes).with_context(|| format!("reading the component {}", path.display()))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let wit_component::DecodedWasm::Component(resolve, world) = wit_component::decode(bytes)? else {
            bail!("a WIT package, not a component");
        };
        let world = &resolve.worlds[world];
        let mut info = ComponentInfo::default();
        let name = |key: &WorldKey| resolve.name_world_key(key);
        for (key, item) in &world.exports {
            let full = name(key);
            match (item, catalog::short_interface_name(&full)) {
                (WorldItem::Interface { .. }, Some(short)) => {
                    info.exports.insert(short.to_string());
                    info.interfaces.insert(full);
                }
                _ => info.foreign.push(format!("export {full}")),
            }
        }
        for (key, item) in &world.imports {
            let full = name(key);
            match (item, catalog::short_interface_name(&full)) {
                (WorldItem::Interface { id, .. }, Some(short)) => {
                    let functions = resolve.interfaces[*id].functions.keys().cloned().collect();
                    info.imports.insert(short.to_string(), functions);
                    info.interfaces.insert(full);
                }
                (WorldItem::Interface { .. }, None) if full.starts_with("wasi:") => {}
                (WorldItem::Type { .. }, _) => {}
                _ => info.foreign.push(format!("import {full}")),
            }
        }
        Ok(info)
    }

    /// The imported functions as `interface.function`.
    pub fn imported_functions(&self) -> impl Iterator<Item = String> + '_ {
        self.imports.iter().flat_map(|(interface, functions)| functions.iter().map(move |f| format!("{interface}.{f}")))
    }
}
