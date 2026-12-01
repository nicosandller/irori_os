<h1 align="center">
  <img src="assets/irori-banner-a.svg" alt="IroriOS: a fast, modular, single-binary smart home core written in Rust" width="640">
</h1>

<p align="center">
  <a href="INSPIRATION.md"><b>Why and what</b></a> ·
  <a href="ROADMAP.md"><b>How and when</b></a> ·
  <a href="docs/guide.md"><b>Guide</b></a> ·
  <a href="docs/specs/entities.md"><b>Entity model</b></a> ·
  <a href="docs/specs/extensions.md"><b>Extensions</b></a> ·
  <a href="dev/README.md"><b>Try it on a Mac</b></a>
</p>

## What it does today

- **Devices:** a registry with live state, and a Devices page that shows everything and switches it.
  Devices come from extensions, such as ESPHome, which finds devices on your network and connects to
  them, sensors and all.
- **Floorplan:** a page that draws the home (walls, doors and windows) with the devices live on it.
- **Automations:** an extension you install. Flows are drawn on a canvas, every run is traced,
  near-misses are kept, and you get dry runs and a 24-hour backtest
  ([flows](docs/specs/flows.md)).
- **People and rooms:** the first run asks who you are, with a password that locks the home to
  you, and the home's time zone ([config §3.10](docs/specs/config.md)). Give a person only some
  rooms and the rest of the home doesn't exist for them, on every page and address. A regular user
  can write automations that stay inside their rooms, and an owner-only activity log records every
  change and every refusal ([access](docs/specs/access.md)).
- **API and command line:** other programs use scoped tokens, and the page hears changes over
  `/api/ws` ([API](docs/specs/api.md)). The same binary talks to a running Irori
  ([CLI](docs/specs/cli.md)).

## Install

```sh
curl -fsSL https://github.com/nicosandller/irori_os/releases/latest/download/install.sh | bash
```

The installer picks the [release](https://github.com/nicosandller/irori_os/releases) for your OS
and CPU, checks its SHA-256 against the release's `SHA256SUMS`, installs `irori` in
`~/.irori/bin` and adds that folder to your shell config. Open a new shell to pick it up.
Releases are built for `linux-x64` and `linux-arm64` (both static musl), `darwin-x64` and
`darwin-arm64`.

Installer options, a system-wide install and uninstalling are in
[the guide](docs/guide.md#installer-options).

## First run

```sh
irori run                                  # http://127.0.0.1:8480
```

Open the page. The welcome asks who you are and for a password; from then on Irori asks who is
there before it shows anything. Until that owner is set up the home is open, so Irori listens
only on `127.0.0.1`. To reach it from another device, such as your phone, pass both
`--bind 0.0.0.0:8480` and `--allow-unauthenticated-lan`: the first makes Irori listen beyond
this machine, and the second says you accept that while the home is open. Add `--tls` to serve
https so the password travels encrypted: Irori makes its own certificate the first time (your
browser asks about it once), or uses `tls/cert.pem` and `tls/key.pem` from the data directory.

## Using it

[The guide](docs/guide.md) covers running Irori (its options, `irori.toml`, ports, the command
line and the HTTP API) and the web page: adding devices, ESPHome, names and rooms, helpers and
the config files.

## Development

### Build from source

Needs stable Rust (pinned in `rust-toolchain.toml`):

```sh
rustup target add wasm32-unknown-unknown   # once: what the UI compiles to
cargo install trunk --locked               # once: builds the UI
cargo xtask install                        # build the UI and install `irori`
```

`cargo xtask install` copies the binary rather than linking to the checkout, so **run it again
after pulling or changing anything**. `irori version` and the Settings page show the commit it
was built from, with `-modified` if the tree had uncommitted changes. A build at a release tag
reports that version; any other build is the next release's development build, such as
`0.7.0-dev`.

To run from the checkout without installing, put the same commands after `cargo run --`:

```sh
cargo run -- run                                # http://127.0.0.1:8480
cargo run -- run --log-level debug              # log every device and state change
cargo run --no-default-features -- run          # barebones: no web UI, no assistant
```

The web UI is a separate wasm crate, so `cargo build` alone needs no wasm toolchain and serves a
placeholder page at `/`. `cargo xtask ui` builds the UI without installing. To work on the UI
with live reload, see [crates/irori-ui/README.md](crates/irori-ui/README.md). Release binaries
always include it.

### Try it in a Pi-like container

`dev/pi` runs Irori in a Raspberry Pi-like `linux/arm64` Debian container. It is the way to try a
pull request on a Mac before approving it:

```sh
dev/pi up                             # http://127.0.0.1:8480
dev/pi review <pr-number>             # check out, check, run, smoke test
```

See [dev/README.md](dev/README.md).

### Static binary for a Raspberry Pi

```sh
cargo install cargo-zigbuild          # also needs zig on PATH
rustup target add aarch64-unknown-linux-musl
cargo zigbuild --release -p irori --target aarch64-unknown-linux-musl
scp target/aarch64-unknown-linux-musl/release/irori pi@raspberrypi.local:
ssh pi@raspberrypi.local ./irori serve --bind 0.0.0.0:8480 --allow-unauthenticated-lan
```

## Checks (same as CI)

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo clippy --locked -p irori --no-default-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked -p irori --no-default-features
cargo xtask check-deps                # crate dependency rules, ROADMAP §2.1
cargo xtask check-docs                # the docs' default-feature claims match the manifest
cargo xtask schemas --check           # schemas/ matches irori-types (run without --check to update)
```

`dev/pi check` runs exactly this list on Linux arm64 in Docker. CI also checks the shell scripts
with `bash -n`, and in a job of its own formats, lints, tests and builds the web UI
(`cargo xtask ui`) and checks its download size against a budget. That job needs `trunk`, which
the Pi container doesn't carry, so run `cargo xtask ui` on the host after changing the UI.

CI runs on every pull request and every push to `main`. It also builds `x86_64` and `aarch64`
musl binaries, smoke-tests the `aarch64` one under QEMU, and uploads them as workflow artifacts.

## Layout

```
assets/        brand: logo marks, banner, favicon, social card (see assets/README.md)
docs/specs/    specifications: entities, extensions, protocols, config, flows, access, api, cli, …
schemas/       JSON Schemas generated from irori-types (`cargo xtask schemas`)
fixtures/      golden examples, valid and invalid, checked by the tests
crates/        irori-types, irori-core, irori-protocol, irori-rules, irori-recorder,
               irori-config, irori-client, irori-cloud, irori-flow-types, irori-flows,
               irori-ha-discovery, irori-helpers, irori-node-runtime, irori-ui-kit,
               irori (the binary), and irori-ui
               (the Leptos web UI: wasm, built by `cargo xtask ui`, outside the workspace)
extensions/    first-party extensions: automations, demo, and protocols/{airgradient, cast,
               esphome, homeassistant, matter, mqtt, onvif, switchbot, tplink, zigbee}
extras/        irori-assist (providers and prompts; the control plane is in the default build, weights are not)
xtask/         repository automation (`cargo xtask …`)
```

## Maintainers

- [@nicosandller](https://github.com/nicosandller)
- [@superflyer11](https://github.com/superflyer11)

Maintainers review and merge pull requests, triage issues and set milestones.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md): one change per pull request, the checks above before
review, and how AI-assisted work is handled. Vulnerabilities go through [SECURITY.md](SECURITY.md).

## License

Apache-2.0. See [LICENSE](LICENSE).
