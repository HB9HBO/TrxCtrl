// TrxCtrl web interface: renders the snapshots from the server and sends
// commands over one WebSocket (spec chapter 12).
"use strict";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

const HOLD_MS = 1500;      // optimistic values win this long over the rig's
const PING_MS = 1000;      // keep-alive; the server drops silent clients
const MAX_DIGIT = 8;       // 10^8 = 100 MHz

let ws = null;
let cfg = null;
let st = null;
let auth = { ok: false, local: false };
let lastMsg = 0;
const pending = {};        // name -> {v, t}

// ---------------------------------------------------------------- helpers

function t(key) { return (cfg && cfg.strings && cfg.strings[key]) || key; }
function send(obj) { if (ws && ws.readyState === 1) ws.send(JSON.stringify(obj)); }
function setPending(name, v) { pending[name] = { v, t: Date.now() }; }
function held(name, actual) {
  const p = pending[name];
  if (p && Date.now() - p.t < HOLD_MS) return p.v;
  delete pending[name];
  return actual;
}
function el(tag, props = {}, text) {
  const e = document.createElement(tag);
  const { dataset, ...rest } = props;
  Object.assign(e, rest);
  if (dataset) Object.assign(e.dataset, dataset);
  if (text !== undefined) e.textContent = text;
  return e;
}
function toast(text, err) {
  const b = $("#toast");
  b.textContent = text;
  b.classList.toggle("err", !!err);
  b.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (b.hidden = true), 5000);
}
const canTx = () => auth.ok;

// ---------------------------------------------------------------- connection

function connect() {
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  ws = new WebSocket(`${proto}//${location.host}/ws`);
  ws.onopen = () => {
    $("#offline").hidden = true;
    const pw = sessionStorage.getItem("trxctrl-pw");
    if (pw) send({ c: "login", password: pw });
  };
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.t === "config" && m.d) { cfg = m.d; renderConfig(); if (st) renderState(); }
    else if (m.t === "state" && m.d) { st = m.d; if (cfg) renderState(); }
    else if (m.t === "auth") onAuth(m.d);
    else if (m.t === "need_login") showLogin();
    else onSettingsMessage(m.t, m.d);
  };
  ws.onclose = () => {
    $("#offline").textContent = cfg ? t("web-offline") : "…";
    $("#offline").hidden = false;
    setTimeout(connect, 1500);
  };
}
setInterval(() => send({ c: "ping" }), PING_MS);

function onAuth(d) {
  auth = { ok: d.ok, local: d.local || auth.local };
  if (d.failed) {
    sessionStorage.removeItem("trxctrl-pw");
    const e = $("#login-err");
    e.textContent = t("web-login-failed");
    e.hidden = false;
    $("#login-dlg").showModal();
  } else if (d.ok) {
    const pw = $("#password").value;
    if (pw) sessionStorage.setItem("trxctrl-pw", pw);
    $("#login-dlg").close();
  }
  $("#login-btn").hidden = auth.ok;
  if (st) renderState();
}

// ---------------------------------------------------------------- config

function renderConfig() {
  document.documentElement.lang = cfg.lang;
  document.documentElement.dataset.theme = cfg.theme;
  document.documentElement.dataset.display = cfg.display;
  $$("[data-t]").forEach((e) => (e.textContent = t(e.dataset.t)));
  $("#callsign").textContent = cfg.callsign;
  $("#freq-input-btn").title = t("freq-input").replace(/:\s*$/, "");
  $("#vfo").title = t("vfo-switch");
  $("#tune").title = t("tune-hint");
  $("#ptt").title = t("ptt-hint");
  $("#login-btn").title = t("web-login");
  $("#settings-btn").title = t("settings-title");

  const prof = $("#profile");
  const key = JSON.stringify(cfg.profiles);
  if (prof.dataset.key !== key) {
    prof.dataset.key = key;
    prof.replaceChildren(...cfg.profiles.map((p) => el("option", { value: p.id }, p.name)));
  }
  prof.value = cfg.profile;

}

// ---------------------------------------------------------------- state

