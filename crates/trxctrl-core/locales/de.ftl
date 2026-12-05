# TrxCtrl – Deutsch
language-name = Deutsch

# Buttons
button-save = Speichern
button-cancel = Abbrechen
button-quit = Beenden
button-delete = Löschen

# Hauptfenster
profile = Profil
log = Log
rigctld-on = rigctld ein
rigctld-off = rigctld aus
freq-hint = Mausrad über einer Ziffer ändert genau diese Stelle. Klick = Frequenz eingeben. ↑/↓ = Standardschritt.
freq-input = Frequenz:
freq-input-hint = z. B. 14.074, 7074k, 14074000 · Enter = setzen, Esc = abbrechen
freq-invalid = Ungültige Frequenz
bands-locked = Bandwechsel ist während des Sendens oder ohne Verbindung nicht möglich
meters-unsupported = Das Gerät liefert ALC/SWR nicht über Hamlib
power = Leistung
tune = TUNE
ptt-hint = Senden ein/aus · Esc schaltet zurück auf Empfang
mute = Stumm
audio = Audio
audio-in = Eingang
audio-out = Ausgang

# Status
status-stopped = rigctld gestoppt
status-starting = rigctld startet …
status-connecting = verbinde …
status-running = läuft
status-no-rig = Transceiver antwortet nicht
status-stopping = rigctld wird gestoppt …
status-error = Fehler: { $error }
status-external = externer rigctld

# Dialoge
exit-title = TrxCtrl beenden
exit-question = rigctld wurde von TrxCtrl gestartet. Was soll damit passieren?
exit-stop = rigctld beenden
exit-keep = rigctld weiterlaufen lassen
switch-title = Profil wechseln
switch-question = rigctld des Profils „{ $old }“ läuft. Stoppen und rigctld von „{ $new }“ starten?
switch-restart = Stoppen und neu starten
switch-keep = Nur wechseln, weiterlaufen lassen
restart-title = Einstellungen geändert
restart-question = Die rigctld-Einstellungen wurden geändert. rigctld jetzt neu starten, damit sie wirksam werden?
restart-now = Jetzt neu starten
restart-later = Später

# Settings
settings-title = Einstellungen
settings-first-run = Willkommen bei TrxCtrl – Ersteinrichtung
settings-first-run-hint = Bitte die Einstellungen prüfen und speichern. Sie können später jederzeit geändert werden.
settings-file = Konfigurationsdatei
tab-general = Allgemein
tab-rigctld = rigctld
tab-audio = Audio
tab-tune = Tune
tab-bands = Bänder

profile-new = Neu
profile-duplicate = Duplizieren
profile-rename = Umbenennen
profile-delete = Löschen
profile-name = Name:
profile-copy-of = Kopie von { $name }
profile-delete-confirm = Profil „{ $name }“ wirklich löschen?

callsign = Rufzeichen
language = Sprache
ui-scale = Skalierung
ui-scale-hint = auch Ctrl + / Ctrl − / Ctrl 0 im Hauptfenster
on-exit = Beim Beenden
on-exit-ask = Nachfragen
on-exit-stop = rigctld beenden
on-exit-keep = rigctld weiterlaufen lassen

