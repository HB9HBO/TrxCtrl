# TrxCtrl – English (default language)
language-name = English

# Buttons
button-save = Save
button-cancel = Cancel
button-quit = Quit
button-delete = Delete

# Main window
profile = Profile
log = Log
rigctld-on = rigctld on
rigctld-off = rigctld off
freq-hint = Mouse wheel over a digit changes that digit. Click to enter a frequency. ↑/↓ = default step.
freq-input = Frequency:
freq-input-hint = e.g. 14.074, 7074k, 14074000 · Enter = set, Esc = cancel
freq-invalid = Invalid frequency
bands-locked = Band change is not possible while transmitting or without connection
meters-unsupported = The rig does not report ALC/SWR via Hamlib
power = Power
tune = TUNE
ptt-hint = Transmit on/off · Esc switches back to receive
mute = Mute
audio = Audio
audio-in = Input
audio-out = Output

# Status
status-stopped = rigctld stopped
status-starting = starting rigctld …
status-connecting = connecting …
status-running = running
status-no-rig = transceiver does not answer
status-stopping = stopping rigctld …
status-error = Error: { $error }
status-external = external rigctld

# Dialogs
exit-title = Quit TrxCtrl
exit-question = rigctld was started by TrxCtrl. What should happen with it?
exit-stop = Stop rigctld
exit-keep = Keep rigctld running
switch-title = Change profile
switch-question = rigctld of profile "{ $old }" is running. Stop it and start rigctld of "{ $new }"?
switch-restart = Stop and start new
switch-keep = Change only, keep it running
restart-title = Settings changed
restart-question = The rigctld settings were changed. Restart rigctld now to apply them?
restart-now = Restart now
restart-later = Later

# Settings
settings-title = Settings
settings-first-run = Welcome to TrxCtrl – first setup
settings-first-run-hint = Please check the settings and save them. They can be changed later at any time.
settings-file = Settings file
tab-general = General
tab-rigctld = rigctld
tab-audio = Audio
tab-tune = Tune
tab-bands = Bands

profile-new = New
profile-duplicate = Duplicate
profile-rename = Rename
profile-delete = Delete
profile-name = Name:
profile-copy-of = Copy of { $name }
profile-delete-confirm = Really delete profile "{ $name }"?

callsign = Callsign
language = Language
ui-scale = Scaling
ui-scale-hint = also Ctrl + / Ctrl − / Ctrl 0 in the main window
on-exit = When quitting
on-exit-ask = Ask
on-exit-stop = Stop rigctld
on-exit-keep = Keep rigctld running

rigctld-path = rigctld program
rigctld-path-auto = empty = search automatically
rigctld-not-found = rigctld not found – install Hamlib or enter the path
rig-model = Transceiver model
model-search = Search, e.g. "yaesu ftdx"
rig-device = Serial port
port-none = – none –
port-not-connected = not connected
ports-none-found = No serial ports found
ports-refresh = Refresh list
rig-default = Default of the model
baud-rate = Baud rate
serial-format = Serial format
data-bits = Data bits
stop-bits = Stop bits
parity = Parity
parity-none = None
parity-even = Even
parity-odd = Odd
handshake = Handshake
handshake-none = None
handshake-hardware = Hardware (RTS/CTS)
handshake-software = Software (XON/XOFF)
ptt-type = PTT
ptt-rig = CAT (via rig)
ptt-none = none
ptt-device = PTT port
listen = Address
listen-hint = rigctld is started with this address and port (-T/-t); TrxCtrl and other programs (Pat, data2g, …) connect there. If a rigctld is already running there, TrxCtrl only connects to it.
local-only = local only
local-only-hint = On: rigctld only accepts connections from this computer (127.0.0.1). Off: reachable from the network (0.0.0.0) after the next start of rigctld.
port = Port
poll-interval = Poll interval
extra-conf = Extra parameters (-C)
extra-args = Extra arguments
verbosity = Log level (-v)
autostart = Autostart
autostart-hint = Start rigctld when TrxCtrl starts
command-line = Resulting command line
test-connection = Test connection
test-running = testing …
test-ok = Connection OK – frequency { $freq } Hz
test-failed = Test failed: { $error }
test-stop-first = Note: rigctld of this profile is running and occupies the serial port. Stop it before testing.

audio-step = Fine step of the level controls

tune-method = Method
tune-method-tone = Audio tone (tone on the output device + PTT)
tune-method-tuner = Internal antenna tuner of the rig
tune-power = Tune power
tune-timeout = Timeout
tune-tone-freq = Tone frequency
tune-tone-level = Tone level
tune-swr-abort = Abort above SWR
tune-swr-abort-hint = 0 = off
tune-restore = Restore power afterwards