const ZONES = {
  s: [[0, "var(--accent)"], [0.6, "var(--red)"]],
  po: [[0, "var(--green)"]],
  alc: [[0, "var(--green)"], [0.5, "var(--yellow)"], [0.8, "var(--red)"]],
  swr: [[0, "var(--green)"], [0.125, "var(--yellow)"], [0.375, "var(--red)"]],
  level: [[0, "var(--green)"], [0.8, "var(--yellow)"], [0.95, "var(--red)"]],
};
function zoneGradient(z) {
  const stops = z.map(([from, c], i) => {
    const to = i + 1 < z.length ? z[i + 1][0] : 1;
    return `${c} ${from * 100}% ${to * 100}%`;
  });
  return `linear-gradient(90deg, ${stops.join(", ")})`;
}
function setMeter(m, [frac, text], zones) {
  const i = $(".bar i", m);
  i.style.setProperty("--fill", zoneGradient(zones));
  i.style.setProperty("--w", `${Math.max(0, Math.min(1, frac || 0)) * 100}%`);
  $(".val", m).textContent = text;
}

function shownFreq() { return held("freq", st.freq); }

// Seven-segment display like the GUI (widgets.rs): slanted digits, unlit
// segments dimmed, leading zeros blank, the digit under the pointer marked.
const SEG = (() => {
  const H = 100, W = H * 0.52, T = H * 0.11, SLANT = 0.08;
  const GAP = W * 0.28, DOT = W * 0.45;
  const h = T / 2, g = T * 0.12;
  const left = h, right = W - h, top = h, bottom = H - h, mid = H / 2;
  const skew = ([x, y]) => [x + (mid - y) * SLANT, y];
  const horiz = (y) => [[left + g, y], [left + g + h, y - h], [right - g - h, y - h], [right - g, y], [right - g - h, y + h], [left + g + h, y + h]];
  const vert = (x, y1, y2) => [[x, y1 + g], [x + h, y1 + g + h], [x + h, y2 - g - h], [x, y2 - g], [x - h, y2 - g - h], [x - h, y1 + g + h]];
  const shapes = [horiz(top), vert(right, top, mid), vert(right, mid, bottom), horiz(bottom),
    vert(left, mid, bottom), vert(left, top, mid), horiz(mid)]
    .map((pts) => pts.map(skew).map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" "));
  const BITS = { 0: 0b0111111, 1: 0b0000110, 2: 0b1011011, 3: 0b1001111, 4: 0b1100110, 5: 0b1101101,
    6: 0b1111101, 7: 0b0000111, 8: 0b1111111, 9: 0b1101111, "-": 0b1000000 };
  const xs = [];
  let x = 0;
  for (let i = 0; i < 9; i++) {
    if (i > 0) { x += GAP; if ((9 - i) % 3 === 0) x += DOT; }
    xs.push(x); x += W;
  }
  return { H, W, T, GAP, DOT, shapes, BITS, xs, width: x };
})();

function renderFreq() {
  const f = shownFreq();
  const svg = $("#freq");
  const running = st.running;
  svg.setAttribute("class", "freq" + (!running ? " off" : st.oob ? " oob" : ""));
  svg.setAttribute("viewBox", `-6 -4 ${(SEG.width + 12).toFixed(0)} ${SEG.H + 12}`);
  const s = f == null ? null : String(Math.min(f, 999999999)).padStart(9, "0");
  const first = s ? Math.max(0, Math.min(8, s.search(/[1-9]/) < 0 ? 8 : s.search(/[1-9]/))) : 8;
  const parts = [];
  SEG.xs.forEach((x0, i) => {
    const ch = s ? (i >= first ? s[i] : null) : "-";
    const bits = ch === null ? 0 : SEG.BITS[ch];
    const segs = SEG.shapes.map((pts, k) => `<polygon points="${pts}" class="${bits & (1 << k) ? "on" : "dim"}"/>`).join("");
    parts.push(`<g class="d" data-pow="${8 - i}" transform="translate(${x0.toFixed(1)},0)">` +
      `<rect class="hit" x="${(-SEG.GAP / 3).toFixed(1)}" y="-3" width="${(SEG.W + SEG.GAP * 2 / 3).toFixed(1)}" height="${SEG.H + 6}" rx="3"/>` +
      `<line class="mark" x1="2" x2="${(SEG.W - 2).toFixed(1)}" y1="${SEG.H + 5}" y2="${SEG.H + 5}"/>${segs}</g>`);
    if (i > 0 && (9 - i) % 3 === 0) {
      const lit = s && i > first;
      const cx = x0 - SEG.GAP / 2 - SEG.DOT / 2;
      parts.push(`<rect class="${lit ? "on" : "dim"}" x="${(cx - SEG.T / 2).toFixed(1)}" y="${(SEG.H - SEG.T).toFixed(1)}" width="${SEG.T.toFixed(1)}" height="${SEG.T.toFixed(1)}" rx="1"/>`);
    }
  });
  svg.innerHTML = parts.join("");
}

