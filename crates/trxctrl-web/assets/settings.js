// Settings dialog of the web interface: the same tabs and fields as the GUI
// dialog. Edits a copy of the settings; the server checks and saves them.
"use strict";

const BAUD_RATES = [4800, 9600, 19200, 38400, 57600, 115200];
const ENUMS = {
  theme: [["dark", "theme-dark"], ["light", "theme-light"], ["system", "theme-system"]],
  display: [["blue", "display-blue"], ["amber", "display-amber"], ["green", "display-green"], ["red", "display-red"]],
  onExit: [["ask", "on-exit-ask"], ["stop", "on-exit-stop"], ["keep", "on-exit-keep"]],
  parity: [["none", "parity-none"], ["even", "parity-even"], ["odd", "parity-odd"]],
  handshake: [["none", "handshake-none"], ["hardware", "handshake-hardware"], ["software", "handshake-software"]],
  ptt: [["RIG", "ptt-rig"], ["DTR", "DTR"], ["RTS", "RTS"], ["NONE", "ptt-none"]],
  method: [["tuner", "tune-method-tuner"], ["tone", "tune-method-tone"]],
};
// Hamlib names of the modes offered for the band start mode.
const BAND_MODES = [["USB", "USB"], ["LSB", "LSB"], ["PKTUSB", "USB-Data"], ["PKTLSB", "LSB-Data"],
  ["CW", "CW"], ["AM", "AM"], ["FM", "FM"], ["RTTY", "RTTY"]];

const S = {
  draft: null, lists: null, edit: 0, tab: "general",
  ports: null, audio: null, models: null, modelsPath: null, modelFilter: "",
  check: null, test: null, region: 1, checkTimer: 0,
};

const settingsDlg = () => document.getElementById("settings-dlg");
const prof = () => S.draft.profiles.find((p) => p.id === S.edit);

function openSettings() {
  send({ c: "settings_open" });
}

// Server answers (called from app.js)
function onSettingsMessage(type, d) {
  switch (type) {
    case "settings":
      S.lists = d;
      S.draft = d.settings;
      S.edit = S.draft.general.active_profile;
      S.check = null; S.test = null; S.modelFilter = "";
      send({ c: "ports" });
      send({ c: "audio_devices" });
      requestModels();
      renderSettings();
      if (!settingsDlg().open) settingsDlg().showModal();
      scheduleCheck(0);
      break;
    case "settings_check": S.check = d; renderFooter(); renderCmdline(); break;
    case "ports": S.ports = d; if (S.tab === "rigctld" || S.tab === "audio") renderSettings(); break;
    case "audio_devices": S.audio = d; if (S.tab === "audio") renderSettings(); break;
    case "models": S.models = d; if (S.tab === "rigctld") renderSettings(); break;
    case "test": S.test = d; if (S.tab === "rigctld") renderSettings(); break;
  }
}

function requestModels() {
  const path = prof().rigctld.path;
  if (S.modelsPath === path && S.models) return;
  S.modelsPath = path;
  S.models = null;
  send({ c: "models", path });
}

function scheduleCheck(ms = 300) {
  clearTimeout(S.checkTimer);
  S.checkTimer = setTimeout(() => send({ c: "settings_check", settings: S.draft, profile: S.edit }), ms);
}

function changed(rerender = false) {
  scheduleCheck();
  if (rerender) renderSettings();
}

// ------------------------------------------------------------ small builders

