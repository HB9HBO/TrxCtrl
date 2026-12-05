# TrxCtrl – Spezifikation

Version 0.6 · Stand 2026-11-28 · Status: Entwurf

Änderungen 0.2: Geräteprofile (Kap. 4.3, 5.0), Bandtasten mit letzter Einstellung und Konfiguration (H-3, Kap. 5.5, Kap. 8.2), Audiopegel max. 100 %.
Änderungen 0.3: Eindeutige Geräteerkennung für serielle Ports und Audiogeräte (Kap. 5.6), Bandspeicher nur VFO A, parallele Profile offen gelassen.
Änderungen 0.6: Phase 4 als erledigt markiert (mit Phase 2/3 umgesetzt). TUI umgesetzt; Tastenbelegung siehe README. Web-Oberfläche weitgehend umgesetzt (Kap. 12, Stand in Kap. 15); Einstellungen im Abschnitt `[Web]` der Settings.ini.
Änderungen 0.5: Web-Oberfläche für Phase 5 (Kap. 12); Kapitel ab 12 neu nummeriert.
Änderungen 0.4: Phase 1 umgesetzt; FTDX-10 = Hamlib-Modell 1042; G-2 präzisiert (by-id nur bei eindeutigem Gerät); serielle Parameter optional (Hamlib-Standard des Modells).

---

## 1. Zweck und Umfang

TrxCtrl ist ein schlankes Steuerpult für einen Amateurfunk-Transceiver, primär für den Digimode-Betrieb (FT8, JS8, RTTY …) neben Programmen wie WSJT-X oder fldigi.

TrxCtrl …
- startet und überwacht einen lokal installierten `rigctld` (Hamlib),
- zeigt Frequenz, Mode und Messwerte (ALC, Power, SWR, S-Meter) an,
- stellt Sendeleistung, Frequenz und Mode ein,
- regelt Ein- und Ausgangspegel des Audiogeräts (wie `pavucontrol`),
- bietet eine sichere Tune-Funktion,
- läuft mit grafischer Oberfläche (GUI) oder im Terminal (TUI).

**Nicht im Umfang (vorerst):** Audio-Routing/-Durchleitung, Logbuch, Dekodierung von Digimodes, Fernsteuerung über Netzwerk (außer der rigctld-TCP-Schnittstelle selbst).

### 1.1 Referenz-Testgerät

| Eigenschaft | Wert |
|---|---|
| Transceiver | Yaesu FTDX-10 |
| USB-Seriell | Silicon Labs CP2105 Dual UART (USB-ID `10c4:ea70`), zwei Ports |
| CAT | Port „Enhanced“ = Interface `if00`, z. B. `/dev/serial/by-id/usb-Silicon_Labs_CP2105_Dual_USB_to_UART_Bridge_Controller_<Seriennr>-if00-port0` |
| PTT | über CAT (alternativ RTS/DTR am Port „Standard“ = Interface `if01`) |
| Audio | eingebauter USB-Codec TI PCM2903C (USB-ID `08bb:29c3`), PipeWire-Name `alsa_output/alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.*` |
| Hamlib-Modell | 1042 (`RIG_MODEL_FTDX10`, Hamlib 5.0) |

---

## 2. Plattformen und Technik

| ID | Anforderung |
|---|---|
| P-1 | Zielplattformen: Linux, macOS, Windows. Entwicklung und erste Tests unter Linux. |
| P-2 | Portabilität von Anfang an: plattformspezifischer Code nur hinter Traits in klar abgegrenzten Modulen (`#[cfg(target_os = …)]`). |
| P-3 | Programmiersprache: Rust (stable). |
| P-4 | Hamlib wird **nicht** gelinkt; Kommunikation ausschließlich über den `rigctld`-Prozess und dessen TCP-Protokoll. |

### 2.1 Architektur (Cargo-Workspace)

```
trxctrl/
├── crates/
│   ├── trxctrl-core   # Config, i18n, rigctld-Prozess, Rig-Client, Audio-Trait, Tune-Logik
│   ├── trxctrl-gui    # Oberfläche mit egui/eframe
│   └── trxctrl-tui    # Oberfläche mit ratatui + crossterm
└── src/main.rs        # Einstieg: wählt GUI oder TUI
```

Beide Oberflächen sind nur Frontends auf denselben Kern. Der Kern stellt einen gemeinsamen Zustand (`RigState`, `AudioState`, `DaemonStatus`) und Befehle (`Command`) bereit; Frontends senden Befehle und rendern den Zustand.

### 2.2 Vorgeschlagene Crates

| Zweck | Crate |
|---|---|
| GUI | `eframe` / `egui` |
| TUI | `ratatui`, `crossterm` |
| Async / Polling | `tokio` |
| Konfiguration | `rust-ini`, `directories` |
| Mehrsprachigkeit | `fluent` (oder `rust-i18n`) |
| Serielle Ports auflisten | `serialport` |
| Audio Linux | `libpulse-binding` (funktioniert mit PulseAudio und PipeWire-Pulse) |
| Audio macOS / Windows | `cpal` (Ton) + `coreaudio-sys` bzw. `windows` (Lautstärke) |
| Logging | `tracing` |

