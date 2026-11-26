# TrxCtrl

Steuerpult für `rigctld` (Hamlib) und die Audiopegel eines Transceivers.
Spezifikation: [SPEZIFIKATION.md](SPEZIFIKATION.md)

**Stand: Phase 1** – Kern (Konfiguration mit Profilen, Geräteerkennung, rigctld-Verwaltung,
Rig-Steuerung) und ein Kommandozeilenprogramm zum Testen. GUI folgt in Phase 2.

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

## Bedienung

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
`~/.local/share/TrxCtrl/logs/rigctld-profile-<id>.log`.

## Aufbau

```
crates/trxctrl-core/   Kern, von GUI und TUI gemeinsam genutzt
  config.rs            Settings.ini mit Profilen
  bands.rs             Bandplan und Bandspeicher
  serial.rs            Geräteerkennung serielle Ports (Linux: sysfs + udev-Links)
  hamlib.rs            rigctld finden, Version, Modellliste
  daemon.rs            rigctld-Prozess, Befehlszeile
  rig/                 TCP-Protokoll, Verbindung, Abfrage-Task
  station.rs           Profil-Station: Start/Stop, Status, Befehle
src/main.rs            Kommandozeilenprogramm
```
