# Tabby RS Plugin SDK

Write [Tabby RS](https://github.com/tabby-rs/tabby-rs) plugins in Rust: each plugin is a WebAssembly component that runs in the application's sandbox

## Install

Requires Rust 1.95 and the `wasm32-wasip2` target

```bash
# Add the WebAssembly component target
rustup target add wasm32-wasip2

# Install the tabby-plugin command
cargo install tabby-plugin-cli --locked
```

## Create a plugin

```bash
# Create a project from the command template; it depends on the SDK from crates.io
tabby-plugin new command my-plugin
cd my-plugin

# Build the component and copy it to plugin.wasm
tabby-plugin build
```

Other templates: `panel`, `middleware`, `session-type`, `http-endpoint`. `tabby-plugin <command> --help` prints a command's usage and options

## Test

```bash
# Run the plugin on the mock host
cargo test

# Check the manifest, the component and the translations
tabby-plugin check
```

## Run in Tabby RS

1. In Tabby RS open Settings → Plugins, click Add development folder and choose the project folder
2. The plugin appears under Installed, marked Dev; click Enable and confirm its permissions
3. After each change run `tabby-plugin build`; Tabby RS reloads the plugin when its files change

## Package

```bash
# Check, then write dist/my-plugin-0.1.0.tar.gz and print its SHA-256
tabby-plugin pack
```

Install the package in Tabby RS with Settings → Plugins → Install from file

## Use a local SDK

To build plugins against a checkout of this repository instead of crates.io, run in its root:

```bash
# Install the tabby-plugin command from the checkout
cargo install --path crates/tabby-plugin-cli --locked

# Create a project whose SDK dependencies are relative paths to the checkout
tabby-plugin new command ../my-plugin --sdk .
```

## Documentation

- [Getting started](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/getting-started.md): templates, writing, building, testing and running a plugin
- [Concepts](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/concepts.md): manifest, permissions, lifecycle, async model and events, errors
- [Plugin API 1.0 reference](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/api.md)
- [Testing](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/testing.md): the mock host
- [Translations](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/i18n.md)
- [Packaging](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/packaging.md)
- [Publish to the index](https://github.com/tabby-rs/tabby-rs-plugin-sdk/blob/HEAD/docs/publish.md): registering releases in the plugin registry
- [Example plugins](https://github.com/tabby-rs/tabby-rs-plugin-sdk/tree/HEAD/examples), one per API area

## Crates

| Crate | Purpose |
|---|---|
| [`tabby-plugin`](https://crates.io/crates/tabby-plugin) | The SDK a plugin depends on: host API, async executor, `#[plugin]` and `#[derive(Settings)]` |
| [`tabby-plugin-test`](https://crates.io/crates/tabby-plugin-test) | Mock host that runs a plugin's logic under `cargo test` |
| [`tabby-plugin-cli`](https://crates.io/crates/tabby-plugin-cli) | The `tabby-plugin` command: `new`, `build`, `check`, `pack`, `i18n`, and `registry` for the plugin index |
| [`tabby-plugin-macros`](https://crates.io/crates/tabby-plugin-macros), [`tabby-plugin-manifest`](https://crates.io/crates/tabby-plugin-manifest) | Macros; manifest parsing and the plugin registry and index formats, used by the crates above |

The first two parts of the SDK version are the plugin API version: SDK 1.0.x implements plugin API 1.0

## Repository

This repository is generated from the `sdk/` folder of the [Tabby RS repository](https://github.com/tabby-rs/tabby-rs). Issues are welcome here; pull requests are moved to the Tabby RS repository, merged there and synced back