---

## 3. Programmstart und Betriebsarten

| ID | Anforderung |
|---|---|
| S-1 | Ist keine Konfigurationsdatei vorhanden, öffnet sich beim Start der Settings-Dialog zur Ersteinrichtung. Erst nach „Speichern“ erscheint das Hauptfenster. |
| S-2 | GUI ist Standard. Die TUI startet automatisch, wenn keine Anzeige verfügbar ist (Linux: weder `DISPLAY` noch `WAYLAND_DISPLAY` gesetzt). Ohne Feature `gui` gebaut (Paket `trxctrl-headless`, ohne Grafikbibliotheken) startet immer die TUI; `--gui` meldet einen Fehler. |
| S-3 | Kommandozeilen-Optionen: `--tui` (TUI erzwingen), `--gui` (GUI erzwingen), `--config <Pfad>` (alternative Konfigurationsdatei). |
| S-4 | Ersteinrichtung in der TUI: geführter Dialog mit den Pflichtfeldern (rigctld-Pfad, Modell, Port, Baudrate, Audiogerät, Rufzeichen, Sprache). |
| S-5 | Optional (Setting): rigctld beim Programmstart automatisch starten. |

---

## 4. Konfiguration

### 4.1 Speicherort

| OS | Pfad |
|---|---|
| Linux | `~/.config/TrxCtrl/Settings.ini` |
| macOS | `~/Library/Application Support/TrxCtrl/Settings.ini` |
| Windows | `%APPDATA%\TrxCtrl\Settings.ini` |

Ermittlung über das Crate `directories`. Fehlende Werte werden mit Standardwerten ergänzt; unbekannte Schlüssel bleiben beim Speichern erhalten.

### 4.2 Aufbau (Beispiel)

Globale Einstellungen stehen in `[General]` und `[Ui]`. Alles Gerätespezifische gehört zu einem Profil (siehe 4.3). Profile werden über eine stabile ID adressiert (`Profile.<ID>.…`), der angezeigte Name ist frei änderbar.

```ini
[General]
Callsign = HB9XYZ
Language = en              ; en | de (weitere später)
OnExit   = ask             ; stop | keep | ask
ActiveProfile = 1          ; ID des zuletzt aktiven Profils

[Profile.1]
Name = FTDX-10
AutostartRigctld = false

[Profile.1.Rigctld]
Path          = /usr/bin/rigctld
Model         = 1042        ; Hamlib-Modellnummer (1 = Dummy, 1042 = FTDX-10)
RigDevice     = /dev/serial/by-id/usb-Silicon_Labs_CP2105_Dual_USB_to_UART_Bridge_Controller_00F40D33-if00-port0
BaudRate      = 38400
DataBits      = 8
StopBits      = 1
Parity        = none        ; none | even | odd
Handshake     = none        ; none | hardware | software
PttType       = RIG         ; RIG (CAT) | DTR | RTS | NONE
PttDevice     =             ; leer = gleiches Gerät wie RigDevice
ListenAddress = 127.0.0.1
Port          = 4532
PollIntervalMs = 250
ExtraConf     =             ; zusätzliche -C key=value,… Parameter
ExtraArgs     =             ; freie Zusatzargumente
Verbosity     = 1           ; 0–5, Anzahl -v

[Profile.1.Audio]
InputDevice  =              ; Gerät für Aufnahme (RX-Audio vom TRX)
OutputDevice =              ; Gerät für Wiedergabe (TX-Audio zum TRX)
Step         = 1            ; Feinschritt in % für Pfeiltasten/Buttons

[Profile.1.Tune]
Method      = tone          ; tone | tuner
Power       = 10            ; Watt während Tune
Timeout     = 10            ; Sekunden, danach automatisch Abbruch
ToneFreq    = 1500          ; Hz
ToneLevel   = 50            ; % der Tonamplitude
SwrAbort    = 3.0           ; Abbruch, wenn SWR darüber (0 = aus)
RestorePower = true         ; vorherige Leistung nach Tune wiederherstellen

[Profile.1.Bands]
; Ein Eintrag pro Band:
; Enabled | Untergrenze | Obergrenze | Startfrequenz | Startmode | letzte Frequenz | letzter Mode
160m = true | 1810000  | 2000000  | 1840000  | PKTUSB | 1840000  | PKTUSB
80m  = true | 3500000  | 3800000  | 3573000  | PKTUSB |          |
40m  = true | 7000000  | 7200000  | 7074000  | PKTUSB | 7074000  | PKTUSB
20m  = true | 14000000 | 14350000 | 14074000 | PKTUSB | 14076500 | PKTUSB
; … 60m, 30m, 17m, 15m, 12m, 10m, 6m analog

[Ui]
FreqStepDefault = 100       ; Hz, Schritt für ↑/↓
Scale           = 1.25      ; Skalierung der Oberfläche (0.5–3.0)
Theme           = dark      ; dark | light | system
DisplayColor    = blue      ; blue | amber | green | red
WindowGeometry  =           ; zuletzt verwendete Fenstergröße/-position
```

Die Startwerte der Bänder entsprechen den Bandgrenzen nach IARU Region 1 und den üblichen FT8-Frequenzen. Alle Werte sind in den Settings änderbar (Kap. 5.5).

