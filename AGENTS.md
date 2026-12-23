# AGENTS.md

This is LocalSend GTK (`TheElevatedOne/localsend-gtk`), a fork of `localsend/localsend` (remote `upstream`) whose
Flutter app is replaced by a GTK 4 app. Upstream disallows AI generated contributions: never open pull requests or
push there. Upstream changes to `packages/core`, `cli/` and `server/` are merged in with `git merge upstream/main`
(delete the Flutter files the merge brings back, then adapt `gtk/` to core API changes).

This file provides guidance to LLMs when working with code in this repository.

## Repository layout

This is a Rust monorepo: a GTK 4 desktop app and a CLI on top of a Rust protocol implementation.

| Path               | What it is                                                                                                   |
|--------------------|--------------------------------------------------------------------------------------------------------------|
| `gtk/`             | The Linux desktop app (`localsend-gtk`, binary `localsend`, app ID `org.localsend.localsend_app`, window class `localsend`). GTK 4 via gtk4-rs, no libadwaita. |
| `packages/core/`   | Rust crate `localsend`: protocol, HTTP server/client, crypto, discovery, WebRTC. No UI dependency.           |
| `server/`          | Axum WebSocket signaling server for WebRTC (`/v1/ws`). Deployed separately, see `server/Dockerfile`.         |
| `cli/`             | Rust CLI crate (`localsend-cli`): interactive terminal client on top of `packages/core` (v2 HTTP + multicast). |
| `support/scripts/` | `release.sh` (version bump) and the macOS CLI build.                                                         |

The four crates form a single Cargo workspace rooted at the repository root: one shared `Cargo.lock` and `target/`, and `[profile.*]` settings live only in the root `Cargo.toml` (member profiles would be ignored).

Dependency direction: `gtk` → `localsend` core, `cli` → `localsend` core.

The Flutter app (Android, iOS, macOS, Windows, the old Linux build) was removed; it lives on upstream.

## Commands

Run from the repository root.

```bash
cargo run --package localsend-gtk                      # the desktop app
cargo clippy --package localsend-gtk --all-targets
cargo test --package localsend-gtk
cargo run --package localsend-gtk -- --self-test       # builds every page offscreen; exit 77 without a display
cargo run --package localsend-gtk -- --screenshot send /tmp/send.png   # a page with sample data, no network
packaging/update-translations.sh                       # translations and credits from upstream/main
cargo test --features full                             # in packages/core — see "Core crate features" below
cargo clippy --features full                           # in packages/core
cargo check --package localsend-cli
cargo test --package server
```

GTK 4.10 or newer is required (gtk4-rs feature `v4_10`); CI (`.github/workflows/build.yml`) builds in an Arch Linux container.

## Core crate features

`packages/core` gates almost everything behind Cargo features (`crypto`, `http`, `multicast`, `webrtc`, `webrtc-signaling`, `full`), and `default = []`. **Always build and test it with `--features full`.** A bare `cargo check`/`cargo build` fails because modules are declared unconditionally while their dependencies are optional — that is pre-existing and expected, not a regression.

## Architecture

### Desktop app (`gtk/`)

