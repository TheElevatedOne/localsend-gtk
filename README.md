# LocalSend GTK

![Static Badge](https://img.shields.io/badge/CLAUDE-VIBECODED?style=for-the-badge&logo=claude&label=VIBECODED&labelColor=%23333333&color=%23de7356)

<p align="center"><img src="gtk/data/icons/hicolor/128x128/apps/org.localsend.localsend_app.png" alt="LocalSend icon" width="128"></p>

A file sharing app for Linux, written in Rust with GTK 4 (no libadwaita). It rewrites the desktop app of
[LocalSend][upstream] (Flutter) on top of LocalSend's own Rust protocol crate, so it sends files, folders and text
to LocalSend on any other device in your local network, without an internet connection.

![The Send tab with three selected items and three nearby devices](docs/screenshots/send.png)

| Receive | Incoming request | Transfer |
|---|---|---|
| ![Receive tab with the device name, address and Quick Save](docs/screenshots/receive.png) | ![Request page asking to accept files from another device](docs/screenshots/request.png) | ![Progress page with per-file and total progress](docs/screenshots/progress.png) |

## Sections

- **[Features](#features)**
- **[What changed from LocalSend](#what-changed-from-localsend)**
- **[Installation](#installation)**
- **[Desktop App](#desktop-app)**
  - [Configuration](#configuration)
- **[Command line client](#command-line-client)**
- **[Troubleshooting](#troubleshooting)**
- **[Building](#building)**
- **[Credits and license](#credits-and-license)**

## Features

- **Works with every LocalSend**: protocol v2 over HTTPS with per-device certificates, multicast discovery
  (IPv4 and IPv6) and subnet scans. The protocol code is upstream's.
- **Send** files, folders, text and the clipboard (<kbd>Ctrl</kbd>+<kbd>V</kbd>), or drop files on the window.
  `localsend FILE…` adds files to the window that is already open.
- **Receive** with Accept/Decline, **Quick Save** (off, favorites only, everyone) and an optional PIN.
- **Favorites and manual sending** by IP address or hashtag (`#42`). A favorite only gets files when the device
  answering at its address still has the saved fingerprint.
- **Share via link / Receive via link**: browsers download from or upload to this device, with a QR code.
- **History**, **tray icon** (StatusNotifierItem), **autostart**, desktop notifications with Accept/Decline.
- **Follows the GTK theme**: all colours come from the GTK theme (pywal themes included), corners are square and
  the window has no title bar.

| Part | Binary / file | Use it for |
|---|---|---|
| Desktop app | `localsend` (`gtk/`) | Sending and receiving with a window |
| Command line client | `localsend-cli` (`cli/`) | Terminals and scripts; built from source |
| Protocol crate | `packages/core` | The LocalSend protocol in Rust, shared by both |
| Signaling server | `server/` | WebRTC signaling, deployed separately |

## What changed from LocalSend

- **Linux only.** The Flutter app and its Android, iOS, macOS and Windows builds are not part of this repository.
  Use [LocalSend][upstream] on those platforms.
- **English only** for now.
- **Own configuration** in `~/.config/localsend`. The first start imports the settings, identity and favorites of
  the Flutter app (read-only), so other devices keep recognizing this one.
- **No in-app donations, update check or "What's new" page.**
- The window class is `localsend`.

## Installation

Requirements: Linux, GTK 4.10 or newer. A tray icon needs a StatusNotifierItem host (Waybar, KDE Plasma, …).

### Arch Linux

The packages are not on the AUR yet. The PKGBUILDs are in [aur/](aur):

| Package | Builds |
|---|---|
| `localsend-gtk-bin` | The release tarball (once a release exists) |
| `localsend-gtk-git` | The current `main` branch from source |

```sh
git clone https://github.com/TheElevatedOne/localsend-gtk.git
cd localsend-gtk/aur/localsend-gtk-git
makepkg -si
```

Both replace the `localsend` package.

### Release tarball

[Releases][releases] carry `localsend-gtk-<version>-linux-x86_64.tar.gz`, laid out for `/usr`:

```sh
tar -xzf localsend-gtk-<version>-linux-x86_64.tar.gz
sudo cp -a localsend-gtk-<version>-linux-x86_64/{bin,share} /usr/local/
```

## Desktop App

Start `localsend` from your application menu or a terminal. The window has three tabs:

- **Receive** shows this device's name, its addresses (`#42` is the last number of the IPv4 address, which other
  devices accept in **Manual sending**) and **Quick Save**: Off, Favorites (accept requests from favorite devices
  without asking) or On.
- **Send** collects files, folders, text and the clipboard (<kbd>Ctrl</kbd>+<kbd>V</kbd>), or whatever you drop on
  the window, and lists the nearby devices. Click a device to send. **Share via link** serves the selection to
  browsers, **Receive via link** (on the Receive tab) lets browsers upload to this device.
- **Settings** holds everything else: the tray, autostart, the download folder, a receive PIN, the device name, port,
  encryption and network interfaces.

Files given on the command line are added to the send selection; a second `localsend` call hands them to the
running window:

```sh
localsend report.pdf ./photos
```

| Option                   | Effect                                                                    |
|--------------------------|---------------------------------------------------------------------------|
| `--hidden`               | Start in the tray without showing the window (what autostart uses)        |
| `--version`              | Print the version                                                         |
| `--self-test`            | Build every page without showing it, then exit (77 without a display)     |
| `--screenshot PAGE FILE` | Render a page with sample data to a PNG, without network access           |

### Configuration

The app keeps its files in `$XDG_CONFIG_HOME/localsend` (usually `~/.config/localsend`) and creates them on the first
start. On that first start it also imports the settings, the identity and the favorites of the former Flutter app
from `~/.local/share/org.localsend.localsend_app/shared_preferences.json`, so other devices keep recognizing it.

| File             | Contents                                                                      |
|------------------|-------------------------------------------------------------------------------|
| `settings.toml`  | The settings below, written by the Settings tab                               |
| `identity.pem`   | This device's certificate and private key; its SHA-256 identifies the device |
| `favorites.json` | Favorite devices                                                              |
| `history.json`   | Received files and messages (the latest 200)                                  |

| Key in `settings.toml`         | Default                 | Description                                                  |
|--------------------------------|-------------------------|--------------------------------------------------------------|
| `alias`                        | random, e.g. `Cute Tomato` | The name other devices see                                |
| `device_type`, `device_model`  | `desktop`, `Linux`      | Shown on other devices                                       |
| `port`                         | `53317`                 | HTTP server and multicast port                               |
| `multicast_group`              | `224.0.0.167`           | Discovery group (IPv6: `ff12::fd3a:e420`)                    |
| `https`                        | `true`                  | Encryption; `false` serves plain HTTP                        |
| `network_whitelist`, `network_blacklist` | `[]`          | Interface address patterns, `*` matches one number           |
| `discovery_timeout_ms`         | `500`                   | Timeout per address of a subnet scan                         |
| `destination`                  | the Downloads folder    | Where received files are saved; folders are recreated        |
| `quick_save`                   | `off`                   | `off`, `favorites` or `on`                                   |
| `receive_pin`                  | `""`                    | PIN that senders have to enter; empty for none               |
| `auto_finish`                  | `false`                 | Close the progress page after a successful transfer          |
| `save_to_history`              | `true`                  | Record received files and messages                           |
| `verify_checksums`             | `true`                  | Check the SHA-256 that senders provide                       |
| `create_checksums`             | `false`                 | Send a SHA-256 of every file                                 |
| `send_mode`                    | `single`                | `single` clears the selection after a transfer, `multiple` keeps it |
| `share_via_link_auto_accept`   | `false`                 | Accept browsers in "Share via link" without asking           |
| `receive_via_link_auto_accept` | `false`                 | Accept uploads in "Receive via link" without asking          |
| `show_tray_icon`               | `true`                  | Show the tray icon                                           |
| `minimize_to_tray`             | `false`                 | Closing the window hides it to the tray                      |

Autostart is a desktop entry, `$XDG_CONFIG_HOME/autostart/localsend_app.desktop`, written by **Settings → General →
Autostart after login**.

## Command line client

`localsend-cli` is upstream's terminal client for the same protocol. It is not packaged here; build it with
`cargo build --release --package localsend-cli` and run `localsend-cli --help` for every option and hotkey.

```sh
localsend-cli send report.pdf photo.jpg ./project-backup     # pick the device from a list
localsend-cli send --to "Cute Tomato" report.pdf             # by exact alias or IP address
echo "Hello" | localsend-cli send --to "Cute Tomato" --text -
```

## Troubleshooting

| Issue | Solution |
|---|---|
| Device not visible | Disable AP isolation on the router; it blocks connections between devices. |
| Device not visible | Open TCP and UDP port 53317 in the firewall of both devices. |
| Device not visible | If a VPN is active, allow LAN traffic or turn the VPN off. |
| Device not visible | Use **Manual sending** with the receiver's IP address. If that works, add the device to the favorites. |
| "Multicast discovery is unavailable" on the Send tab | Devices are then only found by scanning. Check **Settings → Network** (interfaces, multicast group). |
| Speed too slow | Use 5 GHz Wi-Fi or a cable. Turning off **Encryption** on both devices also helps. |

Report bugs in the [issues][issues]. Say which version (`localsend --version`) and what the other device runs.

## Building

You need [Rust](https://www.rust-lang.org/tools/install) (the version is pinned in
[rust-toolchain.toml](rust-toolchain.toml)) and the GTK 4 development files: `sudo pacman -S gtk4` (Arch),
`sudo apt install libgtk-4-dev` (Debian, Ubuntu) or `sudo dnf install gtk4-devel` (Fedora).

```sh
git clone https://github.com/TheElevatedOne/localsend-gtk.git
cd localsend-gtk
cargo build --release --package localsend-gtk    # target/release/localsend
sudo packaging/install.sh target/release/localsend /usr/local
```

`packaging/install.sh` installs the binary, the desktop entry, the icons, the AppStream metadata and the bash, zsh
and fish completions under the given prefix. `packaging/make-release-tarball.sh <version>` packs the same files
into `dist/`.

```sh
cargo test --package localsend-gtk
cargo run --package localsend-gtk -- --self-test    # builds every page offscreen
```

## Credits and license

This is a fork of [LocalSend][upstream] by Tien Nam Do and its contributors. The protocol crate, the command
line client and the signaling server are theirs; the GTK app replaces the Flutter app. The project is not
affiliated with or endorsed by LocalSend. The protocol is documented in
[localsend/protocol](https://github.com/localsend/protocol).

Licensed under the [Apache License 2.0](LICENSE).

[upstream]: https://github.com/localsend/localsend
[releases]: https://github.com/TheElevatedOne/localsend-gtk/releases
[issues]: https://github.com/TheElevatedOne/localsend-gtk/issues
