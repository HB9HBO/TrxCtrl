# Installing TrxCtrl

This guide covers Debian 13 (amd64) and Raspberry Pi OS based on Debian 13 (arm64, Raspberry Pi 4/5),
with or without desktop, including a self-compiled Hamlib and running the web interface as a
systemd service.

## 1. Choose the package

The packages are on the [releases page](https://github.com/HB9HBO/TrxCtrl/releases).

| Package | For |
|---|---|
| `trxctrl_<version>-1_amd64.deb` | PC with desktop |
| `trxctrl_<version>-1_arm64.deb` | Raspberry Pi 4/5 with desktop |
| `trxctrl-headless_<version>-1_amd64.deb` | PC/server without desktop |
| `trxctrl-headless_<version>-1_arm64.deb` | Raspberry Pi 4/5 without desktop (e.g. Raspberry Pi OS Lite) |

`trxctrl` has the graphical interface (GUI), the terminal interface (TUI), the web interface and
the command line. `trxctrl-headless` is the same without GUI, so it needs no graphics libraries.
The two packages replace each other: installing one removes the other.

## 2. What is needed

| What | Package | Installed |
|---|---|---|
| Basic libraries | `libc6`, `libgcc-s1`, `libpulse0` | automatically (Depends) |
| Graphics libraries (only `trxctrl`) | `libgl1`, `libegl1`, `libxkbcommon0`, `libwayland-client0`, … | automatically (Depends) |
| Hamlib with `rigctld` | `libhamlib-utils` | automatically (Recommends), see section 4 for an own Hamlib |
| Sound server for audio levels and volumes | `pipewire-pulse` (or `pulseaudio`) | automatically (Recommends) |
| Session manager for PipeWire | `wireplumber` | on a desktop already there; without desktop install it yourself |

TrxCtrl does not link against Hamlib: it only starts `rigctld` and talks to it over TCP. Any Hamlib
version with a working `rigctld` is fine.

What the sound server parts do:

- **PipeWire** moves the audio between programs and devices.
- **WirePlumber** finds the sound cards (e.g. the USB codec of the transceiver), connects programs to
  devices and remembers volume and mute. Without it PipeWire sees no devices.
- **pipewire-pulse** is the PulseAudio interface of PipeWire. TrxCtrl (and also fldigi, WSJT-X, …)
  uses it.

Without a sound server TrxCtrl runs normally, only the audio part shows "not connected" and is
retried every few seconds.

## 3. Install with Debian's Hamlib

```sh
sudo apt install ./trxctrl-headless_0.4.3-1_arm64.deb     # or the package chosen above
sudo apt install pipewire-pulse wireplumber               # only without desktop
sudo usermod -aG dialout $USER                            # access to serial ports
sudo reboot                                               # the new group applies after a new login
```

Use `apt` with the path `./…`, not `dpkg -i`: only `apt` installs the dependencies.

If the package is in your home directory, `apt` may print
`Notice: Download is performed unsandboxed as root as file '…' couldn't be accessed by user '_apt'`.
This is harmless: `apt` reads files with the restricted user `_apt`, which cannot read your home
directory, and falls back to root. To avoid the notice, copy the package to `/tmp` first:

```sh
cp trxctrl-headless_0.4.3-1_arm64.deb /tmp/
sudo apt install /tmp/trxctrl-headless_0.4.3-1_arm64.deb
```

## 4. Install with a self-compiled Hamlib

A self-compiled Hamlib is usually in `/usr/local` (`/usr/local/bin/rigctld`,
`/usr/local/lib/libhamlib.so.*`). Debian's `libhamlib-utils` must then **not** be installed as well:

- it is only *recommended* by the TrxCtrl packages, so `--no-install-recommends` leaves it out;
- with both installed, Debian's `/usr/bin/rigctld` may load the library from `/usr/local/lib` and
  fail with `symbol lookup error: … undefined symbol: …`.

```sh
sudo apt install --no-install-recommends ./trxctrl-headless_0.4.3-1_arm64.deb
# --no-install-recommends also leaves out the sound server: install it explicitly
sudo apt install pipewire-pulse wireplumber
sudo usermod -aG dialout $USER
```

Check which `rigctld` is found and that it starts:

```sh
command -v rigctld          # expected: /usr/local/bin/rigctld
rigctld --version           # "error while loading shared libraries": run  sudo ldconfig
apt list --installed 2>/dev/null | grep hamlib
```

If `libhamlib-utils` was installed before, remove it (`sudo apt remove libhamlib-utils`); read the
list of packages apt wants to remove along with it before confirming.

TrxCtrl searches `rigctld` in `PATH`, where `/usr/local/bin` comes before `/usr/bin`, also in a
systemd user service. To set the path explicitly for a profile:

```sh
trxctrl -p FTDX-10 profile set --rigctld /usr/local/bin/rigctld
```

## 5. First setup

Without desktop, connect via SSH and start the terminal interface. On the first start (no
`~/.config/TrxCtrl/Settings.ini`) it shows the first setup:

```sh
trxctrl                      # without display the TUI starts; also: trxctrl --tui
```

Or on the command line (example Yaesu FTDX-10):

```sh
trxctrl ports                                    # serial ports with USB details
trxctrl models yaesu ftdx                        # find the Hamlib model number → 1042
trxctrl profile add FTDX-10 --model 1042 --device ttyUSB2 --baud 38400
trxctrl config set --callsign HB9XYZ
```

For the web interface from other devices (default: only from the computer itself):

```sh
trxctrl config set --web-local-only false --web-password <password>
# or, without password, trust devices in the own network segment (e.g. the Pi's WLAN):
trxctrl config set --web-local-only false --web-trust-lan true
```

Then test it once by hand: `trxctrl --web` and open `http://<pi-address>:8073/`; Ctrl+C ends it.

## 6. Web interface as systemd service

The packages contain a systemd **user** service, `/usr/lib/systemd/user/trxctrl.service`. It runs
`trxctrl --web` as your user. It is not enabled after installation.

```sh
sudo loginctl enable-linger $USER      # user services (PipeWire, TrxCtrl) start at boot, without login
systemctl --user daemon-reload
systemctl --user enable --now trxctrl
systemctl --user status trxctrl
journalctl --user -u trxctrl -f        # messages; more detail: see "Good to know"
```

Stop, start, disable:

```sh
systemctl --user stop trxctrl
systemctl --user start trxctrl
systemctl --user disable --now trxctrl
```

Why a user service and not a system service with `User=`: PipeWire runs as a user service of
your user and has its socket in `/run/user/<uid>/`. A user service gets `XDG_RUNTIME_DIR` set and
finds it. A system service runs outside your user session and does not find the sound server
without extra settings.

### Good to know

- **Only the web interface runs in the service.** The TUI needs a terminal; start it via SSH in
  addition when needed (`trxctrl --tui`). Both work on the same rigctld; while one of them tunes,
  the other is locked (TUNE · Web / TUNE · TUI).
- **Settings first.** Without `~/.config/TrxCtrl/Settings.ini` the service ends with an error and
  is restarted every 10 s. Do the first setup (section 5) before enabling it.
- **Serial port group.** After `usermod -aG dialout` reboot (or at least log out completely and
  run `sudo systemctl restart user@$(id -u)`), so the systemd user manager also has the new group.
- **rigctld on stop.** `systemctl --user stop trxctrl` also ends a rigctld that TrxCtrl started,
  whatever the setting "on exit" says: systemd ends all processes of the service. To keep rigctld
  running (e.g. for Pat or WSJT-X) and let the setting decide instead:

  ```sh
  systemctl --user edit trxctrl
  ```
  ```ini
  [Service]
  KillMode=process
  ```
  With `KillMode=process`, TrxCtrl stops its rigctld on exit only with
  `trxctrl config set --on-exit stop`; "ask" and "keep" leave it running.
- **Start order.** If PipeWire is not ready yet when TrxCtrl starts, the audio part simply
  connects a little later.
- **More messages.** `systemctl --user edit trxctrl` and add
  `Environment=TRXCTRL_LOG=debug` under `[Service]`. The output of rigctld itself is in
  `~/.local/share/TrxCtrl/logs/rigctld-profile-<id>.log`.
- **Other port or address for the service only.** Override `ExecStart` with
  `systemctl --user edit trxctrl`:
  ```ini
  [Service]
  ExecStart=
  ExecStart=/usr/bin/trxctrl --web --web-port 8080 --web-all
  ```
  The empty `ExecStart=` is needed to replace the line instead of adding one.
- **Profile.** The service uses the last active profile; another one with
  `ExecStart=/usr/bin/trxctrl -p <name> --web` as above.
- **No encryption.** The web interface uses plain HTTP; use the password only in your own network.

## 7. Update and remove

```sh
sudo apt install ./trxctrl-headless_<new version>-1_arm64.deb   # settings are kept
systemctl --user restart trxctrl                                 # if the service is used

systemctl --user disable --now trxctrl
sudo apt remove trxctrl-headless          # settings stay in ~/.config/TrxCtrl
```
