# TrxCtrl

A control panel for [Hamlib](https://hamlib.github.io/)'s `rigctld` and the audio levels of an
amateur radio transceiver – written in Rust.

TrxCtrl starts and supervises `rigctld`, shows frequency, mode and meters of the rig, and
gives quick access to bands, power and PTT. Other programs such as Pat (Winlink) or data2g connect to the same
`rigctld`, so TrxCtrl can stay open next to them.

![TrxCtrl main window](docs/screenshot.png)

> **Status: early development (version 0.4.2; phases 1–5 of 6 done except tuning with an audio tone).** Core, rig control, the graphical user
> interface, terminal interface (TUI), web interface, audio levels and tuning with the internal tuner work. Tested with a
> Yaesu FTDX-10 on Linux. The detailed specification (German) is in
> [SPEZIFIKATION.md](SPEZIFIKATION.md), a German README in [README.de.md](README.de.md).

## Features

- **rigctld management** – starts the locally installed `rigctld` with the profile's settings,
  or attaches to one that is already running. Status LED: green = running,
  yellow = starting/stopping, red = error. On exit, `rigctld` can be stopped, kept running,
  or you are asked.
- **Device profiles** – several transceivers with their own rigctld, audio, tune and band
  settings.
- **Reliable serial port selection** – ports are listed with USB vendor/product, serial
  number and interface (e.g. *CP2105 · Yaesu Enhanced port (CAT)*), and stored as stable
  `/dev/serial/by-id` or `/dev/serial/by-path` links instead of `ttyUSB0`.
- **Seven-segment frequency display** – the mouse wheel over a digit changes exactly that
  digit; click for direct input. Digits are dimmed outside the configured band edges.
- **Mode and band selection in the display** – click on the mode (USB, LSB, USB-Data,
  LSB-Data, CW, AM, FM, RTTY) or on the band next to "MHz" to open a selection list.
  Bands recall the last frequency and mode (VFO A). Band plans of IARU Regions 1, 2 and 3
  are built in; edges, start frequency and mode are editable.
- **Meters** S, power, ALC and SWR; power setting in watts; PTT.
- **Audio levels** of the transceiver's sound device like pavucontrol (PulseAudio/PipeWire):
  input and output volume (max. 100 %), mute and level meters. The devices on the same USB
  hub as the CAT port are suggested automatically.
- **Tune** button that starts the rig's internal antenna tuner with reduced power.
- **Settings dialog** with all rigctld parameters, connection test and command-line
  preview. Shown automatically on first start.
- **Scalable user interface** (50–300 %, also Ctrl + / Ctrl − / Ctrl 0).
- **Languages** English and German; further languages can be added as text files.
- **Terminal interface (TUI)** – starts automatically when no display is available (e.g. via
  SSH on a Raspberry Pi), or with `trxctrl --tui`: frequency, mode, band, VFO, meters, power,
  tune, PTT, audio levels, profile change and settings – all with the keyboard.
- **Web interface** – operation from a browser (tablet, phone, headless shack computer) with
  the same functions and settings as the GUI; login for transmitting from the network.
- **Command line** for scripting and testing (`trxctrl status`, `trxctrl freq 14.074`, …).

### Planned

- Tune with an audio tone (for rigs without internal tuner)
- macOS and Windows support (the code is kept portable from the start)

## Installation (Debian 13 amd64, Raspberry Pi OS 13 arm64)

Download the `.deb` package from the
[releases page](https://github.com/HB9HBO/TrxCtrl/releases) and install it
(`_amd64.deb` for PCs, `_arm64.deb` for a Raspberry Pi 4/5 with the current 64-bit Raspberry Pi OS):

```sh
sudo apt install ./trxctrl_0.4.2-1_amd64.deb
sudo usermod -aG dialout $USER    # access to serial ports, then log in again
```

Without a desktop (e.g. Raspberry Pi OS Lite, servers) take the package `trxctrl-headless_…`.
It has no graphical interface and therefore needs no graphics libraries; TUI, web interface and
command line are the same. The two packages replace each other.

Step by step, including the packages needed, a self-compiled Hamlib and the web interface as a
systemd service (`systemctl --user enable --now trxctrl`): [docs/INSTALL.md](docs/INSTALL.md).

`apt` also installs Hamlib (`libhamlib-utils`, provides `rigctld`). TrxCtrl then appears in
the application menu (category *Ham Radio*). To build the package yourself:
`packaging/build-deb.sh` (without GUI: `--headless`; just the program:
`cargo build --release --no-default-features`). Releases are built by GitHub Actions
(`.github/workflows/release.yml`) when a tag `v*` is pushed.

## Requirements

- Rust (stable, ≥ 1.85)
- Hamlib with `rigctld` in `PATH` (or set the path in the profile)
- Linux: your user must be in the `dialout` group to access serial ports
- Linux build dependencies: PulseAudio client library and the usual X11/Wayland development
  libraries (e.g. on Debian/Ubuntu `libpulse-dev libxkbcommon-dev libwayland-dev libgl-dev`);
  at runtime PulseAudio or PipeWire (with pipewire-pulse)

## Build

```sh
git clone https://github.com/HB9HBO/TrxCtrl.git
cd TrxCtrl
cargo build --release
./target/release/trxctrl
```

Tests (the integration tests use the Hamlib dummy rig `rigctld -m 1` if installed):

```sh
cargo test --workspace
```

## First start

Without a configuration file, TrxCtrl opens the settings dialog:

1. **General** – callsign, language, scaling, what happens to `rigctld` on exit.
2. **rigctld** – transceiver model (searchable), serial port, baud rate, PTT type,
   address and port. *Local only* (default) makes `rigctld` listen on `127.0.0.1`; switch it
   off to listen on `0.0.0.0` so it is reachable from the network.
   Use **Test connection** to check the settings before saving.
3. **Bands** – enable/disable bands, adjust edges and start frequencies, choose the IARU
   region.

The configuration is stored in

| OS      | Path                                                 |
|---------|------------------------------------------------------|
| Linux   | `~/.config/TrxCtrl/Settings.ini`                     |
| macOS   | `~/Library/Application Support/TrxCtrl/Settings.ini` |
| Windows | `%APPDATA%\TrxCtrl\Settings.ini`                     |

### Example: Yaesu FTDX-10

The FTDX-10 has a CP2105 dual USB-to-UART bridge: interface 0 (*Enhanced port*) is CAT,
interface 1 (*Standard port*) can be used for PTT via RTS/DTR. Choose Hamlib model
**1042 (Yaesu FTDX-10)**, the *Enhanced port* and 38400 baud (matching the rig's menu).

The same from the command line:

```sh
trxctrl ports                                  # serial ports with USB ID, serial number, hint
trxctrl models yaesu ftdx                      # find the Hamlib model number → 1042
trxctrl profile add FTDX-10 --model 1042 --device ttyUSB2 --baud 38400
trxctrl config set --callsign N0CALL --on-exit ask
```

`--device ttyUSB2` is replaced by the stable `/dev/serial/by-…` path automatically.

### Using it with Pat, data2g and other programs

Programs that support Hamlib's network protocol connect to the `rigctld` started by
TrxCtrl – use the address and port of the TrxCtrl profile (default `127.0.0.1:4532`).
Each profile uses its own port.

Example for [Pat](https://getpat.io/) (Winlink), in `config.json`:

```json
"hamlib_rigs": {
  "ftdx10": { "address": "localhost:4532", "network": "tcp" }
}
```

and reference `"rig": "ftdx10"` in the transport section (e.g. `ardop` or `varahf`).

For data2g, select the Hamlib/rigctld (NET rigctl) connection and enter the same address
and port.

## Operation

| Action                          | How                                             |
|---------------------------------|-------------------------------------------------|
| Change frequency                | mouse wheel over a digit; ↑ / ↓ standard step   |
| Enter frequency                 | click on the display (`14.074`, `7074k`, …)     |
| Band / mode                     | click on band / mode in the display             |
| Back to receive immediately     | Esc                                             |
| Settings                        | Ctrl + ,                                        |
| Zoom                            | Ctrl + / Ctrl − / Ctrl 0                        |
| rigctld output                  | **Log** button                                  |

## Command line

Without a command, TrxCtrl starts the GUI, or the TUI if no display is available (`--tui` / `--gui`
force one of them).

### Terminal interface keys

![TrxCtrl terminal interface](docs/screenshot-tui.png)

| Key | Function | Key | Function |
|-----|----------|-----|----------|
| Tab | select frequency / power / audio input / output | Esc | stop tune/PTT at once |
| ←/→ | frequency: select digit; others: change value | ↑/↓ | frequency: change digit; others: ×10 |
| R | rigctld on/off | T | tune |
| P | PTT | M | mode list |
| B | band list | F | enter frequency |
| W | enter power | V | switch VFO |
| U | mute selected audio channel | O | change profile |
| L | larger log | S | settings |
| Q / Ctrl+C | quit | | |

Diagnostics of the TUI go to `~/.local/share/TrxCtrl/logs/trxctrl.log`. The TUI has its own
light and dark colour scheme, chosen from the terminal background (`TRXCTRL_TUI_THEME=light|dark`
overrides it).

### Web interface

![TrxCtrl web interface](docs/screenshot-web.png)

```sh
trxctrl --web                       # web server only, runs until Ctrl+C
trxctrl --tui --web                 # TUI and web together
trxctrl --web-port 8080 --web-all   # this start only: other port, reachable from the network
```

Then open `http://<computer>:8073/`. All browsers see the same state; frequency, band, mode,
VFO, power, audio, rigctld and profile can be operated. As in the GUI, the display is the control:
mouse wheel or a tap on the upper/lower half of a digit changes that digit, "MHz" opens the
frequency input, band and mode are selected by clicking on them; ↑/↓ = default step. The settings (⚙) are the same as in the
GUI (profiles, general, rigctld with model search and connection test, audio, tune, bands) plus
the web interface. If rigctld settings change while rigctld runs, the page offers a restart.

Transmitting and settings need the password from the network, never on this computer itself.
With "Without a password: own network segment may transmit and change settings" (INI
`[Web] TrustLocalNetwork`, `trxctrl config set --web-trust-lan true`) devices in the same subnet,
e.g. the Wi-Fi of a Raspberry Pi, need no login – but only while no password is set. A set
password applies to everyone; changing it ends existing logins.

GUI, TUI and web can also run as separate programs on the same rigctld. While one of them tunes
(TUNE), frequency, band, mode, VFO, power, PTT, tune and rigctld are locked in all others; they
show e.g. "TUNE · Web". Only the frontend that started tuning can stop it.

- Default is **local only** (127.0.0.1). For access from the network:
  `trxctrl config set --web-local-only false --web-password <password>`
  (or in the TUI under Settings → Web interface).
- **Transmitting (PTT, tune) and settings** from the network need a login with this password;
  without a password they are not possible at all. No login is needed on this computer.
- If the connection of a browser that is transmitting breaks (tab closed, Wi-Fi gone),
  TrxCtrl switches back to receive within 4 s.
- `trxctrl config set --web true` always starts the web interface with the TUI.
  Together with the GUI this is not possible yet.
- The connection is not encrypted (HTTP); use the password only in your own network.

```sh
trxctrl run                     # start rigctld (or attach), live view, Ctrl+C ends
trxctrl status                  # single query
trxctrl freq 14.074             # 14074000, 14.074, 7074k, 14.074.000
trxctrl mode usb-data           # USB, LSB, USB-Data, LSB-Data, CW, AM, FM
trxctrl band 20m                # band with its last setting
trxctrl cmdline                 # resulting rigctld command line
trxctrl profile list|show|add|set|use|duplicate|rename|delete
trxctrl -p Dummy run            # use another profile
trxctrl --config ./test.ini …   # use another configuration file
```

Diagnostics: `TRXCTRL_LOG=debug trxctrl run`. The output of `rigctld` goes to
`~/.local/share/TrxCtrl/logs/rigctld-profile-<id>.log`.

## Translations

English and German are built in. To add a language, copy
[`crates/trxctrl-core/locales/en.ftl`](crates/trxctrl-core/locales/en.ftl) to
`~/.config/TrxCtrl/locales/<code>.ftl` (e.g. `fr.ftl`), translate the texts and restart
TrxCtrl – the language appears in the settings. Missing texts fall back to English.
Pull requests with new languages are welcome.

## Project layout

```
crates/trxctrl-core/   core shared by GUI and TUI
  config.rs            Settings.ini with profiles
  bands.rs             band plans and band memory
  serial.rs            serial port discovery (Linux: sysfs + udev links)
  hamlib.rs            locate rigctld, version, model list
  daemon.rs            rigctld process and command line
  rig/                 rigctld protocol, connection, polling task
  station.rs           per-profile station: start/stop, status, commands
  control.rs           frontend-independent control (station, audio, tune, band memory)
  audio/               audio devices, volume, level meters (PulseAudio/PipeWire)
  locales/             language files
crates/trxctrl-gui/    graphical user interface (egui/eframe)
crates/trxctrl-tui/    terminal user interface (ratatui)
crates/trxctrl-web/    web interface (axum, WebSocket; page in assets/)
src/main.rs            entry point: GUI, TUI or command line
```

Screenshots for development: `cargo run --features dev-screenshot` with
`TRXCTRL_SCREENSHOT=out.png` (optionally `TRXCTRL_SCREENSHOT_SETTINGS=rigctld|bands|…`).

## License

TrxCtrl is free software, licensed under the
[GNU General Public License v3.0 or later](LICENSE).

73 de HB9HBO
