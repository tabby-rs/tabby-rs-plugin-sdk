//! The macros of `tabby-plugin`; use them through it (`#[tabby_plugin::plugin]`,
//! `#[derive(tabby_plugin::Settings)]`).

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::path::PathBuf;

use proc_macro::TokenStream;
use proc_macro2::{Literal, Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, ImplItem, ItemImpl, LitStr};
use tabby_plugin_manifest::{MANIFEST_FILE, Manifest, SettingKind, WIT, catalog};

/// Generates the SDK's internal guest bindings from the packaged WIT.
#[doc(hidden)]
#[proc_macro]
pub fn guest_bindings(_: TokenStream) -> TokenStream {
    let mut wit = format!("package {}@{};\n", catalog::PACKAGE, catalog::WIT_VERSION);
    for (_, text) in WIT {
        let (package, body) = text.split_once(';').expect("WIT package declaration");
        assert_eq!(package, format!("package {}@{}", catalog::PACKAGE, catalog::WIT_VERSION));
        wit.push_str(body);
    }
    quote! {
        wit_bindgen::generate!({
            inline: #wit,
            world: "tabby:plugin/plugin",
            pub_export_macro: true,
            generate_all,
        });
    }.into()
}

/// The export of each [`Plugin`] method.
const METHOD_EXPORTS: &[(&str, &str)] = &[
    ("start", "lifecycle"),
    ("stop", "lifecycle"),
    ("run_command", "commands"),
    ("menu_items", "menus"),
    ("panel_open", "panels"),
    ("panel_close", "panels"),
    ("panel_render", "panels"),
    ("panel_event", "panels"),
    ("panel_item_menu", "panels"),
    ("transform_output", "output-transform"),
    ("transform_input", "input-transform"),
    ("provide_profiles", "profile-provider"),
    ("session_open", "session-types"),
    ("session_input", "session-types"),
    ("session_resize", "session-types"),
    ("session_cleared", "session-types"),
    ("session_close", "session-types"),
    ("on_settings_changed", "config-events"),
    ("on_profiles_changed", "config-events"),
    ("on_theme_changed", "config-events"),
    ("on_language_changed", "config-events"),
    ("on_session_opened", "session-events"),
    ("on_session_closed", "session-events"),
    ("on_session_focused", "session-events"),
    ("on_session_blurred", "session-events"),
    ("on_session_changed", "session-events"),
    ("on_session_resized", "session-events"),
    ("on_session_bell", "session-events"),
    ("on_output", "terminal-events"),
    ("on_output_dropped", "terminal-events"),
    ("on_command_started", "terminal-events"),
    ("on_command_finished", "terminal-events"),
    ("on_forwards_changed", "ssh-events"),
    ("on_http_request", "server-events"),
];

/// The methods whose export the host only calls with a manifest entry, and that entry.
fn method_requirement(method: &str, m: &Manifest) -> Option<String> {
    let c = &m.contributes;
    let event = |kind: &str| (!m.has_event(kind)).then(|| format!("`{kind}` in `events`"));
    match method {
        "run_command" => c.commands.is_empty().then(|| "`[[contributes.commands]]`".into()),
        "panel_open" | "panel_close" | "panel_render" | "panel_event" | "panel_item_menu" => {
            c.panels.is_empty().then(|| "`[[contributes.panels]]`".into())
        }
        "transform_output" | "transform_input" => {
            (!m.has_capability("terminal-transform")).then(|| "capability `terminal-transform`".into())
        }
        "provide_profiles" => (!m.has_capability("profiles-write")).then(|| "capability `profiles-write`".into()),
        "session_open" | "session_input" | "session_resize" | "session_cleared" | "session_close" => {
            c.session_types.is_empty().then(|| "`[[contributes.session_types]]`".into())
        }
        "on_output" | "on_output_dropped" => (m.observe.is_none() && !m.has_capability("terminal-read"))
            .then(|| "`observe = \"all\"` or capability `terminal-read`".into()),
        "on_http_request" => c.http_endpoints.is_empty().then(|| "`[[contributes.http_endpoints]]`".into()),
        _ => {
            let kind = method.strip_prefix("on_")?.replace('_', "-");
            catalog::event_interface(&kind)?;
            event(&kind)
        }
    }
}