### 4.3 Geräteprofile

| ID | Anforderung |
|---|---|
| PR-1 | Beliebig viele Profile. Ein Profil umfasst: Name, Autostart, rigctld-Parameter, Audiogeräte, Tune-Parameter, Bänder inkl. letzter Einstellungen. |
| PR-2 | Global (für alle Profile gleich): Rufzeichen, Sprache, Verhalten beim Beenden, Oberflächen-Einstellungen. |
| PR-3 | Bei der Ersteinrichtung wird das erste Profil angelegt. |
| PR-4 | Beim Start wird das zuletzt aktive Profil geladen. Kommandozeile: `--profile <Name>` wählt ein Profil direkt. |
| PR-5 | Profilwechsel im Hauptfenster (Auswahlliste). Läuft rigctld des bisherigen Profils, wird gefragt, ob er gestoppt und rigctld des neuen Profils gestartet werden soll. |
| PR-6 | Verschiedene Profile dürfen nicht denselben TCP-Port verwenden, wenn sie gleichzeitig laufen könnten; beim Speichern erscheint eine Warnung bei doppeltem Port. |

---

## 5. Settings-Dialog

Der Dialog hat Reiter. Änderungen werden erst mit „Speichern“ übernommen; „Abbrechen“ verwirft sie. Ändern sich rigctld-Parameter bei laufendem rigctld, wird ein Neustart angeboten.

### 5.0 Profilauswahl im Dialog

Oberhalb der Reiter steht eine Profil-Auswahlliste mit den Buttons **Neu**, **Duplizieren**, **Umbenennen**, **Löschen**. Die Reiter „rigctld“, „Audio“, „Tune“ und „Bänder“ zeigen die Werte des gewählten Profils; „Allgemein“ gilt für alle Profile. Das letzte verbleibende Profil kann nicht gelöscht werden; Löschen erfordert eine Bestätigung.

### 5.1 Reiter „Allgemein“

| ID | Feld | Hinweise |
|---|---|---|
| C-1 | Rufzeichen | Großbuchstaben, Prüfung auf gültige Zeichen |
| C-2 | Sprache | Englisch (Standard), Deutsch; erweiterbar über Sprachdateien |
| C-3 | Beim Beenden | rigctld beenden / weiterlaufen lassen / nachfragen |
| C-4 | rigctld automatisch starten | Ja/Nein, pro Profil |
| C-5 | Skalierung | 50–300 % für die ganze Oberfläche; zusätzlich Ctrl + / Ctrl − / Ctrl 0 im Hauptfenster. Der Wert wird gespeichert, die Fenstergröße beim Start passt sich an. |
| C-6 | Erscheinungsbild | Dunkel (Standard) / Hell / Wie System. Das Frequenzdisplay bleibt in allen Varianten dunkel. |
| C-7 | Display-Farbe | Blau-Weiß (Standard), Bernstein, Grün (VFD), Rot (LED). Signalfarben (Messbalken, OOB, TX) bleiben unverändert. Änderungen im Dialog werden sofort als Vorschau angezeigt; Abbrechen stellt zurück. |

### 5.2 Reiter „rigctld“

| ID | Feld | Hinweise |
|---|---|---|
| R-1 | Pfad zu rigctld | Dateiauswahl; automatische Suche im `PATH`; Anzeige der Hamlib-Version (`rigctld --version`) |
| R-2 | Transceiver-Modell | Liste aus `rigctld -l`, durchsuchbar nach Hersteller/Modell |
| R-3 | Serieller Port | Auflistung mit eindeutiger Geräteerkennung nach Kap. 5.6; manuelle Eingabe möglich |
| R-4 | Baudrate, Datenbits, Stoppbits, Parität, Handshake | Auswahllisten |
| R-5 | PTT-Typ und PTT-Port | RIG/CAT, DTR, RTS, keine |
| R-6 | Adresse und TCP-Port | Standard 127.0.0.1:4532. rigctld wird damit gestartet (`-T`/`-t`); TrxCtrl und andere Programme verbinden sich dorthin. Checkbox „nur lokal“ rechts vom Port, Standard ein: ein = 127.0.0.1, aus = 0.0.0.0 (aus dem Netzwerk erreichbar, ab dem nächsten Start von rigctld). TrxCtrl selbst verbindet sich bei 0.0.0.0 über 127.0.0.1. |
| R-7 | Abfrageintervall | ms |
| R-8 | Zusätzliche Parameter | `-C`-Konfiguration und freie Argumente |
| R-9 | Verbosität | für Log-Ausgabe |
| R-10 | Verbindung testen | startet rigctld kurz, liest Frequenz, zeigt Ergebnis |
| R-11 | Vorschau der Befehlszeile | zeigt den resultierenden `rigctld …`-Aufruf |

### 5.3 Reiter „Audio“