function field(labelKey, control, hintKey) {
  const row = el("div", { className: "field" });
  row.append(el("label", {}, labelKey ? t(labelKey) : ""));
  const box = el("div", { className: "ctl" });
  box.append(...[].concat(control));
  if (hintKey) box.append(el("span", { className: "hint" }, t(hintKey)));
  row.append(box);
  return row;
}
function text(obj, key, opts = {}) {
  const i = el("input", { value: obj[key] ?? "", placeholder: opts.placeholder ? t(opts.placeholder) : "" });
  if (opts.type) i.type = opts.type;
  i.addEventListener("input", () => {
    obj[key] = opts.upper ? i.value.toUpperCase() : i.value;
    if (opts.upper) i.value = obj[key];
    changed(false);
    if (opts.onChange) opts.onChange();
  });
  return i;
}
function number(obj, key, min, max, step = 1, suffix = "") {
  const i = el("input", { type: "number", min, max, step, value: obj[key] });
  i.addEventListener("change", () => {
    let v = Number(i.value);
    if (!Number.isFinite(v)) v = min;
    v = Math.min(max, Math.max(min, v));
    obj[key] = step < 1 ? v : Math.round(v);
    i.value = obj[key];
    changed(false);
  });
  return suffix ? [i, el("span", { className: "unit" }, suffix)] : i;
}
function check(obj, key, labelKey, rerender = false) {
  const l = el("label", { className: "check" });
  const i = el("input", { type: "checkbox", checked: !!obj[key] });
  i.addEventListener("change", () => { obj[key] = i.checked; changed(rerender); });
  l.append(i, el("span", {}, labelKey ? t(labelKey) : ""));
  return l;
}
// options: [[value, labelKeyOrText]]; value null = "default of the model"
function select(obj, key, options, { optional = false, rerender = false, translate = true, onChange } = {}) {
  const s = el("select");
  const opts = optional ? [[null, "rig-default"], ...options] : options;
  for (const [v, label] of opts) {
    const o = el("option", { value: v === null ? "" : String(v) }, translate || v === null ? t(label) : label);
    s.append(o);
  }
  s.value = obj[key] === null || obj[key] === undefined ? "" : String(obj[key]);
  s.addEventListener("change", () => {
    const raw = s.value;
    const orig = opts.find(([v]) => (v === null ? "" : String(v)) === raw);
    obj[key] = orig ? orig[0] : raw;
    changed(rerender);
    if (onChange) onChange();
  });
  return s;
}
function button(labelKey, onClick, { title, disabled } = {}) {
  const b = el("button", { type: "button", className: "btn", disabled: !!disabled }, t(labelKey));
  if (title) b.title = t(title);
  b.addEventListener("click", onClick);
  return b;
}

// ------------------------------------------------------------ rendering

function renderSettings() {
  const dlg = settingsDlg();
  const body = dlg.querySelector(".sbody");
  const scroll = body.scrollTop;
  dlg.querySelector("h2").textContent = t("settings-title");
  renderProfileBar();
  dlg.querySelectorAll(".stabs .tab").forEach((b) => {
    b.textContent = t(b.dataset.key);
    b.classList.toggle("active", b.dataset.tab === S.tab);
  });
  body.replaceChildren(...({
    general: tabGeneral, rigctld: tabRigctld, audio: tabAudio, tune: tabTune, bands: tabBands,
  })[S.tab]());
  body.scrollTop = scroll;
  renderFooter();
}