rigctld-path = rigctld-Programm
rigctld-path-auto = leer = automatisch suchen
rigctld-not-found = rigctld nicht gefunden – Hamlib installieren oder Pfad eintragen
rig-model = Transceiver-Modell
model-search = Suchen, z. B. „yaesu ftdx“
rig-device = Serieller Port
port-none = – keiner –
port-not-connected = nicht verbunden
ports-none-found = Keine seriellen Ports gefunden
ports-refresh = Liste aktualisieren
rig-default = Standard des Modells
baud-rate = Baudrate
serial-format = Serielles Format
data-bits = Datenbits
stop-bits = Stoppbits
parity = Parität
parity-none = Keine
parity-even = Gerade
parity-odd = Ungerade
handshake = Handshake
handshake-none = Kein
handshake-hardware = Hardware (RTS/CTS)
handshake-software = Software (XON/XOFF)
ptt-type = PTT
ptt-rig = CAT (über das Gerät)
ptt-none = keine
ptt-device = PTT-Port
listen = Adresse
listen-hint = rigctld wird mit dieser Adresse und diesem Port gestartet (-T/-t); TrxCtrl und andere Programme (Pat, data2g, …) verbinden sich dorthin. Läuft dort bereits ein rigctld, verbindet sich TrxCtrl nur.
local-only = nur lokal
local-only-hint = Ein: rigctld nimmt nur Verbindungen von diesem Computer an (127.0.0.1). Aus: aus dem Netzwerk erreichbar (0.0.0.0), ab dem nächsten Start von rigctld.
port = Port
poll-interval = Abfrageintervall
extra-conf = Zusätzliche Parameter (-C)
extra-args = Zusätzliche Argumente
verbosity = Log-Stufe (-v)
autostart = Autostart
autostart-hint = rigctld beim Start von TrxCtrl starten
command-line = Resultierende Befehlszeile
test-connection = Verbindung testen
test-running = teste …
test-ok = Verbindung OK – Frequenz { $freq } Hz
test-failed = Test fehlgeschlagen: { $error }
test-stop-first = Hinweis: rigctld dieses Profils läuft und belegt den seriellen Port. Vor dem Test stoppen.

audio-step = Feinschritt der Pegelregler

tune-method = Methode
tune-method-tone = Audioton (Ton auf dem Ausgangsgerät + PTT)
tune-method-tuner = Interner Antennentuner des Geräts
tune-power = Tune-Leistung
tune-timeout = Timeout
tune-tone-freq = Tonfrequenz
tune-tone-level = Tonpegel
tune-swr-abort = Abbruch über SWR
tune-swr-abort-hint = 0 = aus
tune-restore = Leistung danach wiederherstellen

band-active = Aktiv
band-name = Name
band-lower = Untergrenze
band-upper = Obergrenze
band-start = Startfrequenz
band-mode = Startmode
band-last = Letzte Einstellung
band-reset = Letzte Einstellung zurücksetzen
band-add = Band hinzufügen
band-defaults = Alle auf Standard zurücksetzen
iaru-region = IARU Region { $n }
iaru-region-1 = Europa, Afrika, Naher Osten
iaru-region-2 = Amerika
iaru-region-3 = Asien, Pazifik
band-new-name = Name, z. B. 2m
band-remove = Entfernen
band-sort = Nach Frequenz sortieren

issue-callsign = Ungültiges Rufzeichen „{ $callsign }“
issue-port = Profile „{ $a }“ und „{ $b }“ verwenden denselben Port { $port } (nur ein Problem, wenn beide gleichzeitig laufen)
issue-timeout = Profil „{ $profile }“: Tune-Timeout muss 1–{ $max } s sein
out-of-band = Außerhalb der Amateurfunkbänder (Bandgrenzen aus den Band-Einstellungen)
band-select = Klicken, um ein Band zu wählen (letzte Einstellung wird übernommen)
mode-select = Klicken, um den Mode zu wählen
tune-tone-later = Abstimmen mit Audioton folgt in Phase 3; bis dahin den internen Antennentuner verwenden.
tune-hint = Startet den Antennentuner des Geräts (mit der Tune-Leistung aus den Einstellungen). Erneut klicken bricht ab.
tune-timed-out = Abstimmen nicht innerhalb der Zeitbegrenzung beendet – Senden gestoppt.
vfo-switch = Klicken, um zwischen VFO A und VFO B umzuschalten
ui-theme = Erscheinungsbild
theme-dark = Dunkel
theme-light = Hell
theme-system = Wie System
display-color = Display-Farbe
display-blue = Blau-Weiß
display-amber = Bernstein
display-green = Grün (VFD)
display-red = Rot (LED)
audio-loading = Audiogeräte werden gelesen …
audio-in-device = Eingangsgerät (RX-Audio)
audio-out-device = Ausgangsgerät (TX-Audio)
audio-none = – keines –
audio-suggest = Geräte des Transceivers wählen
audio-suggest-hint = Wählt die Audiogeräte am selben USB-Hub wie der CAT-Port (in der Liste hervorgehoben).
audio-same-hub = Am selben USB-Hub wie der CAT-Port – vermutlich der Transceiver
audio-level-hint = Signalpegel (Spitze) des Geräts: Eingang = Audio vom Funkgerät, Ausgang = Audio zum Funkgerät
audio-not-configured = Kein Gerät gewählt – Einstellungen → Audio
audio-missing = Gerät nicht gefunden: { $device }