| ID | Feld | Hinweise |
|---|---|---|
| A-1 | Eingangsgerät | Auflistung aller Aufnahmegeräte (Linux: PulseAudio-Sources ohne Monitor-Quellen), Geräteerkennung nach Kap. 5.6 |
| A-2 | Ausgangsgerät | Auflistung aller Wiedergabegeräte (Linux: PulseAudio-Sinks), Geräteerkennung nach Kap. 5.6 |
| A-3 | Feinschritt | Schrittweite der −/+-Tasten und des Mausrads in % |
| A-4 | Geräte des Transceivers wählen | Schaltfläche wählt Ein- und Ausgangsgerät am selben USB-Hub wie der CAT-Port (G-9); diese Geräte sind in der Liste hervorgehoben. |

### 5.4 Reiter „Tune“

| ID | Feld | Hinweise |
|---|---|---|
| T-1 | Methode | Interner Antennentuner des Geräts (Standard; Hamlib `G TUNE`) oder Audioton (folgt in Phase 3) |
| T-2 | Tune-Leistung | Watt |
| T-3 | Timeout | Sekunden (Pflicht, > 0, max. 60) |
| T-4 | Tonfrequenz und Tonpegel | nur bei Methode „Audioton“ |
| T-5 | SWR-Abbruchschwelle | 0 = deaktiviert |
| T-6 | Leistung wiederherstellen | Ja/Nein |
| T-7 | Ablauf Tuner | TUNE-Knopf: Leistung auf Tune-Leistung setzen (falls > 0), Tuner starten. Fertig, wenn das Gerät wieder auf Empfang ist (oder nach 3 s ohne Sendemeldung). Nach Timeout wird Senden gestoppt. Erneuter Klick oder Esc bricht ab. Danach Leistung wiederherstellen. |

### 5.5 Reiter „Bänder“

Tabelle mit einer Zeile pro Band:

| ID | Spalte / Funktion | Hinweise |
|---|---|---|
| B-1 | Aktiv | Nur aktive Bänder erscheinen in der Bandauswahl im Hauptfenster. |
| B-2 | Bezeichnung | z. B. „20m“; frei änderbar (Beschriftung der Taste). |
| B-3 | Untergrenze / Obergrenze | in Hz bzw. formatiert als kHz/MHz; Prüfung: Untergrenze < Obergrenze, keine Überlappung mit anderen Bändern. |
| B-4 | Startfrequenz / Startmode | wird verwendet, solange es keine letzte Einstellung gibt; muss innerhalb der Bandgrenzen liegen. |
| B-5 | Letzte Einstellung | Anzeige der gespeicherten Frequenz und des Modes; Button „Zurücksetzen“ löscht sie (nächster Bandwechsel nutzt wieder den Startwert). |
| B-6 | Hinzufügen / Entfernen | eigene Bänder (z. B. 2m, 70cm bei passendem Gerät) können ergänzt werden. |
| B-7 | Standardwerte | Button „Alle auf Standard zurücksetzen“ (IARU Region 1). |
| B-8 | Reihenfolge | Bänder werden nach Frequenz sortiert angezeigt. |

### 5.6 Eindeutige Geräteerkennung

Namen wie `/dev/ttyUSB0` oder „USB Audio CODEC“ sagen nicht, welches Gerät dahinter steckt, und die Nummerierung kann sich nach einem Neustart oder Umstecken ändern. Beispiel am Testsystem: der FTDX-10 liegt auf `ttyUSB2`/`ttyUSB3`, ein weiterer Prolific-Adapter auf `ttyUSB1`.

**Serielle Ports**

| ID | Anforderung |
|---|---|
| G-1 | Jeder Port wird in der Auswahl mit folgenden Angaben angezeigt (soweit vorhanden): Gerätepfad, Hersteller, Produkt, USB-ID (VID:PID), Seriennummer, Interface-Nummer. Beispiel: `ttyUSB2 – Silicon Labs CP2105 Dual UART · 10c4:ea70 · SN 00F40D33 · Interface 0` |
| G-2 | Linux: Gespeichert wird ein stabiler Pfad statt `/dev/ttyUSBn`: `/dev/serial/by-id/…`, wenn das Gerät eindeutig ist (Seriennummer vorhanden oder kein baugleiches Gerät angeschlossen); sonst `/dev/serial/by-path/…` (an die USB-Buchse gebunden). Grund: Bei zwei baugleichen Adaptern ohne Seriennummer legt udev nur einen by-id-Link an (am Testsystem: zwei Prolific-Adapter). Der Kurzname (`ttyUSB2`) wird zusätzlich angezeigt. |
| G-3 | macOS: Es werden die `/dev/cu.*`-Geräte verwendet (nicht `/dev/tty.*`). Windows: `COMn` mit USB-Angaben aus der Geräteverwaltung. |
| G-4 | Bekannte Adapter erhalten einen Hinweis, z. B. CP2105 Interface 0 → „Yaesu Enhanced (CAT)“, Interface 1 → „Yaesu Standard (PTT/Keying)“. Die Hinweistabelle ist erweiterbar. |
| G-5 | Button „Aktualisieren“ liest die Liste neu (z. B. nach dem Einschalten des Funkgeräts). |
| G-6 | Ist das gespeicherte Gerät nicht vorhanden, wird es in der Liste als „nicht verbunden“ markiert statt stillschweigend ersetzt. |

**Audiogeräte**