function renderProfileBar() {
  const bar = settingsDlg().querySelector(".pbar");
  const sel = el("select");
  for (const p of S.draft.profiles) sel.append(el("option", { value: p.id }, p.name));
  sel.value = S.edit;
  sel.addEventListener("change", () => {
    S.edit = Number(sel.value); S.test = null;
    requestModels(); renderSettings(); scheduleCheck(0);
  });
  const nextId = () => Math.max(...S.draft.profiles.map((p) => p.id)) + 1;
  const freePort = (p) => {
    const used = S.draft.profiles.filter((x) => x.id !== p.id).map((x) => x.rigctld.port);
    while (used.includes(p.rigctld.port)) p.rigctld.port++;
  };
  const add = (p) => { S.draft.profiles.push(p); freePort(p); S.edit = p.id; changed(true); };
  bar.replaceChildren(
    el("span", { className: "plabel" }, t("profile")), sel,
    button("profile-new", () => {
      const name = prompt(t("profile-name"));
      if (!name || !name.trim()) return;
      add({ ...structuredClone(S.lists.profileTemplate), id: nextId(), name: name.trim() });
    }),
    button("profile-duplicate", () => {
      const src = prof();
      const name = prompt(t("profile-name"), t("profile-copy-of").replace(/\{ ?\$name ?\}/, src.name));
      if (!name || !name.trim()) return;
      add({ ...structuredClone(src), id: nextId(), name: name.trim() });
    }),
    button("profile-rename", () => {
      const p = prof();
      const name = prompt(t("profile-name"), p.name);
      if (!name || !name.trim()) return;
      p.name = name.trim(); changed(true);
    }),
    button("profile-delete", () => {
      const p = prof();
      if (!confirm(t("profile-delete-confirm").replace(/\{ ?\$name ?\}/, p.name))) return;
      S.draft.profiles = S.draft.profiles.filter((x) => x.id !== p.id);
      if (S.draft.general.active_profile === p.id) S.draft.general.active_profile = S.draft.profiles[0].id;
      S.edit = S.draft.profiles[0].id; changed(true);
    }, { disabled: S.draft.profiles.length < 2 }),
  );
}

function renderFooter() {
  const box = settingsDlg().querySelector(".issues");
  const issues = (S.check && S.check.issues) || [];
  box.replaceChildren(...issues.slice(0, 5).map((x) => el("div", { className: x.blocking ? "err" : "warn" }, "⚠ " + x.text)));
  const blocking = issues.some((x) => x.blocking);
  document.getElementById("settings-save").disabled = blocking || !S.check;
}

function renderCmdline() {
  const c = settingsDlg().querySelector(".cmdline");
  if (c) c.textContent = (S.check && S.check.cmdline) || "";
}

// ------------------------------------------------------------ tabs

function tabGeneral() {
  const g = S.draft.general, ui = S.draft.ui, w = S.draft.web;
  const langs = S.lists.languages.map((l) => [l.code, l.name]);
  return [
    field("callsign", text(g, "callsign", { upper: true })),
    field("language", select(g, "language", langs, { translate: false, rerender: false, onChange: () => {
      // Texts of the dialog follow the chosen language only after saving.
    } })),
    field("ui-theme", select(ui, "theme", ENUMS.theme)),
    field("display-color", select(ui, "display_color", ENUMS.display)),
    // No scale here: the browser zooms by itself (Ctrl + / −).
    field("on-exit", select(g, "on_exit", ENUMS.onExit)),
    field("settings-file", el("code", {}, S.lists.file)),
    el("h3", {}, t("tui-section-web")),
    field("", check(w, "enabled", "web-enabled")),
    field("", check(w, "local_only", "local-only")),
    field("port", number(w, "port", 1, 65535)),
    field("web-password", text(w, "password", { type: "password", placeholder: "web-password-none" }), "web-login-hint"),
    field("", check(w, "trust_segment", "web-trust-segment"), "web-trust-segment-hint"),
    el("p", { className: "hint" }, t("web-restart-hint")),
  ];
}

function portSelect(obj, key) {
  const s = el("select");
  const ports = S.ports || [];
  const cur = obj[key] || "";
  s.append(el("option", { value: "" }, t("port-none")));
  let found = false;
  for (const p of ports) {
    const match = cur && (p.path === cur || p.alt.includes(cur));
    if (match) found = true;
    const o = el("option", { value: match ? cur : p.path }, (p.hint ? "★ " : "") + p.label);
    s.append(o);
  }
  if (cur && !found) s.append(el("option", { value: cur }, `${cur}  (${t("port-not-connected")})`));
  s.value = cur;
  s.addEventListener("change", () => { obj[key] = s.value; changed(); });
  return s;
}