band-active = Active
band-name = Name
band-lower = Lower edge
band-upper = Upper edge
band-start = Start frequency
band-mode = Start mode
band-last = Last setting
band-reset = Reset last setting
band-add = Add band
band-defaults = Reset all to default
iaru-region = IARU Region { $n }
iaru-region-1 = Europe, Africa, Middle East
iaru-region-2 = Americas
iaru-region-3 = Asia, Pacific
band-new-name = Name, e.g. 2m
band-remove = Remove
band-sort = Sort by frequency

issue-callsign = Invalid callsign "{ $callsign }"
issue-port = Profiles "{ $a }" and "{ $b }" use the same port { $port } (only a problem if both run at the same time)
issue-timeout = Profile "{ $profile }": tune timeout must be 1–{ $max } s
out-of-band = Outside the amateur bands (band edges from the band settings)
band-select = Click to select a band (recalls the last setting)
mode-select = Click to select the mode
tune-tone-later = Tuning with an audio tone follows in phase 3; use the internal antenna tuner for now.
tune-hint = Start the antenna tuner of the rig (with the tune power from the settings). Click again to abort.
tune-timed-out = Tuning did not finish within the timeout – transmission stopped.
vfo-switch = Click to switch between VFO A and VFO B
ui-theme = Appearance
theme-dark = Dark
theme-light = Light
theme-system = As system
display-color = Display colour
display-blue = Blue-white
display-amber = Amber
display-green = Green (VFD)
display-red = Red (LED)
audio-loading = Reading audio devices …
audio-in-device = Input device (RX audio)
audio-out-device = Output device (TX audio)
audio-none = – none –
audio-suggest = Select devices of the transceiver
audio-suggest-hint = Selects the audio devices on the same USB hub as the CAT port (highlighted in the list).
audio-same-hub = On the same USB hub as the CAT port – probably the transceiver
audio-level-hint = Signal level (peak) of the device: input = audio from the rig, output = audio to the rig
audio-not-configured = No device selected – Settings → Audio
audio-missing = Device not found: { $device }

# Terminal interface (TUI)
tui-key-rigctld = rigctld
tui-key-tune = Tune
tui-key-ptt = PTT
tui-key-mode = Mode
tui-key-band = Band
tui-key-freq = Freq
tui-key-power = Power
tui-key-vfo = VFO
tui-key-profile = Profile
tui-key-log = Log
tui-key-settings = Settings
tui-key-quit = Quit
tui-key-mute = Mute
tui-nav = Tab select · Frequency: ←/→ digit, ↑/↓ change · Others: ←/→ change, ↑/↓ ×10 · Esc receive
tui-step = Step
tui-power-input = Power in watts:
tui-exit-keys = [S] stop rigctld · [K] keep running · [Esc] cancel
tui-switch-keys = [Y] stop and start new · [N] change only · [Esc] cancel
tui-restart-keys = [Y] restart now · [N] later
tui-settings-help = ↑/↓ field · ←/→ or Enter change · F2 / Ctrl+S save · Esc cancel
tui-settings-edit = Enter = accept · Esc = cancel
tui-model-search = Type to search · ↑/↓ select · Enter accept · Esc cancel
tui-select-help = ↑/↓ select · Enter accept · Esc cancel
tui-section-general = General
tui-section-tune = Tune
tui-saved = Settings saved
tui-yes = yes
tui-no = no

# Web interface
web-login = Log in
web-password = Password
web-login-hint = Transmitting (PTT, tune) and settings are only possible from the network after logging in (or without a password from the own network segment, if allowed).
web-freq-hint = Mouse wheel or a tap on the upper/lower half of a digit changes exactly that digit. "MHz" = enter the frequency, ↑/↓ = default step.
web-login-failed = Wrong password
web-tx-locked = Log in first to transmit
web-offline = Connection to TrxCtrl lost – reconnecting …
web-step = Step
web-khz = kHz
web-enabled = Start web interface with TUI/GUI
tui-section-web = Web interface
web-restart-hint = Changes of address, port and on/off apply from the next start.
issue-profile-empty = Profile without name
issue-profile-duplicate = Profile name "{ $name }" is used more than once
issue-band-empty = Band without name
issue-band-duplicate = Band name "{ $band }" is used more than once
issue-band-range = Band { $band }: lower edge must be below upper edge
issue-band-start = Band { $band }: start frequency outside the band edges
issue-band-last = Band { $band }: last frequency outside the band edges
issue-band-overlap = Bands { $a } and { $b } overlap
web-password-none = empty = no password
web-trust-segment = Without a password: own network segment may transmit and change settings
web-trust-segment-hint = E.g. for the Wi-Fi of a Raspberry Pi. If a password is set, it applies to everyone, also in the own segment. No login is ever needed on this computer.
tune-locked = { $who } is tuning – controls locked until tuning has finished