function renderState() {
  const running = st.running;
  $("#led").className = `led ${st.ind}`;
  $("#status").textContent = st.status;
  const rb = $("#rigctld");
  rb.textContent = st.active ? t("rigctld-off") : t("rigctld-on");

  $("#vfo").textContent = st.vfo || "VFO";
  $("#vfo").disabled = !running || st.ptt;
  const rx = $("#rxtx");
  rx.textContent = st.ptt ? "TX" : "RX";
  rx.classList.toggle("tx", st.ptt);
  renderFreq();
  const band = $("#band");
  const b = st.band != null && cfg.bands[st.band];
  band.textContent = b ? b.name : st.oob ? "OOB" : "--";
  band.classList.toggle("oob", !!st.oob);
  const mode = $("#mode");
  mode.textContent = st.mode || "--";
  const tm = $("#tune-mark");
  tm.hidden = !st.tuning;
  tm.textContent = st.tuning && !st.tuneMine ? `TUNE · ${st.tuneBy}` : "TUNE";
  // While anyone tunes, nobody changes the rig; only the tuner stops it.
  const tuneLock = st.tuning;
  const lockTitle = tuneLock ? t("tune-locked").replace(/\{ ?\$who ?\}/, st.tuneBy || "?") : "";

  const locked = !running || st.ptt || tuneLock;
  band.disabled = locked;
  band.title = tuneLock ? lockTitle : locked ? t("bands-locked")
    : (st.oob ? t("out-of-band") + "\n" : "") + t("band-select");
  mode.disabled = locked;
  mode.title = tuneLock ? lockTitle : t("mode-select");
  if (menuFor && menuFor.disabled) closeMenu();
  else if (menuFor) markMenu();
  $("#freq-input-btn").disabled = !running || tuneLock;
  $("#vfo").disabled = !running || st.ptt || tuneLock;
  $("#freq").classList.toggle("locked", tuneLock);
  $("#freq").setAttribute("title", tuneLock ? lockTitle : t("web-freq-hint"));
  $("#rigctld").disabled = tuneLock;
  $("#profile").disabled = tuneLock;

  for (const k of ["s", "po", "alc", "swr"]) setMeter($(`.meters [data-m=${k}]`), st.meters[k], ZONES[k]);

  // Power
  const p = $("#power");
  p.max = Math.round(st.power.max);
  p.disabled = !st.power.settable || tuneLock;
  $$("[data-power]").forEach((e) => (e.disabled = !st.power.settable || tuneLock));
  const w = held("power", st.power.w);
  if (document.activeElement !== p && w != null) p.value = Math.round(w);
  $("#power-val").textContent = w != null ? `${Math.round(w)} W` : "-- W";

  const tune = $("#tune");
  tune.classList.toggle("active", st.tuning);
  tune.disabled = !running || (st.tuning ? !st.tuneMine : !st.canTune || st.ptt);
  const ptt = $("#ptt");
  ptt.classList.toggle("active", st.ptt && !st.tuning);
  ptt.disabled = !running || st.tuning;
  if (tuneLock && !st.tuneMine) {
    tune.title = ptt.title = lockTitle;
  } else if (!canTx()) {
    if (!st.tuning) tune.title = t("web-tx-locked");
    if (!st.ptt) ptt.title = t("web-tx-locked");
  } else {
    tune.title = t("tune-hint");
    ptt.title = t("ptt-hint");
  }

  // Audio
  const ae = $("#audio-error");
  ae.textContent = st.audio.error || "";
  ae.hidden = !st.audio.error;
  for (const dir of ["in", "out"]) {
    const ch = st.audio[dir];
    const box = $(`.chan[data-dir=${dir}]`);
    setMeter($(".level", box), ch.level, ZONES.level);
    const r = $("input[type=range]", box);
    const v = held(`vol-${dir}`, ch.volume);
    if (document.activeElement !== r && v != null) r.value = Math.round(v * 100);
    $$("input, button", box).forEach((e) => (e.disabled = !ch.usable));
    $(".pct", box).textContent = v != null ? `${Math.round(v * 100)} %` : "-- %";
    $(".mute", box).classList.toggle("on", ch.muted);
    const n = $(".note", box);
    n.textContent = ch.note || "";
    n.hidden = !ch.note;
    n.classList.toggle("err", !!ch.note && ch.note !== t("audio-not-configured"));
  }

  const rs = $("#restart");
  rs.hidden = !st.restart;
  if (st.restart) {
    $("span", rs).textContent = t("restart-question");
    $("#restart-btn").textContent = t("restart-now");
  }

  const log = $("#log");
  const text = st.log.join("\n");
  if (log.textContent !== text) {
    const atEnd = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
    log.textContent = text;
    if (atEnd) log.scrollTop = log.scrollHeight;
  }

  if (st.msg && st.msg.id !== lastMsg) {
    if (lastMsg !== 0 || Date.now() - startTime > 2000) toast(st.msg.text, st.msg.err);
    lastMsg = st.msg.id;
  }
}
const startTime = Date.now();