| ID | Anforderung |
|---|---|
| G-7 | Anzeige mit Beschreibung, internem Namen (Linux: Sink-/Source-Name), USB-ID und USB-Anschlusspfad. Beispiel: `USB AUDIO CODEC – TI PCM2903C · 08bb:29c3 · USB 3-1.4` |
| G-8 | Gespeichert wird der interne Name; bei identischen Codecs (z. B. zwei Yaesu-Geräte mit demselben Codec) zusätzlich der USB-Anschlusspfad zur Unterscheidung. |
| G-9 | Komfortfunktion: Nach Auswahl des seriellen Ports schlägt TrxCtrl das Audiogerät vor, das am selben USB-Hub hängt (Funkgeräte wie der FTDX-10 enthalten einen internen Hub für Seriell- und Audiochip). |

---

## 6. rigctld-Verwaltung

| ID | Anforderung |
|---|---|
| D-1 | On/Off-Button startet bzw. stoppt rigctld als Kindprozess mit den Parametern aus der Konfiguration. |
| D-2 | Vor dem Start wird geprüft, ob am konfigurierten Port bereits ein rigctld antwortet. Wenn ja: verbinden statt neu starten (Status „extern“, wird beim Beenden nie gestoppt). |
| D-3 | stdout/stderr von rigctld werden erfasst und in einem Log-Fenster (GUI) bzw. Log-Bereich (TUI) angezeigt. |
| D-4 | Beendet sich rigctld unerwartet, wechselt der Status auf „Fehler“; der letzte Logauszug wird angezeigt. |
| D-5 | Stoppen: zuerst sauber beenden, nach Zeitüberschreitung Prozess hart beenden. |
| D-6 | Verhalten beim Beenden von TrxCtrl gemäß `OnExit`: stoppen / weiterlaufen lassen / nachfragen. |
| D-7 | Läuft rigctld weiter, wird er vom Elternprozess abgekoppelt, damit er TrxCtrl überlebt. |

### 6.1 Statusanzeige

| Farbe | Bedeutung |
|---|---|
| Grün | rigctld läuft, Verbindung zum Transceiver aktiv |
| Gelb | arbeitet: startet, verbindet, stoppt, oder einzelne Abfragen verzögert |
| Rot | Fehler: Start fehlgeschlagen, Prozess beendet, keine Antwort vom Gerät |
| Grau | gestoppt |

---

## 7. Rig-Kommunikation

| ID | Anforderung |
|---|---|
| K-1 | TCP-Verbindung zu rigctld, erweitertes Antwortformat (`+`-Befehle) für eindeutige Fehlererkennung (`RPRT n`). |
| K-2 | Zyklische Abfrage im Empfang: Frequenz (`f`), Mode (`m`), PTT (`t`), S-Meter (`l STRENGTH`), eingestellte Leistung (`l RFPOWER`). |
| K-3 | Während des Sendens zusätzlich und schneller: `l ALC`, `l SWR`, `l RFPOWER_METER_WATTS` (falls vorhanden, sonst `RFPOWER_METER`). |
| K-4 | Fähigkeiten des Geräts werden nach dem Verbinden ermittelt (`\dump_caps`, `l ?`, `L ?`). Nicht unterstützte Anzeigen und Regler werden ausgegraut. |
| K-5 | Befehle aus der Oberfläche haben Vorrang vor zyklischen Abfragen (Befehlswarteschlange mit Priorität). |
| K-6 | Automatischer Wiederverbindungsversuch bei Verbindungsabbruch. |

---

## 8. Hauptfenster

Gestaltung angelehnt an die Frontplatte eines Funkgeräts: dunkler Hintergrund, große Frequenzanzeige, Balkenanzeigen.