# Terminal-Oberfläche (TUI)
tui-key-rigctld = rigctld
tui-key-tune = Tune
tui-key-ptt = PTT
tui-key-mode = Mode
tui-key-band = Band
tui-key-freq = Frequenz
tui-key-power = Leistung
tui-key-vfo = VFO
tui-key-profile = Profil
tui-key-log = Log
tui-key-settings = Einstellungen
tui-key-quit = Beenden
tui-key-mute = Stumm
tui-nav = Tab Auswahl · Frequenz: ←/→ Stelle, ↑/↓ ändern · Sonst: ←/→ ändern, ↑/↓ ×10 · Esc Empfang
tui-step = Schritt
tui-power-input = Leistung in Watt:
tui-exit-keys = [S] rigctld stoppen · [K] weiterlaufen lassen · [Esc] abbrechen
tui-switch-keys = [Y] stoppen und neu starten · [N] nur wechseln · [Esc] abbrechen
tui-restart-keys = [Y] jetzt neu starten · [N] später
tui-settings-help = ↑/↓ Feld · ←/→ oder Enter ändern · F2 / Ctrl+S speichern · Esc abbrechen
tui-settings-edit = Enter = übernehmen · Esc = abbrechen
tui-model-search = Tippen zum Suchen · ↑/↓ wählen · Enter übernehmen · Esc abbrechen
tui-select-help = ↑/↓ wählen · Enter übernehmen · Esc abbrechen
tui-section-general = Allgemein
tui-section-tune = Tune
tui-saved = Einstellungen gespeichert
tui-yes = ja
tui-no = nein

# Web-Oberfläche
web-login = Anmelden
web-password = Passwort
web-login-hint = Senden (PTT, Tune) und Einstellungen sind aus dem Netzwerk nur nach Anmeldung möglich (oder ohne Passwort aus dem eigenen Netzwerksegment, falls erlaubt).
web-freq-hint = Mausrad oder Tippen auf die obere/untere Hälfte einer Ziffer ändert genau diese Stelle. „MHz“ = Frequenz eingeben, ↑/↓ = Standardschritt.
web-login-failed = Falsches Passwort
web-tx-locked = Zum Senden zuerst anmelden
web-offline = Verbindung zu TrxCtrl unterbrochen – verbinde neu …
web-step = Schritt
web-khz = kHz
web-enabled = Web-Oberfläche mit TUI/GUI starten
tui-section-web = Web-Oberfläche
web-restart-hint = Änderungen an Adresse, Port und Ein/Aus gelten ab dem nächsten Start.
issue-profile-empty = Profil ohne Namen
issue-profile-duplicate = Profilname „{ $name }“ ist mehrfach vergeben
issue-band-empty = Band ohne Namen
issue-band-duplicate = Bandname „{ $band }“ ist mehrfach vergeben
issue-band-range = Band { $band }: Untergrenze muss unter der Obergrenze liegen
issue-band-start = Band { $band }: Startfrequenz liegt außerhalb der Bandgrenzen
issue-band-last = Band { $band }: letzte Frequenz liegt außerhalb der Bandgrenzen
issue-band-overlap = Bänder { $a } und { $b } überlappen sich
web-password-none = leer = kein Passwort
web-trust-segment = Ohne Passwort: eigenes Netzwerksegment darf senden und einstellen
web-trust-segment-hint = Z. B. für das WLAN eines Raspberry Pi. Ist ein Passwort gesetzt, gilt es für alle, auch im eigenen Segment. Vom Rechner selbst ist nie eine Anmeldung nötig.
tune-locked = { $who } stimmt gerade ab – Bedienung gesperrt, bis das Abstimmen fertig ist