function tabRigctld() {
  const p = prof(), r = p.rigctld;
  const out = [];
  const path = text(r, "path", { placeholder: "rigctld-path-auto" });
  path.addEventListener("change", () => { requestModels(); renderSettings(); });
  const m = S.models;
  const version = !m ? "…" : m.found ? (m.version || "") : t("rigctld-not-found");
  out.push(field("rigctld-path", [path, el("span", { className: "hint" + (m && !m.found ? " err" : "") }, version)]));

  // Model: search field + list, like the GUI combo with filter.
  const models = (m && m.models) || [];
  const cur = models.find((x) => x.id === r.model);
  const search = el("input", { placeholder: t("model-search"), value: S.modelFilter });
  const list = el("select", { size: 6, className: "models" });
  const fill = () => {
    const words = S.modelFilter.toLowerCase().split(/\s+/).filter(Boolean);
    const hits = models.filter((x) => {
      const hay = `${x.mfg} ${x.model} ${x.id}`.toLowerCase();
      return words.every((w) => hay.includes(w));
    }).slice(0, 300);
    list.replaceChildren(...hits.map((x) => el("option", { value: x.id }, `${x.mfg} ${x.model} (${x.id})`)));
    list.value = r.model;
  };
  search.addEventListener("input", () => { S.modelFilter = search.value; fill(); });
  list.addEventListener("change", () => { r.model = Number(list.value); changed(); sel.textContent = label(); });
  const label = () => {
    const c = models.find((x) => x.id === r.model);
    return c ? `${c.mfg} ${c.model} (${c.id})` : String(r.model);
  };
  const sel = el("div", { className: "selected" }, cur ? label() : String(r.model));
  fill();
  out.push(field("rig-model", [sel, search, list]));

  const refresh = button("ports-refresh", () => { S.ports = null; send({ c: "ports" }); renderSettings(); });
  out.push(field("rig-device", [portSelect(r, "rig_device"), refresh]));
  out.push(field("baud-rate", select(r, "baud_rate", BAUD_RATES.map((b) => [b, String(b)]), { optional: true, translate: false })));
  out.push(field("data-bits", select(r, "data_bits", [[7, "7"], [8, "8"]], { optional: true, translate: false })));
  out.push(field("stop-bits", select(r, "stop_bits", [[1, "1"], [2, "2"]], { optional: true, translate: false })));
  out.push(field("parity", select(r, "parity", ENUMS.parity, { optional: true })));
  out.push(field("handshake", select(r, "handshake", ENUMS.handshake, { optional: true })));
  out.push(field("ptt-type", select(r, "ptt_type", ENUMS.ptt, { rerender: true })));
  if (r.ptt_type === "DTR" || r.ptt_type === "RTS") out.push(field("ptt-device", portSelect(r, "ptt_device")));

  const local = el("label", { className: "check", title: t("local-only-hint") });
  const lc = el("input", { type: "checkbox", checked: ["127.0.0.1", "localhost", "::1"].includes(r.listen_address.trim()) });
  lc.addEventListener("change", () => { r.listen_address = lc.checked ? "127.0.0.1" : "0.0.0.0"; changed(true); });
  local.append(lc, el("span", {}, t("local-only")));
  const addr = text(r, "listen_address");
  addr.title = t("listen-hint");
  out.push(field("listen", [addr, el("span", { className: "unit" }, t("port")), number(r, "port", 1024, 65535), local]));
  out.push(field("poll-interval", number(r, "poll_interval_ms", 50, 5000, 1, "ms")));
  out.push(field("extra-conf", text(r, "extra_conf")));
  out.push(field("extra-args", text(r, "extra_args")));
  out.push(field("verbosity", number(r, "verbosity", 0, 5)));
  out.push(field("autostart", check(p, "autostart", "autostart-hint")));

  out.push(el("h3", {}, t("command-line")));
  out.push(el("pre", { className: "cmdline" }, (S.check && S.check.cmdline) || ""));

  const testing = S.test === "running";
  const tb = button("test-connection", () => {
    S.test = "running"; send({ c: "test", rigctld: r, lang: S.draft.general.language }); renderSettings();
  }, { disabled: testing });
  const res = testing ? el("span", { className: "hint" }, t("test-running"))
    : S.test ? el("span", { className: S.test.ok ? "ok" : "err" }, S.test.text) : el("span");
  out.push(el("div", { className: "testrow" }, ""));
  out[out.length - 1].append(tb, res);
  if (st && st.active && cfg && cfg.profile === p.id) out.push(el("p", { className: "hint" }, t("test-stop-first")));
  return out;
}

