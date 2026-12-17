# Packaging

A plugin is distributed as a gzip-compressed tar package, which Tabby RS installs with Install from file

## Pack

```bash
tabby-plugin pack [<dir>] [--wasm <file>] [--out <dir>]
```

- `<dir>` is the current folder by default; `--out` defaults to `dist/` in the project
- Runs the same checks as `check` first and does not package when there are errors
- The component is the `--wasm` file when given. Otherwise, in a project with a `Cargo.toml`, it is the output of `cargo build --target wasm32-wasip2 --release`, with no fallback; without a `Cargo.toml` it is the manifest's `wasm`, relative to the plugin folder
- Writes `<out>/<plugin id>-<version>.tar.gz` and prints its SHA-256 and path:

```
9f2c…b1  ./dist/my-tool-1.0.0.tar.gz
```

The package holds only what the plugin needs at run time, with `plugin.toml` at its root:

- `plugin.toml`
- The files the manifest refers to: the component (under the manifest's `wasm` name), color scheme and UI theme files, toolbar button and panel icons
- `locales/*.po`
- `LICENSE*`, `LICENCE*`, `COPYING*` and `README*` files at the top level of the project

`Cargo.toml`, sources, `target/` and other files are left out. Tabby RS reads packages of up to 64 MiB; `pack` refuses a larger package and the application does not install it

Raise the manifest's `version` before packaging a new release

## Install from file

In Tabby RS open Settings → Plugins and click Install from file at the top of the page, then choose the `.tar.gz`. The plugin is copied to the plugins folder and listed under Installed. Click Enable to run it; when it declares capabilities that need consent, Enable lists them first and the plugin runs once they are confirmed. Installing, upgrading, enabling and disabling take effect without a restart

During development there is no need to package each time: Add development folder on the same page loads the built component from the project folder and reloads it on changes (see [getting-started.md](getting-started.md))

## Before a release

- `cargo test`: the tests on the mock host pass
- `tabby-plugin check`: no errors, and every warning looked at (unused capabilities, unused exports, missing translations)
- The manifest's `version` is raised, and `description`, `authors`, `license` and `repository` are filled in
- `Cargo.toml` depends on the SDK from crates.io by version: a project created with `--sdk` has a local `path` in its dependencies; remove the `path` and keep `version` before publishing the source
- `tabby-plugin pack` builds the package; `tabby-plugin check <package>.tar.gz` checks the package itself. Install it once with Install from file and check that enabling, the permission confirmation and the features work

## Plugin index

To list the plugin under Settings → Plugins → Available, register its releases in the plugin registry: see [publish.md](publish.md)