- `src/main.rs` — `gtk::Application` with `HANDLES_OPEN` (one instance per session; a second `localsend FILE…` hands the files to it), the `--hidden`, `--self-test` and `--screenshot` modes, and `load_startup` (settings, identity, favorites, history, one-time import of the Flutter app's `shared_preferences.json`).
- `src/backend/` — everything on the tokio runtime (`backend::runtime()`). `Network` is an actor that owns the HTTP server and the discovery, so starts, restarts and stops never overlap; it restarts the discovery only when a discovery-relevant setting changed. `send.rs` is one outgoing transfer (prepare-upload with PIN retry, uploads, cancel). `files.rs` turns the selection into `FileDto`s (folders recursively, a single short text as a message).
- `src/ui/` — all state lives on the GTK main thread in one `Rc<App>` (`ui/mod.rs`); the pages are in `Pages`, reached through `app.ui()`, and replaced as a whole when the language changes. `show_page` shows a tab or pushes a page on a back stack (`go_back`, Escape). The settings are one struct (`settings_page.rs`) with a category list and one stack page per category. The network side reports through a single `BackendEvent` channel that a `glib::spawn_future_local` loop drains; responder oneshots (`decision_tx`, `target_tx`) are answered from there. Pages are plain structs with `new(&Weak<App>)` and `refresh(&App)`; there is no widget subclassing.
- Do not hold a `RefCell` borrow of `App` state across a call that refreshes a page: the refresh borrows the same state.
- `data/verify-icons/` holds the upstream app's fingerprint alphabet (Material Icons, order in `alphabet.txt`); `util::verification` must stay identical to upstream's `fingerprintToIcons`, or the Verify page disagrees with the other apps.
- Persistence: `$XDG_CONFIG_HOME/localsend/` — `settings.toml` (`config.rs`, every key has a serde default), `identity.pem` (`identity.rs`), `favorites.json` and `history.json` (`store.rs`). Offline mode (`--self-test`, `--screenshot`) uses a temporary directory and never writes the user's files.
- Styling: `data/style.css`, loaded at application priority. Colors come only from the theme's named colors (`@theme_bg_color`, `@borders`, …); corners are square. The window is undecorated.
- Tray: `ksni` (StatusNotifierItem over D-Bus); its menu sends `BackendEvent::Tray`.

### Networking (Rust)

The HTTP server and client live in the core crate. `packages/core/src/http/server/` implements protocol v2 (v1 endpoints are not served) plus the "web send" download flow (`server/web.rs`).

Integration is channel-based: `start_with_port` takes a `ServerConfigV2 { pin, event_tx, web_send }` and emits `ServerEventV2` events (`Register`, `PrepareUpload` with a `decision_tx` oneshot, `FileUpload` with a byte stream + `result_tx`, `PrepareDownload`, `SessionEnd`, `PrepareUploadAborted`, `CancelReceived`). Only **one upload session is active at a time**; cancellation safety comes from drop guards (`PendingSessionGuard`, `UploadGuard`, `PendingWebSessionGuard`). There is deliberately no `auto_accept` in core — the app auto-accepts by answering `decision_tx` immediately. New server→app interactions should extend `ServerEventV2` rather than adding side channels.

The GTK app routes these events in `gtk/src/ui/mod.rs` (`handle_server_event`). Save targets are decided there (`util::receive_path`: the destination folder plus the sanitized folder structure of the sender's file name, never outside the destination) and written by the core as a `FileUploadTarget::Path`.

Server event `ip`s are `PeerIp` (IP + IPv6 scope): a link-local peer renders as `fe80::1%3`, which the HTTP client accepts back as a host, so event ips stay dialable.

TLS uses per-device on-the-fly certificates with **mandatory client certificates** (optional while the web pages are served, so browsers can connect); the peer identity is the uppercase-hex SHA-256 of the client cert DER, and `Register` is simply not emitted when a payload's claimed fingerprint disagrees with the cert or no cert was presented; `prepare-upload` with a cert whose fingerprint disagrees with the claim is rejected with 403. Use `PrepareUpload`'s `sender_fingerprint`, never `info.fingerprint`: it is the cert fingerprint on TLS, the self-reported one only in encryption-off mode, and `null` for a cert-less TLS client (a browser while the web pages are served) — such a sender is anonymous and must never match a favorite.

Both the receive pin and the web-send pin are fixed at server start, so changing either restarts the server.

Web assets for the browser download page are embedded from `packages/core/assets/web/`.

### Multicast discovery (Rust)

`packages/core/src/multicast/` (feature `multicast`, independent of `http`) implements UDP multicast discovery for protocol v2.2 — v1 messages are not parsed.
Integration mirrors the HTTP server: `multicast::start` takes a `MulticastConfig { group, group_v6, port, interface_filter, device, event_tx }` and emits `MulticastEvent::Discovered { ip, message }`; the returned `MulticastHandle` offers `announce` (the announcement burst) and `wait_stopped`.

UDP is **announce-only**: responses go back over HTTP as a unicast register request to the announcing device.

The discovery store (`packages/core/src/discovery/store.rs`) dedupes devices by fingerprint. Over plain HTTP a fingerprint is only claimed, so once a device is reached over (pinned) HTTPS it is `verified`: its HTTP channels are dropped and later HTTP observations of that fingerprint are ignored, otherwise anyone could route transfers to a known device through an unpinned HTTP channel.

One socket is bound per interface IPv4 address (`SO_REUSEPORT`/`SO_REUSEADDR` + `IP_MULTICAST_IF`), because a single socket only sends on one interface. Multicast loopback stays on so that instances on one host see each other; own messages are dropped by fingerprint. IPv6 is a LocalSend extension (group `ff12::fd3a:e420`, `DEFAULT_MULTICAST_GROUP_V6`), enabled by setting `group_v6`: one `IPV6_V6ONLY` socket per interface, joined by interface index. `Discovered` carries the source's scope ID (interface index), which link-local IPv6 sources need for the HTTP answer.

### i18n

`gtk/src/i18n.rs` reads the upstream app's Slang JSON files, embedded from `gtk/data/i18n/` (`tr("sendTab.title")`, `tr_args`, `tr_plural`, `tr_list`; `@:links`, `{params}`, English fallback per key). Use an upstream key whenever one fits. Strings only this app has go to `gtk/data/i18n/gtk-en.json` under `gtk.` and stay English. A unit test checks that every literal key passed to `tr*` exists. After merging upstream, run `packaging/update-translations.sh`: it copies the translation files and regenerates `gtk/src/ui/credits.rs` (the About page's credits); a new locale also needs an entry in `i18n::LOCALES`. Changing the language rebuilds all pages (`App::rebuild_pages`), so pages must not keep state that is not in `App`.

## Release notes

`gtk/Cargo.toml` and `cli/Cargo.toml` carry the same version (the CLI prints it in its start banner) — CI fails on a mismatch. `support/scripts/release.sh <version>` bumps both. A release is the tag `<version>` (no `v`): the workflow fails when the tag differs from the version, builds the tarball with `packaging/make-release-tarball.sh` and publishes it with the `## <version>` section of `CHANGELOG.md` as notes. Afterwards run `updpkgsums` in `aur/localsend-gtk-bin`. `packaging/install.sh` is the one place that lists the installed files (binary, desktop entry, icons, metainfo, completions in `gtk/data/completions/`); new command line options need all three completion files updated.