function tabAudio() {
  const p = prof(), a = p.audio;
  const out = [];
  const port = (S.ports || []).find((x) => p.rigctld.rig_device && (x.path === p.rigctld.rig_device || x.alt.includes(p.rigctld.rig_device)));
  const hub = port && port.hub;
  if (!S.audio) {
    out.push(el("p", { className: "hint" }, t("audio-loading")));
  } else if (S.audio.err) {
    out.push(el("p", { className: "err" }, S.audio.err));
  } else {
    const devs = S.audio.ok;
    const devSelect = (key, dir) => {
      const s = el("select");
      const cur = a[key];
      s.append(el("option", { value: "" }, t("audio-none")));
      for (const d of devs.filter((d) => d.dir === dir)) {
        const same = hub && d.hub === hub;
        const o = el("option", { value: d.name }, (same ? "★ " : "") + d.label);
        if (same) o.title = t("audio-same-hub");
        s.append(o);
      }
      if (cur && !devs.some((d) => d.name === cur)) s.append(el("option", { value: cur }, `${cur}  (${t("port-not-connected")})`));
      s.value = cur;
      s.addEventListener("change", () => { a[key] = s.value; changed(); });
      return s;
    };
    out.push(field("audio-in-device", devSelect("input_device", "in")));
    out.push(field("audio-out-device", devSelect("output_device", "out")));
    const match = (dir) => devs.find((d) => d.dir === dir && hub && d.hub === hub);
    const inp = match("in"), outp = match("out");
    out.push(field("", [
      button("ports-refresh", () => { S.audio = null; send({ c: "audio_devices" }); renderSettings(); }),
      button("audio-suggest", () => {
        if (inp) a.input_device = inp.name;
        if (outp) a.output_device = outp.name;
        changed(true);
      }, { title: "audio-suggest-hint", disabled: !inp && !outp }),
    ]));
  }
  out.push(field("audio-step", number(a, "step", 1, 25, 1, "%")));
  return out;
}

function tabTune() {
  const tn = prof().tune;
  const method = el("div", { className: "radios" });
  for (const [v, key] of ENUMS.method) {
    const l = el("label", { className: "check" });
    const i = el("input", { type: "radio", name: "tune-method", checked: tn.method === v });
    i.addEventListener("change", () => { tn.method = v; changed(); });
    l.append(i, el("span", {}, t(key)));
    method.append(l);
  }
  return [
    field("tune-method", method),
    field("tune-power", number(tn, "power", 0, 1000, 1, "W")),
    field("tune-timeout", number(tn, "timeout_s", 1, cfg ? cfg.tune.maxTimeout : 60, 1, "s")),
    field("tune-tone-freq", number(tn, "tone_freq", 100, 3000, 10, "Hz")),
    field("tune-tone-level", number(tn, "tone_level", 1, 100, 1, "%")),
    field("tune-swr-abort", number(tn, "swr_abort", 0, 10, 0.1), "tune-swr-abort-hint"),
    field("", check(tn, "restore_power", "tune-restore")),
    el("p", { className: "hint" }, t("tune-tone-later")),
  ];
}

function khz(obj, key) {
  const i = el("input", { type: "number", step: "any", value: +(obj[key] / 1000).toFixed(3) });
  i.addEventListener("change", () => { obj[key] = Math.max(0, Math.round(Number(i.value) * 1000)); changed(); });
  return i;
}