| ID | Element | Verhalten |
|---|---|---|
| H-1 | **Frequenzanzeige** | Große Ziffern im Stil einer Siebensegment-Anzeige mit schwach sichtbaren, unbeleuchteten Segmenten (z. B. `14.074.000`). Liegt die Frequenz außerhalb aller Bänder des Profils (Bandgrenzen aus den Band-Einstellungen), werden die Ziffern leicht abgedunkelt und die Bandanzeige zeigt ein oranges „OOB“. Mausrad über einer Ziffer ändert genau diese Stelle (wie die Abstimmung am Gerät). Klick öffnet die direkte Eingabe per Tastatur. |
| H-2 | **Mode und Band** | Anzeige im Display rechts von „MHz“: Band und Mode untereinander, gleiche Schriftgröße, linksbündig. Klick auf die Anzeige öffnet eine Auswahlliste. Mode: USB, LSB, USB-Data (`PKTUSB`), LSB-Data (`PKTLSB`), darunter CW, AM, FM, RTTY. Band: Namen aller aktiven Bänder (letzte Einstellung als Tooltip); während Senden gesperrt. |
| H-3 | **Bandauswahl** | Auswahlliste an der Bandanzeige (H-2), ein Eintrag pro aktivem Band (Kap. 5.5). Ein Klick stellt die letzte Einstellung des Bandes (Frequenz und Mode) wieder her, ohne letzte Einstellung die Startwerte. Die Taste des aktuellen Bandes ist hervorgehoben. Details in Kap. 8.2. |
| H-3a | **Profilauswahl** | Auswahlliste des aktiven Profils, Verhalten nach PR-5. |
| H-4 | **VFO A/B** | Anzeige des aktiven VFO links im Display, so wie das Gerät ihn meldet (z. B. VFO-A, Main); Klick schaltet auf den anderen VFO um. Während Senden gesperrt. |
| H-5 | **Messanzeigen** | Balken für S-Meter (RX), Power, ALC, SWR (TX) mit Zahlenwert. SWR farblich (grün < 1.5, gelb < 2.5, rot darüber). |
| H-6 | **Sendeleistung** | Regler und Zahleneingabe in Watt (FTDX-10: 5–100 W). |
| H-7 | **Audio-Pegel Eingang** | Schieberegler 0–100 % (wie pavucontrol, Maximum 100 %) plus Buttons ◀ ▶ für Feinschritte, Stumm-Taste, Prozentanzeige. Optional Pegelanzeige des Eingangssignals. Ist der Pegel extern über 100 % gesetzt, wird der tatsächliche Wert angezeigt; jede Bedienung in TrxCtrl begrenzt ihn wieder auf 100 %. |
| H-8 | **Audio-Pegel Ausgang** | wie H-7 für das Ausgangsgerät. |
| H-9 | **Tune-Button** | Startet/stoppt Tune (siehe Kap. 10). Leuchtet rot während Tune, zeigt Restzeit. |
| H-10 | **PTT-Button** | Senden ein/aus (Halten oder Umschalten). |
| H-11 | **rigctld On/Off** | mit Statusanzeige nach 6.1. |
| H-12 | **Statuszeile** | Rufzeichen, Gerätemodell, Verbindungsstatus, letzte Fehlermeldung. |
| H-13 | **Menü** | Settings, Log-Fenster, Info, Beenden. |

### 8.1 Tastenkürzel (GUI)

| Taste | Funktion |
|---|---|
| ↑ / ↓ | Frequenz um Standardschritt |
| T | Tune starten/stoppen |
| Esc | Tune/PTT sofort abbrechen |
| Strg+, | Settings |

### 8.2 Bandwechsel und letzte Einstellung

| ID | Anforderung |
|---|---|
| BW-1 | Das aktuelle Band wird aus der Frequenz des Geräts und den Bandgrenzen des Profils bestimmt – unabhängig davon, ob am Gerät, über das Mausrad oder durch ein anderes Programm (z. B. WSJT-X) abgestimmt wurde. |
| BW-2 | Frequenz und Mode von VFO A werden laufend als „letzte Einstellung“ des aktuellen Bandes gemerkt (VFO B wird nicht gespeichert). Liegt die Frequenz außerhalb aller Bänder, wird nichts gemerkt und keine Bandtaste hervorgehoben. |
| BW-3 | Bandwechsel per Taste: zuerst Frequenz und Mode des verlassenen Bandes sichern, dann Frequenz und Mode des Zielbandes setzen. |
| BW-4 | Gespeichert wird in der Konfigurationsdatei: verzögert (z. B. 5 s nach der letzten Änderung) und beim Beenden, damit die Datei nicht bei jedem Mausrad-Schritt geschrieben wird. |
| BW-5 | Während Senden (PTT oder Tune) sind die Bandauswahl gesperrt. |
| BW-6 | Einstellungen: Bandname ist fest (nur beim Hinzufügen eingeben); alle Felder einer Spalte gleich breit (Tabelle). „Alle auf Standard zurücksetzen“ mit Auswahl IARU Region 1/2/3. |

---

## 9. Audio-Steuerung

| ID | Anforderung |
|---|---|
| AU-1 | Gemeinsamer Trait `AudioBackend` im Kern: Geräte auflisten, Lautstärke lesen/setzen, stumm schalten, Änderungen von außen beobachten, Testton ausgeben. |
| AU-2 | Linux: Implementierung über die PulseAudio-API (`libpulse-binding`); funktioniert unter PulseAudio und PipeWire. Lautstärke wirkt wie in pavucontrol auf Sink bzw. Source. |
| AU-3 | Wird die Lautstärke extern geändert (z. B. in pavucontrol), aktualisiert sich der Regler in TrxCtrl. |
| AU-4 | macOS: CoreAudio; Windows: WASAPI `IAudioEndpointVolume`. (Später) |
| AU-5 | Geräte werden über eine stabile Kennung gespeichert (Linux: Sink-/Source-Name, nicht Index). Ist das gespeicherte Gerät nicht vorhanden, erscheint eine Warnung. |
| AU-6 | Pegel werden in TrxCtrl auf 0–100 % begrenzt (keine Verstärkung über 100 % wie in pavucontrol möglich). |
| AU-7 | Pegelanzeige je Richtung (Spitzenwert, −60…0 dB, grün/gelb ab −12 dB/rot ab −3 dB): Eingang = Signal vom Funkgerät, Ausgang = Monitor des Wiedergabegeräts (was zum Funkgerät geht, nach der Lautstärke). Wie pavucontrol per Server-Spitzenwerterkennung, 40 Werte/s; Anzeige mit ca. 40 Bildern/s, Abfall ca. 60 dB in 0,6 s. |
| AU-8 | Bedienung im Hauptfenster: −/+ (Feinschritt A-3), Schieberegler, Mausrad, Prozentanzeige, Stumm-Taste. |
| AU-9 | Verbindung zum Soundserver geht verloren → Fehlermeldung im Audio-Bereich, automatischer Neuverbindungsversuch. |