// ---------------------------------------------------------------- band/mode menu

let menuFor = null;        // button whose menu is open

function bandItems() {
  return cfg.bands.flatMap((b, i) => b.enabled
    ? [{ label: b.name, title: b.recall, on: () => st.band === i, pick: () => send({ c: "band", idx: i }) }]
    : []);
}
function modeItems() {
  return cfg.modes.map((m, i) => ({
    label: m, sep: i === cfg.modesMain && i > 0, on: () => st.mode === m, pick: () => send({ c: "mode", mode: m }),
  }));
}

function openMenu(anchor, items) {
  const menu = $("#menu");
  menu.replaceChildren(...items.flatMap((it) => {
    const b = el("button", { type: "button", className: "btn", title: it.title || "",
      onclick: () => { closeMenu(); it.pick(); } }, it.label);
    b.setAttribute("role", "menuitemradio");
    b._on = it.on;
    return it.sep ? [el("div", { className: "sep" }), b] : [b];
  }));
  menu.style.setProperty("--cols", Math.min(3, items.length));
  menuFor = anchor;
  anchor.setAttribute("aria-expanded", "true");
  markMenu();
  menu.hidden = false;
  // Below the display entry; above it or clamped where there is no room.
  const r = anchor.getBoundingClientRect();
  const w = menu.offsetWidth, h = menu.offsetHeight;
  menu.style.left = `${Math.max(8, Math.min(r.left, innerWidth - w - 8))}px`;
  const below = r.bottom + 4;
  menu.style.top = `${below + h <= innerHeight - 8 ? below : Math.max(8, r.top - h - 4)}px`;
  const cur = $(".on", menu) || $(".btn", menu);
  if (cur) cur.focus({ preventScroll: true });
}
function markMenu() {
  $$("#menu .btn").forEach((b) => {
    const on = !!(b._on && b._on());
    b.classList.toggle("on", on);
    b.setAttribute("aria-checked", on);
  });
}
function closeMenu() {
  if (!menuFor) return;
  menuFor.removeAttribute("aria-expanded");
  menuFor = null;
  $("#menu").hidden = true;
}

for (const [id, items] of [["#band", bandItems], ["#mode", modeItems]]) {
  $(id).addEventListener("click", (ev) => {
    const btn = ev.currentTarget;
    if (menuFor === btn) return closeMenu();
    closeMenu();
    if (cfg && st) openMenu(btn, items());
  });
}
// Outside click, scrolling or resizing closes the menu.
document.addEventListener("pointerdown", (ev) => {
  const t = ev.target instanceof Element ? ev.target : null;
  if (menuFor && !(t && (t.closest("#menu") || t === menuFor))) closeMenu();
}, true);
addEventListener("resize", closeMenu);
addEventListener("scroll", closeMenu, true);

// ---------------------------------------------------------------- actions

function setFreq(hz) {
  hz = Math.max(0, Math.min(999999999, Math.round(hz)));
  setPending("freq", hz);
  renderFreq();
  send({ c: "freq", hz });
}
function stepFreq(delta) {
  const f = shownFreq();
  if (f != null && st.running) setFreq(f + delta);
}

// Digits: wheel or tap on the upper/lower half changes that digit.
const freqBox = $("#freq");
freqBox.addEventListener("wheel", (ev) => {
  const d = ev.target.closest(".d");
  if (!d) return;
  ev.preventDefault();
  stepFreq(Math.sign(-ev.deltaY) * 10 ** Number(d.dataset.pow));
}, { passive: false });
freqBox.addEventListener("click", (ev) => {
  const d = ev.target.closest(".d");
  if (!d) return;
  const r = d.getBoundingClientRect();
  const up = ev.clientY < r.top + r.height / 2;
  stepFreq((up ? 1 : -1) * 10 ** Number(d.dataset.pow));
});

