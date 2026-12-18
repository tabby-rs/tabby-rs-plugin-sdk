# Publish to the index

Tabby RS lists the plugins of a signed plugin index under Settings → Plugins → Available, where users install and upgrade them. The index is generated from the registry repository [tabby-rs/tabby-rs-plugins](https://github.com/tabby-rs/tabby-rs-plugins): each plugin has a file `registry/<id>.toml` there with its repository and the address, SHA-256 and size of each version's package. Packages stay in the releases of your own repository; the registry builds nothing

## Before you start

- The plugin's source is in a public repository
- `tabby-plugin` is installed, the same version the registry's PR check uses:

```bash
cargo install tabby-plugin-cli --version 1.0.0 --locked
```

- The checklist in [packaging.md](packaging.md#before-a-release) is done

## Publish a version

1. Raise `version` in `plugin.toml`, then package and check:

```bash
# Writes dist/<id>-<version>.tar.gz and prints its SHA-256
tabby-plugin pack

# Checks the package itself
tabby-plugin check dist/my-tool-1.0.0.tar.gz
```

2. Create a release in your repository and attach the package
3. Fork tabby-rs/tabby-rs-plugins and add `registry/<id>.toml`, or append a `[[versions]]` to it for a new version:

```toml
id = "my-tool"
repository = "https://github.com/<owner>/<repo>"

[[versions]]
version = "1.0.0"
url = "https://github.com/<owner>/<repo>/releases/download/v1.0.0/my-tool-1.0.0.tar.gz"
sha256 = "<SHA-256 of the package, lowercase hex>"
size = 12345
```

4. Check the entry in your checkout of the registry, then open a pull request and fill in its template:

```bash
tabby-plugin registry check .
```

Once the pull request is merged, the index is generated again and Tabby RS sees the new version the next time it reads the index

## Entry fields

| Field | Value |
|---|---|
| `id` | The plugin id, the same as the file name and as `id` in the package's `plugin.toml` |
| `repository` | `https://` address of the plugin's source and release repository |
| `versions` | One `[[versions]]` per published version |
| `versions.version` | The version, the same as `version` in the package's `plugin.toml` |
| `versions.url` | `https://` address of the package |
| `versions.sha256` | SHA-256 of the package, 64 lowercase hex digits |
| `versions.size` | Size of the package in bytes, 1 to 64 MiB |
| `versions.yanked` | `true` withdraws the version; `false` when left out |

Unknown fields are errors

## Changing an entry

- `repository` is bound to the id when the plugin is first registered and cannot change
- A published version's `url`, `sha256` and `size` cannot change: when a package has a problem, publish a new version
- A version is never removed; set `yanked = true` instead. Tabby RS does not install a yanked version or offer it as an upgrade, and shows Version withdrawn on an installed copy of it

## Review

The pull request's check runs `tabby-plugin registry check` against the base branch, without secrets, so it also runs for pull requests from forks. For each new version it downloads the package, compares its size and SHA-256 with the entry, checks that its `plugin.toml` has the entry's id and version, runs the checks of `tabby-plugin check` on it, and lists the capabilities, `network_hosts`, `process_programs` and `ssh_programs` it adds over the previous version that is not yanked. Nothing in the package is run

When the plugin declares `process`, `ssh-exec` or `files`, or a wildcard in `network_hosts` (`*`, `*.<domain>`), give the reason in the pull request. The maintainers merge once the declared permissions match what the plugin does

## In Tabby RS

- Available shows a plugin's highest version whose plugin API the application supports, whose `app` requirement the application version meets, that is not yanked and not blocked. A plugin API newer than the last released one (see [api.md](api.md) 1.2) counts as supported only in development builds of Tabby RS or with `TABBY_PLUGIN_API_UNRELEASED=1`, so versions declaring it are not offered to users before that API is released
- After startup the application reads the index once in the background; when installed plugins have newer versions of that kind, a notification lists them; clicking it opens the Installed tab of Settings → Plugins
- With "Update plugins automatically" on (the default), every time the index is read the application installs, without asking, the newer version of each installed plugin that declares no capability, `network_hosts`, `process_programs` or `ssh_programs` entry the installed version does not, then lists the updated plugins in a notification. A version declaring more is only listed in the notification above and waits for the user to upgrade and confirm. Plugins whose "Update automatically" is off, and plugins in a development folder, are not updated
- The Versions list of an installed plugin shows every version in the index, with the reason a version cannot be installed; installing a version from it, older ones included, turns off "Update automatically" for that plugin
- Plugins the maintainers list in `official.toml` show an Official badge
- Plugins or versions the maintainers list in `blocked.toml` are not installed from the index; an installed copy is disabled at once, cannot be enabled again, and shows Blocked with the reason

## Registry commands

The maintainers use two more commands:

```bash
# Check every entry, or with --base only those changed against that checkout; prints a Markdown report
tabby-plugin registry check <registry dir> [--base <registry dir>]

# Download every registered package into <out>/packages/, write <out>/index.json and, with --key, sign it
tabby-plugin registry index <registry dir> --out <dir> [--key <secret key file | ->] [--generated <time>]
```

- Against `--base`, `check` also reports the changes of `official.toml` and `blocked.toml`. A missing `registry/`, `official.toml` or `blocked.toml` counts as empty
- `index.json` lists every registered version with the `api`, `app` (left out when the package's `plugin.toml` has none), capabilities, `network_hosts`, `process_programs` and `ssh_programs` of its `plugin.toml`
- Package addresses are `https://`; `http://` is accepted only for loopback addresses, for a local test server
- The exit status is 1 when there are errors
- `tabby-plugin registry --help` describes the options