---

## 10. Tune-Funktion

Ablauf bei Methode **Audioton**:
1. Aktuelle Sendeleistung merken.
2. Leistung auf Tune-Leistung setzen.
3. Sinuston (Tonfrequenz, Tonpegel) auf dem Ausgangsgerät starten.
4. PTT ein.
5. Überwachen: Timeout, SWR-Schwelle, Abbruch durch Benutzer.
6. Bei Ende oder Abbruch: PTT aus → Ton stoppen → Leistung wiederherstellen.

Ablauf bei Methode **Tuner**: Leistung setzen → interner Tuner (`U TUNER 1`) → Abschluss abwarten bzw. Timeout → Leistung wiederherstellen.

| ID | Anforderung |
|---|---|
| TU-1 | Tune ist nur bei Status „Grün“ möglich. |
| TU-2 | Der Timeout kann nicht deaktiviert werden. |
| TU-3 | Bei jedem Fehler während Tune wird zuerst PTT ausgeschaltet. |
| TU-4 | Beim Beenden des Programms oder Absturz der Oberfläche wird ein laufendes Tune abgebrochen (PTT aus). |
| TU-5 | Tune-Sperre: Während GUI, TUI oder Web abstimmt – auch als getrenntes Programm am selben rigctld –, sind in allen anderen Oberflächen Frequenz, Band, Mode, VFO, Leistung, PTT, Tune, rigctld und Profilwechsel gesperrt, mit Hinweis „TUNE · <Oberfläche>“. Nur die abstimmende Oberfläche kann Tune beenden. Umsetzung: Dateisperre (flock) pro rigctld-Adresse/Port im Laufzeitverzeichnis; sie verschwindet mit dem Prozess. |

---

## 11. Terminal-Modus (TUI)

Ziel: Die wichtigsten Funktionen ohne grafische Anzeige, z. B. per SSH auf einem Raspberry Pi.

```
┌ TrxCtrl ─ HB9XYZ ─ FTDX-10 ────────────── rigctld ● RUN ┐
│   14.074.000   PKTUSB   VFO-A                            │
│                                                          │
│  S   ████████░░░░░░  S7        PWR  ██████░░░░  50 W     │
│  ALC ░░░░░░░░░░░░░░            SWR  █░░░░░░░░░  1.2      │
│                                                          │
│  Audio IN   [████████░░░░]  65 %                         │
│  Audio OUT  [█████░░░░░░░]  40 %                         │
├──────────────────────────────────────────────────────────┤
│ Log: rigctld gestartet …                                 │
└ [R]igctld [T]une [P]TT [M]ode [F]req [W]Leist. [S]ettings [Q]uit ┘
```

| ID | Anforderung |
|---|---|
| TUI-1 | Anzeige von Frequenz, Mode, VFO, Messwerten, Audio-Pegeln, rigctld-Status (farbig, sofern Terminal es unterstützt). Die TUI übernimmt nicht Erscheinungsbild und Display-Farbe der GUI (C-6, C-7), sondern hat ein helles und ein dunkles Farbschema; welches verwendet wird, richtet sich nach dem Hintergrund des Terminals. Im Audio-Feld steht der Pegel jeweils über dem Lautstärkeregler (wie in der GUI). |
| TUI-2 | Auswahl eines Elements mit Tab. Frequenz: ←/→ wählt die Stelle, ↑/↓ ändert sie. Leistung und Audio: ←/→ ändert den Wert (Audio in Feinschritten), ↑/↓ in 10er-Schritten. |
| TUI-3 | Tastenkürzel wie in der Fußzeile; Esc bricht Tune/PTT sofort ab. |
| TUI-4 | Settings in der TUI mindestens für die Felder der Ersteinrichtung (S-4) und Tune-Parameter. |
| TUI-5 | Bandwechsel über Tasten (z. B. `B` öffnet Bandliste, Auswahl mit Pfeiltasten) und Profilwechsel (`O`). |

---

## 12. Web-Oberfläche

Zusätzliches Frontend im Browser, z. B. für Bedienung vom Tablet oder Handy im Shack oder wenn der Rechner am Funkgerät keinen Bildschirm hat. Nutzt wie GUI und TUI den gemeinsamen Kern (`trxctrl-core`).