document.addEventListener("keydown", (ev) => {
  // Esc always switches to receive; it also closes an open menu.
  if (ev.key === "Escape") closeMenu();
  if (ev.target.closest("input, select, dialog")) return;
  if (ev.key === "Escape") send({ c: "abort" });
  // ↑/↓: default step from the settings, like in the GUI.
  else if (ev.key === "ArrowUp" && cfg) { ev.preventDefault(); stepFreq(cfg.freqStep); }
  else if (ev.key === "ArrowDown" && cfg) { ev.preventDefault(); stepFreq(-cfg.freqStep); }
});

$("#vfo").addEventListener("click", () => send({ c: "vfo" }));
$("#rigctld").addEventListener("click", () => send({ c: "rigctld" }));
$("#profile").addEventListener("change", (ev) => send({ c: "profile", id: Number(ev.target.value) }));

function showLogin() {
  $("#login-err").hidden = true;
  if (!$("#login-dlg").open) $("#login-dlg").showModal();
}
function needLogin() {
  if (canTx()) return false;
  showLogin();
  return true;
}
$("#ptt").addEventListener("click", () => {
  if (st.ptt) return send({ c: "ptt", on: false });
  if (!needLogin()) send({ c: "ptt", on: true });
});
$("#tune").addEventListener("click", () => {
  if ((st.tuning && st.tuneMine) || !needLogin()) send({ c: "tune" });
});

// Power
function setPower(w) {
  w = Math.max(0, Math.min(st.power.max, Math.round(w)));
  setPending("power", w);
  $("#power").value = w;
  $("#power-val").textContent = `${w} W`;
  send({ c: "power", w });
}
$("#power").addEventListener("input", (ev) => setPower(Number(ev.target.value)));
$$("[data-power]").forEach((b) => b.addEventListener("click", () => {
  const cur = held("power", st.power.w) ?? 0;
  setPower(cur + Number(b.dataset.power));
}));

// Audio
for (const dir of ["in", "out"]) {
  const box = $(`.chan[data-dir=${dir}]`);
  const r = $("input[type=range]", box);
  const setVol = (pct) => {
    pct = Math.max(0, Math.min(100, Math.round(pct)));
    setPending(`vol-${dir}`, pct / 100);
    r.value = pct;
    $(".pct", box).textContent = `${pct} %`;
    send({ c: "volume", dir, v: pct / 100 });
  };
  r.addEventListener("input", () => setVol(Number(r.value)));
  $$("[data-vol]", box).forEach((b) => b.addEventListener("click", () => {
    const cur = (held(`vol-${dir}`, st.audio[dir].volume) ?? 0) * 100;
    setVol(cur + Number(b.dataset.vol));
  }));
  $(".mute", box).addEventListener("click", () => send({ c: "mute", dir, on: !st.audio[dir].muted }));
}

// ---------------------------------------------------------------- dialogs

$("#login-btn").addEventListener("click", () => { $("#login-err").hidden = true; $("#login-dlg").showModal(); });
$("#login-ok").addEventListener("click", (ev) => {
  ev.preventDefault();
  send({ c: "login", password: $("#password").value });
});

function parseFreq(text) {
  // Same rules as the GUI: 14.074 = MHz, 7074k = kHz, plain big number = Hz.
  const s = text.trim().toLowerCase().replace(",", ".").replace(/\s/g, "");
  const m = s.match(/^(\d+(?:\.\d*)?)(hz|k|khz|m|mhz)?$/);
  if (!m) return null;
  const v = parseFloat(m[1]);
  const unit = m[2];
  let hz;
  if (unit === "hz") hz = v;
  else if (unit === "k" || unit === "khz") hz = v * 1e3;
  else if (unit === "m" || unit === "mhz") hz = v * 1e6;
  else if (s.includes(".") || v < 1000) hz = v * 1e6;
  else if (v < 1e6) hz = v * 1e3;
  else hz = v;
  return hz > 0 && hz < 1e9 ? Math.round(hz) : null;
}
$("#freq-input-btn").addEventListener("click", () => {
  $("#freq-text").value = "";
  $("#freq-err").hidden = true;
  $("#freq-dlg").showModal();
});
$("#freq-ok").addEventListener("click", (ev) => {
  const hz = parseFreq($("#freq-text").value);
  if (hz == null) {
    ev.preventDefault();
    $("#freq-err").textContent = t("freq-invalid");
    $("#freq-err").hidden = false;
    return;
  }
  setFreq(hz);
});

// Settings: the full dialog is in settings.js (spec WEB-9).
$("#settings-btn").addEventListener("click", () => {
  if (!needLogin()) openSettings();
});
$("#restart-btn").addEventListener("click", () => send({ c: "restart_rigctld" }));

connect();