/// Makes the `impl Plugin for T` block the component's plugin: exports the WIT interfaces of the
/// methods written (and `request-events`), after checking them against `plugin.toml` (or the
/// file given as `#[plugin(manifest = "path")]`, relative to the crate).
#[proc_macro_attribute]
pub fn plugin(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut item = syn::parse_macro_input!(item as ItemImpl);
    match expand_plugin(attr.into(), &mut item) {
        Ok(tokens) => tokens.into(),
        Err(e) => {
            let error = e.to_compile_error();
            quote!(#item #error).into()
        }
    }
}

fn manifest_path(attr: TokenStream2) -> syn::Result<PathBuf> {
    let mut file = MANIFEST_FILE.to_string();
    if !attr.is_empty() {
        let parser = syn::meta::parser(|meta| {
            if meta.path.is_ident("manifest") {
                file = meta.value()?.parse::<LitStr>()?.value();
                Ok(())
            } else {
                Err(meta.error("expected `manifest = \"path\"`"))
            }
        });
        syn::parse::Parser::parse2(parser, attr)?;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").map_err(|_| syn::Error::new(Span::call_site(), "CARGO_MANIFEST_DIR is not set"))?;
    Ok(PathBuf::from(dir).join(file))
}

fn read_manifest(path: &std::path::Path) -> syn::Result<Option<Manifest>> {
    static REPORTED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|text| Manifest::parse(&text)) {
        Ok(manifest) => Ok(Some(manifest)),
        Err(error) => {
            if REPORTED.lock().expect("manifest diagnostics").insert(path.to_path_buf()) {
                Err(syn::Error::new(Span::call_site(), format!("{}: {error}", path.display())))
            } else {
                Ok(None)
            }
        }
    }
}

fn expand_plugin(attr: TokenStream2, item: &mut ItemImpl) -> syn::Result<TokenStream2> {
    let path = manifest_path(attr)?;
    let Some(manifest) = read_manifest(&path)? else { return Ok(quote!(#item)) };

    let mut exports = BTreeSet::from(["request-events"]);
    let mut errors: Option<syn::Error> = None;
    let mut push = |e: syn::Error| match &mut errors {
        Some(all) => all.combine(e),
        None => errors = Some(e),
    };
    for impl_item in &item.items {
        let ImplItem::Fn(f) = impl_item else { continue };
        let name = f.sig.ident.to_string();
        let Some((_, export)) = METHOD_EXPORTS.iter().find(|(m, _)| *m == name) else { continue };
        exports.insert(export);
        if let Some(needed) = method_requirement(&name, &manifest) {
            push(syn::Error::new(f.sig.ident.span(), format!("`{name}` is never called: {} needs {needed}", MANIFEST_FILE)));
        }
    }
    for needed in manifest.required_exports() {
        if !exports.contains(needed) {
            let methods: Vec<&str> = METHOD_EXPORTS.iter().filter(|(_, e)| *e == needed).map(|(m, _)| *m).collect();
            let message = format!("{MANIFEST_FILE} needs export `{needed}`: implement {}", methods.join(" / "));
            push(syn::Error::new(item.self_ty.span(), message));
        }
    }
    if manifest.has_capability("terminal-transform") && !exports.iter().any(|e| catalog::TRANSFORMS.contains(e)) {
        let message = format!("{MANIFEST_FILE} declares capability `terminal-transform`: implement transform_output / transform_input");
        push(syn::Error::new(item.self_ty.span(), message));
    }
    if let Some(e) = errors {
        return Err(e);
    }

    let names: Vec<String> = exports.iter().map(|e| catalog::interface_name(e)).collect();
    item.items.push(syn::parse_quote! {
        fn __exports() -> &'static [&'static str] {
            &[#(#names),*]
        }
    });

    let self_ty = &item.self_ty;
    let calls = exports.iter().map(|export| {
        let snake = export.replace('-', "_");
        let mac = format_ident!("__export_tabby_plugin_{}_{}_cabi", snake, catalog::WIT_VERSION.replace('.', "_"));
        let module = format_ident!("{}", snake);
        quote! {
            ::tabby_plugin::#mac!(__TabbyPluginExports with_types_in ::tabby_plugin::__private::bindings::exports::tabby::plugin::#module);
        }
    });
    let section = component_type(&exports).map_err(|e| syn::Error::new(Span::call_site(), format!("encoding the component's WIT world: {e}")))?;
    let section_len = section.len();
    let section = Literal::byte_string(&section);
    let manifest_file = path.to_string_lossy().into_owned();

    Ok(quote! {
        #item

        // Rebuilds when the manifest changes.
        const _: &[u8] = include_bytes!(#manifest_file);

        #[cfg(target_arch = "wasm32")]
        const _: () = {
            type __TabbyPluginExports = ::tabby_plugin::__private::Exports<#self_ty>;
            #(#calls)*

            // The world of the component: the imports and the exports above.
            #[unsafe(link_section = "component-type:tabby-plugin:exports")]
            #[used]
            static COMPONENT_TYPE: [u8; #section_len] = *#section;
        };
    })
}

/// The component type custom section of world `plugin` with `exports` only.
fn component_type(exports: &BTreeSet<&str>) -> Result<Vec<u8>, String> {
    let mut resolve = wit_parser::Resolve::default();
    let mut map = wit_parser::SourceMap::new();
    for (name, text) in WIT {
        map.push_str(name, *text);
    }
    let group = map.parse().map_err(|(_, e)| e.to_string())?;
    resolve.push_group(group).map_err(|e| e.to_string())?;
    let mut world = format!("package tabby:plugin-component;\nworld plugin {{\n    include {}/imports@{};\n", catalog::PACKAGE, catalog::WIT_VERSION);
    for export in exports {
        world.push_str(&format!("    export {};\n", catalog::interface_name(export)));
    }
    world.push_str("}\n");
    let package = resolve.push_source("component.wit", &world).map_err(|e| e.to_string())?;
    let world = resolve.select_world(&[package], Some("plugin")).map_err(|e| e.to_string())?;
    wit_component::metadata::encode(&resolve, world, wit_component::StringEncoding::UTF8, None, false).map_err(|e| e.to_string())
}

/// Reads and writes a struct of settings: each field is a key of `[[contributes.settings]]` in
/// `plugin.toml` (or the file given as `#[settings(manifest = "path")]`) with `-` and `.` written
/// `_`, or the key given as `#[setting(key = "...")]`. Field types: `String`, `bool`, numbers,
/// `Vec<String>`, `Option` of them.
#[proc_macro_derive(Settings, attributes(setting, settings))]
pub fn derive_settings(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);
    expand_settings(&input).unwrap_or_else(|e| e.to_compile_error()).into()
}

fn expand_settings(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(input.span(), "Settings is derived for structs"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new(input.span(), "Settings needs named fields"));
    };
    let mut manifest_attr = TokenStream2::new();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("settings")) {
        manifest_attr = attr.meta.require_list()?.tokens.clone();
    }
    let path = manifest_path(manifest_attr)?;
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let json = quote!(::tabby_plugin::__private::serde_json);
    let manifest = match read_manifest(&path) {
        Ok(Some(manifest)) => manifest,
        error => {
            let diagnostic = error.err().map(|err| err.to_compile_error());
            // Leave the trait methods in scope while rustc reports the manifest error.
            return Ok(quote! {
                #diagnostic
                impl #impl_generics ::tabby_plugin::config::Settings for #name #ty_generics #where_clause {
                    const KEYS: &'static [&'static str] = &[];
                    fn from_json(_: &#json::Map<String, #json::Value>) -> Self { unreachable!() }
                    fn to_json(&self) -> #json::Map<String, #json::Value> { unreachable!() }
                }
            });
        }
    };
    let settings = &manifest.contributes.settings;

    let mut idents = Vec::new();
    let mut keys = Vec::new();
    let mut kinds = Vec::new();
    for field in &fields.named {
        let ident = field.ident.clone().expect("named field");
        let mut key = None;
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("setting")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("key") {
                    key = Some(meta.value()?.parse::<LitStr>()?.value());
                    Ok(())
                } else {
                    Err(meta.error("expected `key = \"...\"`"))
                }
            })?;
        }
        let name = ident.to_string();
        let decl = match &key {
            Some(key) => settings.iter().find(|s| &s.key == key),
            None => settings.iter().find(|s| s.key.replace(['-', '.'], "_") == name),
        };
        let Some(decl) = decl else {
            let key = key.unwrap_or(name);
            return Err(syn::Error::new(ident.span(), format!("no setting `{key}` in {MANIFEST_FILE}")));
        };
        if decl.kind == SettingKind::Secret {
            return Err(syn::Error::new(ident.span(), format!("`{}` is a secret: read it with config::secret", decl.key)));
        }
        let kind = match decl.kind {
            SettingKind::Bool => quote!(bool),
            SettingKind::Number => quote!(::tabby_plugin::config::NumberSetting),
            SettingKind::List => quote!(::std::vec::Vec<::std::string::String>),
            _ => quote!(::std::string::String),
        };
        kinds.push(kind);
        idents.push(ident);
        keys.push(decl.key.clone());
    }

    Ok(quote! {
        impl #impl_generics ::tabby_plugin::config::Settings for #name #ty_generics #where_clause {
            const KEYS: &'static [&'static str] = &[#(#keys),*];

            fn from_json(settings: &#json::Map<String, #json::Value>) -> Self {
                Self { #(#idents: ::tabby_plugin::config::typed_field::<_, #kinds>(settings, #keys)),* }
            }

            fn to_json(&self) -> #json::Map<String, #json::Value> {
                let mut map = #json::Map::new();
                #(map.insert(#keys.to_string(), ::tabby_plugin::config::SettingValue::to_setting(&self.#idents));)*
                map
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_component_type_has_only_the_chosen_exports() {
        let section = component_type(&BTreeSet::from(["commands", "request-events"])).unwrap();
        let (resolve, world) = wit_parser::decoding::decode_world(&section).unwrap();
        let world = &resolve.worlds[world];
        let exports: Vec<String> = world.exports.keys().map(|k| resolve.name_world_key(k)).collect();
        assert_eq!(exports, ["tabby:plugin/commands@1.1.0", "tabby:plugin/request-events@1.1.0"]);
        let imports: Vec<String> = world.imports.keys().map(|k| resolve.name_world_key(k)).collect();
        assert!(imports.contains(&"tabby:plugin/terminal@1.1.0".to_string()), "{imports:?}");
    }

    #[test]
    fn methods_need_their_manifest_entries() {
        let manifest = Manifest::parse(
            r#"
            id = "demo"
            name = "Demo"
            version = "0.1.0"
            api = "1.0"
            capabilities = ["terminal-read"]
            events = ["session-opened"]
            "#,
        )
        .unwrap();
        assert_eq!(method_requirement("start", &manifest), None);
        assert_eq!(method_requirement("menu_items", &manifest), None);
        assert_eq!(method_requirement("on_session_opened", &manifest), None);
        assert_eq!(method_requirement("on_output", &manifest), None);
        assert_eq!(method_requirement("on_session_closed", &manifest).as_deref(), Some("`session-closed` in `events`"));
        assert_eq!(method_requirement("run_command", &manifest).as_deref(), Some("`[[contributes.commands]]`"));
        assert_eq!(method_requirement("transform_output", &manifest).as_deref(), Some("capability `terminal-transform`"));
        for (method, _) in METHOD_EXPORTS {
            // Every handler of a broadcast event maps to an event of the catalog.
            if let Some(kind) = method.strip_prefix("on_").filter(|_| !matches!(*method, "on_output" | "on_output_dropped" | "on_http_request")) {
                assert!(catalog::event_interface(&kind.replace('_', "-")).is_some(), "{method}");
            }
        }
    }
}