| ID | Anforderung |
|---|---|
| WEB-1 | Start mit `trxctrl --web` (optional zusätzlich zur GUI, z. B. per Einstellung „Web-Oberfläche aktivieren“). Eingebauter HTTP-Server, keine externe Software nötig. |
| WEB-2 | Adresse und Port einstellbar; Standard nur lokal (`127.0.0.1`), analog zu „nur lokal“ bei rigctld (R-6). |
| WEB-3 | Funktionsumfang wie das Hauptfenster: Frequenz (inkl. Schrittweise ändern), Mode, Band, VFO, Leistung, Messanzeigen, PTT, Tune, rigctld-Status und Ein/Aus, Profilwechsel. Bedient wird wie in der GUI im Display: Ziffern per Mausrad oder Tippen auf die obere/untere Hälfte, Klick auf „MHz“ öffnet die Frequenzeingabe, Band und Mode werden durch Klick auf ihre Anzeige gewählt (Auswahlliste, H-2, B-1); ↑/↓ = Standardschritt. Keine separaten Bedienknöpfe für Frequenz, Band und Mode. |
| WEB-4 | Live-Aktualisierung der Anzeigen ohne Neuladen (WebSocket oder Server-Sent Events). |
| WEB-5 | Bedienbar auf Touch-Geräten (große Schaltflächen, responsives Layout); Hell/Dunkel und Display-Farbe wie in den Einstellungen (C-6, C-7). |
| WEB-6 | Sicherheit: Senden (PTT, Tune) aus dem Netzwerk nur nach Anmeldung (z. B. Passwort/Token in den Einstellungen). Bei Verbindungsabbruch des Browsers während PTT wird sofort auf Empfang geschaltet (Q-1). Optional HTTPS. |
| WEB-7 | Mehrere Browser gleichzeitig möglich; alle sehen denselben Zustand. |
| WEB-8 | Sprache wie in den Einstellungen (Kap. 13). |
| WEB-9 | Einstellungen im Browser: mindestens Tune-Parameter und Bänder; vollständiger Settings-Dialog optional später. |

---

## 13. Mehrsprachigkeit

| ID | Anforderung |
|---|---|
| L-1 | Alle sichtbaren Texte über Sprachdateien (`locales/en.ftl`, `locales/de.ftl`). |
| L-2 | Standard Englisch; fehlende Übersetzungen fallen auf Englisch zurück. |
| L-3 | Sprachwechsel wirkt ohne Neustart. |
| L-4 | Neue Sprachen durch Hinzufügen einer Datei, ohne Codeänderung. |

---

## 14. Qualität und Sicherheit

| ID | Anforderung |
|---|---|
| Q-1 | Kein Zustand darf dazu führen, dass der Transceiver unbeabsichtigt auf Senden bleibt. |
| Q-2 | Die Oberfläche blockiert nie durch Netzwerk- oder Audio-Aufrufe (alles asynchron im Kern). |
| Q-3 | Fehlermeldungen sind verständlich und übersetzt; technische Details im Log. |
| Q-4 | Unit-Tests für Config, Befehlszeilen-Generierung und Protokoll-Parser; Integrationstests gegen `rigctld -m 1` (Hamlib-Dummy-Gerät). |
| Q-5 | CI-Build für Linux, macOS, Windows ab Phase 2. |

---

## 15. Umsetzungsphasen

| Phase | Inhalt |
|---|---|
| 1 ✅ | Workspace, Config mit Profilen (Laden/Speichern/Defaults), rigctld starten/stoppen, Status, TCP-Client, Frequenz/Mode lesen und setzen – getestet mit Dummy-Rig und FTDX-10. Zum Testen: Kommandozeilenprogramm `trxctrl` (siehe README). |
| 2 ✅ | GUI-Hauptfenster (Frequenz mit Mausrad, Mode, Leistung, Messanzeigen, Profilauswahl), Settings-Dialog inkl. Ersteinrichtung und Profilverwaltung, i18n en/de |
| 3 🔄 | Audio-Backend Linux (Geräte, Pegel wie pavucontrol, Pegelanzeige) ✅, Tune über internen Tuner ✅, Tune per Audioton mit allen Sicherheitsregeln (offen) |
| 4 ✅ | Bandauswahl mit letzter Einstellung (Auswahlliste in der Anzeige), Reiter „Bänder“ mit IARU-Regionen, VFO A/B, PTT-Button, Log-Fenster – bereits mit Phase 2/3 umgesetzt |
| 5 🔄 | TUI-Frontend (Kap. 11) ✅, Web-Oberfläche (Kap. 12) 🔄 (umgesetzt: `--web` allein und mit TUI, Live-Anzeige per WebSocket, Anmeldung für Senden/Einstellungen, PTT aus bei Verbindungsabbruch, vollständiger Settings-Dialog wie in der GUI, Startparameter `--web-port`/`--web-all`; offen: zusammen mit der GUI, HTTPS), Feinschliff |
| 6 | Portierung macOS und Windows (Audio-Backends, Pfade, Prozessverwaltung) |

---

## 16. Offene Punkte

- Zwei Profile gleichzeitig (zwei Transceiver parallel): bewusst offen, eventuell später. Bis dahin ein aktives Profil pro TrxCtrl-Instanz. Die Architektur soll das nicht verbauen: kein globaler Rig-Zustand, rigctld-Verwaltung und Rig-Client pro Profil instanziierbar.
- Weitere Anforderungen folgen.

### Entschieden

- Mehrere Geräteprofile: ja (Kap. 4.3).
- Audiopegel: maximal 100 %.
- Bandtasten: letzte Einstellung des Bandes, Bänder in den Settings konfigurierbar.
- Bandspeicher: nur VFO A.
- Geräteauswahl mit USB-ID, Seriennummer und stabilem Pfad (Kap. 5.6).
