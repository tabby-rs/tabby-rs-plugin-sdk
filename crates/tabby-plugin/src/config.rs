//! The plugin's settings and secrets.
//!
//! Settings are declared in `[[contributes.settings]]`; `#[derive(Settings)]` on a struct whose
//! fields are setting keys (`-` and `.` written `_`) reads and writes them typed:
//!
//! ```ignore
//! #[derive(tabby_plugin::Settings, Default)]
//! struct Settings {
//!     greeting: String,
//!     count: f64,
//! }
//! let settings = Settings::load();
//! ```

use serde_json::{Map, Value};

use crate::runtime::{Delivered, Key, Next, SlotRef};
use crate::events::RequestEvent;
use crate::{Error, ErrorCode, Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// The settings as a JSON object: defaults filled in, secrets left out.
pub fn settings_json() -> Map<String, Value> {
    match serde_json::from_str(&host::with(|h| h.config_get_settings())) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Replaces the settings with a JSON object of TOML values (no nulls).
pub fn set_settings_json(settings: &Map<String, Value>) -> Result<()> {
    let json = serde_json::to_string(settings).expect("JSON values serialize");
    host::with(|h| h.config_set_settings(&json))
}

/// Settings read from and written to the host; implemented by `#[derive(Settings)]`.
pub trait Settings: Sized {
    /// The setting keys of the fields, checked against the manifest by the derive.
    const KEYS: &'static [&'static str];

    /// The settings from a JSON object; missing or invalid values take the field type's default.
    fn from_json(settings: &Map<String, Value>) -> Self;

    /// The settings as a JSON object of their keys.
    fn to_json(&self) -> Map<String, Value>;

    /// Reads the settings.
    fn load() -> Self {
        Self::from_json(&settings_json())
    }

    /// Writes these settings, keeping the values of the keys the struct does not have.
    fn save(&self) -> Result<()> {
        let mut all = settings_json();
        all.extend(self.to_json());
        set_settings_json(&all)
    }
}

/// A type a settings field can have.
pub trait SettingValue: Sized {
    fn from_setting(value: &Value) -> Option<Self>;
    fn to_setting(&self) -> Value;
}

impl SettingValue for String {
    fn from_setting(value: &Value) -> Option<Self> {
        value.as_str().map(str::to_string)
    }
    fn to_setting(&self) -> Value {
        Value::String(self.clone())
    }
}

impl SettingValue for bool {
    fn from_setting(value: &Value) -> Option<Self> {
        value.as_bool()
    }
    fn to_setting(&self) -> Value {
        Value::Bool(*self)
    }
}

impl SettingValue for f64 {
    fn from_setting(value: &Value) -> Option<Self> {
        value.as_f64()
    }
    fn to_setting(&self) -> Value {
        serde_json::Number::from_f64(*self).map_or(Value::from(0), Value::Number)
    }
}

impl SettingValue for f32 {
    fn from_setting(value: &Value) -> Option<Self> {
        value.as_f64().map(|v| v as f32)
    }
    fn to_setting(&self) -> Value {
        f64::from(*self).to_setting()
    }
}

macro_rules! integer_setting {
    ($($t:ty),*) => {$(
        impl SettingValue for $t {
            fn from_setting(value: &Value) -> Option<Self> {
                let n = value.as_i64().or_else(|| value.as_f64().filter(|f| f.fract() == 0.).map(|f| f as i64))?;
                <$t>::try_from(n).ok()
            }
            fn to_setting(&self) -> Value {
                Value::from(*self)
            }
        }
    )*};
}
integer_setting!(i32, i64, u16, u32, u64, usize);

impl SettingValue for Vec<String> {
    fn from_setting(value: &Value) -> Option<Self> {
        value.as_array()?.iter().map(|v| v.as_str().map(str::to_string)).collect()
    }
    fn to_setting(&self) -> Value {
        Value::Array(self.iter().cloned().map(Value::String).collect())
    }
}

/// An optional setting: `None` when missing or empty text.
impl<T: SettingValue> SettingValue for Option<T> {
    fn from_setting(value: &Value) -> Option<Self> {
        Some(match value {
            Value::Null => None,
            Value::String(s) if s.is_empty() => None,
            other => T::from_setting(other),
        })
    }
    fn to_setting(&self) -> Value {
        self.as_ref().map_or(Value::String(String::new()), T::to_setting)
    }
}

/// The marker types tie a Settings field to the JSON representation of the manifest kind.
#[doc(hidden)]
pub trait SettingValueFor<Kind>: SettingValue {}
#[doc(hidden)]
pub struct NumberSetting;
impl SettingValueFor<String> for String {}
impl SettingValueFor<bool> for bool {}
impl SettingValueFor<Vec<String>> for Vec<String> {}
impl<T: SettingValueFor<Kind>, Kind> SettingValueFor<Kind> for Option<T> {}
macro_rules! number_setting {
    ($($ty:ty),* $(,)?) => { $(impl SettingValueFor<NumberSetting> for $ty {})* };
}
number_setting!(i32, i64, u16, u32, u64, usize, f32, f64);

#[doc(hidden)]
pub fn typed_field<T: SettingValueFor<Kind> + Default, Kind>(settings: &Map<String, Value>, key: &str) -> T {
    field(settings, key)
}

/// The value of `key` in `settings` as `T`, else `T::default()`; used by `#[derive(Settings)]`.
#[doc(hidden)]
pub fn field<T: SettingValue + Default>(settings: &Map<String, Value>, key: &str) -> T {
    settings.get(key).and_then(T::from_setting).unwrap_or_default()
}

/// The folder the user chose for `folder` setting `key`, as the plugin sees it
/// (`/folders/<key>`); `None` when none is chosen or it is gone.
pub fn folder(key: &str) -> Option<std::path::PathBuf> {
    let path = std::path::PathBuf::from(format!("/folders/{key}"));
    path.is_dir().then_some(path)
}

/// The file the user chose for `file` setting `key`, as the plugin sees it
/// (`/files/<key>/<file name>`); `None` when none is chosen or it is gone.
pub fn file(key: &str) -> Option<std::path::PathBuf> {
    let mut entries = std::fs::read_dir(format!("/files/{key}")).ok()?;
    let path = entries.next()?.ok()?.path();
    path.is_file().then_some(path)
}

/// Reads the plugin's secret `key` (`[a-z0-9._-]`, at most 64): `None` when not set. Fails with
/// [`ErrorCode::Locked`] when the user does not unlock the vault. A plugin keeps at most 256
/// secrets of at most 64 KiB each ([`ErrorCode::Limit`]).
pub async fn secret(key: &str) -> Result<Option<String>> {
    let id = host::with(|h| h.config_secret_get(key))?;
    secret_result(id).await
}

/// Writes (`Some`) or deletes (`None`) the plugin's secret `key`.
pub async fn set_secret(key: &str, value: Option<&str>) -> Result<()> {
    let id = host::with(|h| h.config_secret_set(key, value))?;
    secret_result(id).await.map(|_| ())
}

async fn secret_result(id: crate::RequestId) -> Result<Option<String>> {
    let slot = SlotRef::open(Key::Request(id));
    let pick = |e: &Delivered| match e {
        Delivered::Request(RequestEvent::Secret { result, .. }) => Some(result.clone()),
        _ => None,
    };
    Next { slot, pick }.await.unwrap_or_else(|| Err(Error::new(ErrorCode::Failed, "no result")))
}
