//! The `tabby-plugin` command's parts: [`new`] projects from templates, [`check`] a plugin,
//! [`pack`] it, update its translations ([`i18n`]); [`component`] reads a built component's
//! exports and imports, [`package`] a package. [`registry`] checks the plugin registry and
//! generates the index from it, downloading the packages with [`download`] and signing the index
//! with [`sign`].

pub mod check;
pub mod component;
pub mod download;
pub mod i18n;
pub mod new;
pub mod pack;
pub mod package;
pub mod project;
pub mod registry;
pub mod sign;