function tabBands() {
  const p = prof();
  const table = el("table", { className: "bandtable" });
  const head = el("tr");
  for (const k of ["band-active", "band-name", "band-lower", "band-upper", "band-start", "band-mode", "band-last", ""]) {
    head.append(el("th", {}, k ? t(k) : ""));
  }
  table.append(el("thead", {}), el("tbody", {}));
  table.tHead.append(head);
  p.bands.forEach((b, idx) => {
    const tr = el("tr");
    const on = el("input", { type: "checkbox", checked: b.enabled });
    on.addEventListener("change", () => { b.enabled = on.checked; changed(); });
    const last = el("td", { className: "last" });
    if (b.last) {
      last.append(el("span", {}, `${fmtHz(b.last.freq)} ${modeLabel(b.last.mode)}`));
      const x = el("button", { type: "button", className: "btn tiny", title: t("band-reset") }, "×");
      x.addEventListener("click", () => { b.last = null; changed(true); });
      last.append(x);
    } else last.append(el("span", { className: "hint" }, "–"));
    const rm = el("button", { type: "button", className: "btn tiny", title: t("band-remove") }, "×");
    rm.addEventListener("click", () => { p.bands.splice(idx, 1); changed(true); });
    const cells = [on, el("strong", {}, b.name), khz(b, "lower"), khz(b, "upper"), khz(b, "start_freq"),
      select(b, "start_mode", BAND_MODES, { translate: false }), null, rm];
    cells.forEach((c, i) => tr.append(i === 6 ? last : el("td", {}, "")));
    cells.forEach((c, i) => { if (c && i !== 6) tr.children[i].append(c); });
    table.tBodies[0].append(tr);
  });

  const name = el("input", { placeholder: t("band-new-name") });
  const addBtn = button("band-add", () => {
    const n = name.value.trim();
    if (!n || p.bands.some((b) => b.name.toLowerCase() === n.toLowerCase())) return;
    const top = Math.max(0, ...p.bands.map((b) => b.upper));
    const lower = (Math.floor(top / 1e6) + 1) * 1e6 + 1e6;
    p.bands.push({ name: n, enabled: true, lower, upper: lower + 1e6, start_freq: lower, start_mode: "USB", last: null });
    changed(true);
  });
  const sort = button("band-sort", () => { p.bands.sort((a, b) => a.lower - b.lower); changed(true); });
  const region = el("select");
  for (const r of S.lists.regions) {
    region.append(el("option", { value: r.n },
      `${t("iaru-region").replace(/\{ ?\$n ?\}/, r.n)} – ${t("iaru-region-" + r.n)}`));
  }
  region.value = S.region;
  region.addEventListener("change", () => (S.region = Number(region.value)));
  const defaults = button("band-defaults", () => {
    const r = S.lists.regions.find((x) => x.n === S.region);
    p.bands = structuredClone(r.bands); changed(true);
  });
  return [
    el("div", { className: "tablewrap" }, ""), el("div", { className: "row" }, ""), el("div", { className: "row" }, ""),
  ].map((box, i) => {
    if (i === 0) box.append(table);
    if (i === 1) box.append(name, addBtn, sort);
    if (i === 2) box.append(region, defaults);
    return box;
  });
}

// Like freq::format_freq in the core: 14.074.000
function fmtHz(hz) { return String(hz).replace(/\B(?=(\d{3})+(?!\d))/g, "."); }
function modeLabel(m) { const f = BAND_MODES.find(([v]) => v === m); return f ? f[1] : m; }

// ------------------------------------------------------------ wiring

document.addEventListener("DOMContentLoaded", () => {
  const dlg = settingsDlg();
  dlg.querySelectorAll(".stabs .tab").forEach((b) => b.addEventListener("click", () => {
    S.tab = b.dataset.tab;
    if (S.tab === "rigctld") requestModels();
    renderSettings();
  }));
  document.getElementById("settings-save").addEventListener("click", () => {
    send({ c: "settings_save", settings: S.draft });
    dlg.close();
  });
  document.getElementById("settings-cancel").addEventListener("click", () => dlg.close());
});
