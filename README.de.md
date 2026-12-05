# TrxCtrl

Steuerpult für `rigctld` (Hamlib) und die Audiopegel eines Transceivers. [English README](README.md)
Spezifikation: [SPEZIFIKATION.md](SPEZIFIKATION.md)

**Stand: Version 0.4.2, Phasen 1–5 von 6** (ohne Abstimmen mit Audioton) – Kern (Konfiguration
mit Profilen, Geräteerkennung, rigctld-Verwaltung, Rig-Steuerung), grafische Oberfläche (egui),
Terminal-Oberfläche (TUI), Web-Oberfläche, Audiopegel, Tune mit dem internen Tuner,
Deutsch/Englisch, Kommandozeilenbefehle.

![TrxCtrl Hauptfenster](docs/screenshot.png)

## Installation (Debian 13 amd64, Raspberry Pi OS 13 arm64)

Das `.deb`-Paket von der [Release-Seite](https://github.com/HB9HBO/TrxCtrl/releases)
herunterladen und installieren (`_amd64.deb` für PCs, `_arm64.deb` für Raspberry Pi 4/5 mit
aktuellem 64-Bit-Raspberry-Pi-OS):

```sh
sudo apt install ./trxctrl_0.4.2-1_amd64.deb
sudo usermod -aG dialout $USER    # Zugriff auf serielle Ports, danach neu anmelden
```

Ohne Desktop (z. B. Raspberry Pi OS Lite, Server): das Paket `trxctrl-headless_…` nehmen. Es hat
keine grafische Oberfläche und braucht deshalb keine Grafikbibliotheken – TUI, Web-Oberfläche und
Kommandozeile sind dieselben. Die beiden Pakete ersetzen sich gegenseitig.

Schritt für Schritt, mit den nötigen Paketen, selbst kompiliertem Hamlib und der Web-Oberfläche als
systemd-Dienst (`systemctl --user enable --now trxctrl`): [docs/INSTALL.md](docs/INSTALL.md) (Englisch).

`apt` installiert Hamlib (`libhamlib-utils`, enthält `rigctld`) mit. TrxCtrl erscheint dann
im Anwendungsmenü (Kategorie *Amateurfunk*). Paket selbst bauen: `packaging/build-deb.sh` (ohne GUI: `--headless`;
nur das Programm: `cargo build --release --no-default-features`).
Releases baut GitHub Actions (`.github/workflows/release.yml`), sobald ein Tag `v*` hochgeladen wird.

## Voraussetzungen

- Rust (stable, ≥ 1.85)
- Hamlib mit `rigctld` im `PATH` (oder Pfad im Profil setzen)
- Linux: Benutzer in der Gruppe `dialout` für den Zugriff auf serielle Ports

## Bauen und testen

```sh
cargo build --release
cargo test --workspace        # Integrationstests nutzen rigctld -m 1 (Dummy), falls installiert
```

## Ersteinrichtung (Beispiel Yaesu FTDX-10)

```sh
trxctrl ports                                  # serielle Ports mit USB-ID, Seriennummer, Hinweis
trxctrl models yaesu ftdx                      # Hamlib-Modellnummer suchen → 1042
trxctrl profile add FTDX-10 --model 1042 --device ttyUSB2 --baud 38400
trxctrl config set --callsign HB9XYZ --on-exit ask
```

`--device ttyUSB2` wird automatisch durch den stabilen Pfad
(`/dev/serial/by-id/…` bzw. `/dev/serial/by-path/…`) ersetzt.

## GUI starten

```sh
cargo run --release              # ohne Befehl startet die GUI
cargo run --release -- -p Dummy  # mit einem bestimmten Profil
```

Beim ersten Start (keine `Settings.ini`) öffnet sich die Ersteinrichtung.
Frequenz: Mausrad über einer Ziffer ändert genau diese Stelle, Klick = Direkteingabe,
↑/↓ = Standardschritt. Esc schaltet sofort auf Empfang. Ctrl+, öffnet die Einstellungen.

## Terminal-Oberfläche (TUI)

Startet automatisch, wenn keine grafische Anzeige verfügbar ist (z. B. per SSH auf einem
Raspberry Pi), oder mit `trxctrl --tui`. Ohne `Settings.ini` erscheint zuerst die Ersteinrichtung.

![TrxCtrl Terminal-Oberfläche](docs/screenshot-tui.png)

| Taste | Funktion | Taste | Funktion |
|-------|----------|-------|----------|
| Tab | Frequenz / Leistung / Audio-Eingang / -Ausgang wählen | Esc | Tune/PTT sofort beenden |
| ←/→ | Frequenz: Stelle wählen; sonst Wert ändern | ↑/↓ | Frequenz: Stelle ändern; sonst ×10 |
| R | rigctld ein/aus | T | Tune |
| P | PTT | M | Mode-Liste |
| B | Bandliste | F | Frequenz eingeben |
| W | Leistung eingeben | V | VFO umschalten |
| U | gewählten Audiokanal stumm | O | Profil wechseln |
| L | Log vergrößern | S | Einstellungen |
| Q / Ctrl+C | beenden | | |

Diagnosemeldungen der TUI landen in `~/.local/share/TrxCtrl/logs/trxctrl.log`.

Die TUI hat ein eigenes helles und dunkles Farbschema und wählt es nach dem Hintergrund des
Terminals. Klappt die Erkennung nicht: `TRXCTRL_TUI_THEME=light` bzw. `dark`.

## Web-Oberfläche

Bedienung im Browser, z. B. vom Tablet oder Handy im Shack:

![TrxCtrl Web-Oberfläche](docs/screenshot-web.png)

```sh
trxctrl --web                       # nur Webserver, läuft bis Ctrl+C
trxctrl --tui --web                 # TUI und Web gleichzeitig
trxctrl --web-port 8080 --web-all   # nur für diesen Start: anderer Port, aus dem Netzwerk erreichbar
```

Danach `http://<rechner>:8073/` öffnen. Alle Browser sehen denselben Zustand; Frequenz, Band,
Mode, VFO, Leistung, Audio, rigctld und Profil sind bedienbar. Wie in der GUI wird im Display
bedient: Mausrad oder Tippen auf die obere/untere Hälfte einer Ziffer ändert diese Stelle, „MHz“
öffnet die Frequenzeingabe, Band und Mode werden per Klick gewählt; ↑/↓ = Standardschritt. Die Einstellungen (⚙) entsprechen
denen der GUI (Profile, Allgemein, rigctld inkl. Modellsuche und Verbindungstest, Audio, Tune,
Bänder) plus Web-Oberfläche. Werden rigctld-Einstellungen bei laufendem rigctld geändert, bietet
die Seite einen Neustart an.

Senden und Einstellungen sind aus dem Netzwerk nur mit Passwort möglich, vom Rechner selbst immer.
Mit „Ohne Passwort: eigenes Netzwerksegment darf senden und einstellen“ (INI `[Web] TrustLocalNetwork`,
`trxctrl config set --web-trust-lan true`) entfällt die Anmeldung für Geräte im selben Subnetz,
z. B. im WLAN eines Raspberry Pi – aber nur, solange kein Passwort gesetzt ist. Ein gesetztes
Passwort gilt für alle; bei einer Passwortänderung verfallen bestehende Anmeldungen.

GUI, TUI und Web können auch als getrennte Programme am selben rigctld laufen. Während eines davon
abstimmt (TUNE), sind in allen anderen Frequenz, Band, Mode, VFO, Leistung, PTT, Tune und rigctld
gesperrt; angezeigt wird z. B. „TUNE · Web“. Beenden kann das Abstimmen nur, wer es gestartet hat.

- Standard ist **nur lokal** (127.0.0.1). Für den Zugriff aus dem Netzwerk:
  `trxctrl config set --web-local-only false --web-password <passwort>`
  (oder in der TUI unter Einstellungen → Web-Oberfläche).
- **Senden (PTT, Tune) und Einstellungen** sind aus dem Netzwerk nur nach Anmeldung mit diesem
  Passwort möglich; ohne Passwort gar nicht. Vom eigenen Rechner aus ist keine Anmeldung nötig.
- Bricht die Verbindung eines Browsers ab, der gerade sendet (Tab geschlossen, WLAN weg),
  schaltet TrxCtrl nach spätestens 4 s auf Empfang.
- `trxctrl config set --web true` startet die Web-Oberfläche immer mit der TUI.
  Zusammen mit der GUI ist das noch nicht möglich.
- Die Verbindung ist unverschlüsselt (HTTP); das Passwort deshalb nur im eigenen Netz verwenden.

Weitere Sprachen: Datei `<code>.ftl` (Vorlage `crates/trxctrl-core/locales/en.ftl`) nach
`~/.config/TrxCtrl/locales/` legen – sie erscheint dann in der Sprachauswahl.

## Kommandozeile

```sh
trxctrl run                     # rigctld starten (oder an laufenden anhängen), Live-Anzeige, Ctrl+C beendet
trxctrl status                  # einmalige Abfrage
trxctrl freq 14.074             # Frequenz: 14074000, 14.074, 7074k, 14.074.000
trxctrl mode usb-data           # USB, LSB, USB-Data, LSB-Data, CW, AM, FM
trxctrl band 20m                # Band mit letzter Einstellung
trxctrl cmdline                 # resultierende rigctld-Befehlszeile
trxctrl profile list|show|add|set|use|duplicate|rename|delete
trxctrl -p Dummy run            # anderes Profil verwenden
trxctrl --config ./test.ini …   # andere Konfigurationsdatei
```

Diagnose: `TRXCTRL_LOG=debug trxctrl run`. Die Ausgabe von rigctld landet in
`~/.local/share/TrxCtrl/logs/rigctld-profile-<id>.log` (in der GUI: Schaltfläche „Log“).

Bildschirmfoto des Fensters (Entwicklung): `cargo run --features dev-screenshot` mit
`TRXCTRL_SCREENSHOT=bild.png` (optional `TRXCTRL_SCREENSHOT_SETTINGS=rigctld|bands|…`).

## Aufbau

```
crates/trxctrl-core/   Kern, von GUI, TUI und Web gemeinsam genutzt
  config.rs            Settings.ini mit Profilen
  bands.rs             Bandplan und Bandspeicher
  serial.rs            Geräteerkennung serielle Ports (Linux: sysfs + udev-Links)
  hamlib.rs            rigctld finden, Version, Modellliste
  daemon.rs            rigctld-Prozess, Befehlszeile
  rig/                 TCP-Protokoll, Verbindung, Abfrage-Task
  station.rs           Profil-Station: Start/Stop, Status, Befehle
  control.rs           Steuerung unabhängig von der Oberfläche (Station, Audio, Tune, Bandspeicher)
  audio/               Audiogeräte, Lautstärke, Pegelanzeige (PulseAudio/PipeWire)
crates/trxctrl-tui/    Terminal-Oberfläche (ratatui)
crates/trxctrl-web/    Web-Oberfläche (axum, WebSocket; Seite in assets/)
crates/trxctrl-gui/    grafische Oberfläche (egui)
  app.rs               Hauptfenster
  settings.rs          Settings-Dialog, Ersteinrichtung, Profilverwaltung
  widgets.rs           Frequenzanzeige, Messbalken, LED
  theme.rs             Farben und Stil (hier anpassen)
crates/trxctrl-core/locales/   Sprachdateien en/de
src/main.rs            Start: GUI oder Kommandozeilenbefehle
```
