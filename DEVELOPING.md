# Developing

## Shell

[devenv](https://devenv.sh) provides Rust, Buck2, clang, Tailwind, reindeer, and age. Enter it with `devenv shell`. On entry it writes `.buckconfig.devenv`, which gives Buck the absolute tool paths that build scripts need.

## Build and test

```
buck2 build //crates/...
buck2 test //crates/...
buck2 run //crates/pastry-cli:pastry -- --help
```

`devenv up` runs a local server on `127.0.0.1:8080`. It keeps its database, file contents, and a generated master token under `.devenv/state/pastry`. To upload to it, log in and approve the request with the token from `.devenv/state/pastry/master-token`:

```
XDG_CONFIG_HOME=$PWD/.devenv/state/cli pastry login --server http://127.0.0.1:8080
XDG_CONFIG_HOME=$PWD/.devenv/state/cli pastry file.rs
```

Setting `XDG_CONFIG_HOME` keeps the local server's token out of your real configuration.

## Layout

- `crates/pastry-core`: paste IDs and the upload form contract.
- `crates/pastry-client`: the upload client.
- `crates/pastry-cli`: the `pastry` command.
- `crates/pastry-server`: the web server. `assets/input.css` is the Tailwind input. The `css` rule in its BUCK file scans the Rust sources for class names and builds the style sheet that the server embeds. `assets/pastry.js`, also embedded, switches between a paste's files without reloading the page. Pages work without it.
- `third-party/rust`: Rust dependencies.
- `nix`: the Nix package and NixOS module.

## Snapshot tests

Parsers and renderers are tested with [Insta](https://insta.rs) snapshots in `src/**/snapshots`. A changed result fails the test and writes a `.snap.new` file next to the snapshot. Review it, then rename it over the `.snap` file and delete its `assertion_line` header line.

## Dependencies

`third-party/rust/Cargo.toml` lists every external crate. [reindeer](https://github.com/facebookincubator/reindeer) turns it into `third-party/rust/BUCK`. Buck downloads crates by checksum at build time, so nothing is vendored.

To add or update a dependency:

1. Edit `third-party/rust/Cargo.toml` and run `cargo generate-lockfile` in that directory.
2. Run `reindeer --third-party-dir third-party/rust buckify`.
3. When reindeer warns about a build script, add `third-party/rust/fixups/<crate>/fixups.toml` with `buildscript.run = true` or `false`, then buckify again.
4. Add the crate to the `deps` of the first-party BUCK files that use it.

## Nix package

`nix build` builds both programs with Buck2 inside the Nix sandbox. The sandbox has no network, so Nix fetches every crate listed in `Cargo.lock` and Buck reads them from a local directory (`build_defs/crates.bzl`). The sandbox also has no `/usr/bin/env`, so the build expands Buck's bundled prelude and points its scripts at coreutils.

## Authentication

- The master token is the only configured secret. `POST /login` trades it for a session cookie, signed with the token and valid for 30 days. Changing the token ends every session.
- An unlocked browser can upload through the form, approve device logins at `/device`, and revoke devices. The approval page takes the device's code only from a typed form, sent by POST, so a link cannot carry a code to the approval step.
- `pastry login` starts a device login at `/api/device/start` and polls `/api/device/poll` until the browser approves it. Waiting logins live in memory for 10 minutes. On approval the server creates a random device token, stores only its SHA-256 in the `devices` table, and returns the token once.
- `/new` and `/api/pastes` check for a session or a device token in middleware, before reading any of the body. The master token is not accepted as a bearer token.

## Deploying

`nixosModules.default` adds `services.pastry`: the server as a hardened systemd service behind Caddy, which gets a certificate from Let's Encrypt and keeps no access log. The master token and S3 credentials are paths to files on the server, such as agenix secrets.

paste.landaire.net runs on the `apps` server, whose NixOS configuration and secrets are in `~/dev/apps`. That repository takes `github:landaire/pastry` as a flake input. After pushing a change here, update the input and deploy from there:

```
cd ~/dev/apps
nix flake update pastry
nixos-rebuild switch --flake path:.#apps --target-host root@apps.tail8a811.ts.net
```

File contents and database copies go to the `landaire` bucket in Hetzner Object Storage, under the `pastry/` prefix. The server copies its SQLite database to `pastry/backups/latest.sqlite` a minute after any change, and keeps one copy per day under `pastry/backups/daily/`. If the database file is missing when the server starts, it downloads the latest copy. A new machine with an empty disk therefore picks up where the old one stopped, losing at most the last minute of pastes.

Private manifests in those copies are encrypted, so the backups need no more protection than the bucket.

Uploads that a client abandons partway can leave incomplete multipart uploads in the bucket. A bucket lifecycle rule that aborts incomplete multipart uploads after a day removes them.
