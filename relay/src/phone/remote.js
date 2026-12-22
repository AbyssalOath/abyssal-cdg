// The KJ's remote: the KJ's own phone controlling the show.
//
// Served by the relay (/k/<room>) and, in Wi-Fi only mode, by the KJ's app.
// It doesn't use the room key the guests share. src/host/remote.rs in the
// app is the other end, and explains the steps:
//   1. the remote code on the laptop has a one-time pairing key ("#p=");
//      this page sends "pair" sealed with it, and the laptop asks the KJ;
//   2. allowed, the app sends this phone the remote's own key, kept here;
//   3. on every connection the page says "hello", gets a challenge, and
//      sends every command with it and a rising number.
// Sealing is the same AES-256-GCM as the guests' page (phone.js).
"use strict";

const PROTOCOL = 1;
const RELAY_PROTO = 1;
const $ = (id) => document.getElementById(id);

// ---- room, keys, what's saved ---------------------------------------------------

const ROOM = (location.pathname.split("/")[2] || "").replace(/[^A-Za-z0-9_-]/g, "");
const STORE = "abyssal-remote:" + ROOM;
const saved = (() => {
  try { const s = JSON.parse(localStorage.getItem(STORE) || "{}"); return s && typeof s === "object" ? s : {}; } catch { return {}; }
})();
function save() { try { localStorage.setItem(STORE, JSON.stringify(saved)); } catch {} }
const hash = new URLSearchParams(location.hash.slice(1));
// A new code replaces whatever this phone had.
const PAIR = hash.get("p") || "";
const LOCAL = hash.has("local");
// The pairing key isn't left in the address bar or the history.
if (location.hash) history.replaceState(null, "", location.pathname);

function b64u(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
function unb64u(s) {
  s = s.replace(/-/g, "+").replace(/_/g, "/");
  while (s.length % 4) s += "=";
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

const enc = new TextEncoder();
const dec = new TextDecoder();
// Plain http pages (Wi-Fi only mode) have no Web Crypto: gcm.js there.
const SUBTLE = !!(window.crypto && crypto.subtle);
let gcmPromise = null;
function gcm() {
  if (!gcmPromise) {
    gcmPromise = new Promise((ok, fail) => {
      const s = document.createElement("script");
      s.src = "/p/gcm.js";
      s.onload = () => (window.AbyssalGcm ? ok(window.AbyssalGcm) : fail(new Error("gcm.js")));
      s.onerror = () => { gcmPromise = null; fail(new Error("gcm.js")); };
      document.head.appendChild(s);
    });
  }
  return gcmPromise;
}
const subtleKeys = new Map();
function subtleKey(key) {
  if (!subtleKeys.has(key)) subtleKeys.set(key, crypto.subtle.importKey("raw", unb64u(key), "AES-GCM", false, ["encrypt", "decrypt"]));
  return subtleKeys.get(key);
}
async function seal(key, obj) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const aad = enc.encode(ROOM + "|g");
  const data = enc.encode(JSON.stringify(obj));
  const ct = SUBTLE
    ? new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: aad }, await subtleKey(key), data))
    : (await gcm())(unb64u(key), iv, aad).encrypt(data);
  const out = new Uint8Array(12 + ct.length);
  out.set(iv);
  out.set(ct, 12);
  return b64u(out);
}
async function open(key, sealed) {
  const raw = unb64u(sealed);
  const iv = raw.subarray(0, 12);
  const aad = enc.encode(ROOM + "|h");
  const pt = SUBTLE
    ? await crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData: aad }, await subtleKey(key), raw.subarray(12))
    : (await gcm())(unb64u(key), iv, aad).decrypt(raw.subarray(12));
  return JSON.parse(dec.decode(pt));
}

/** What this phone is, for the laptop's question. */
function device() {
  const ua = navigator.userAgent || "";
  if (/iPad/.test(ua)) return "iPad";
  if (/iPhone/.test(ua)) return "iPhone";
  if (/Android/.test(ua)) return /Mobile/.test(ua) ? "Android phone" : "Android tablet";
  return "A phone";
}

// ---- state and views --------------------------------------------------------------

const state = {
  ws: null, connected: false, hostOnline: false, ended: false, backoff: 500,
  // Pairing: the key from the code, until the app answers.
  pair: PAIR,
  // This connection's challenge and the last command's number.
  s: "", n: 0, ready: false, pongs: false,
  // What the show is doing (from the app), and the question being asked.
  show: null, confirm: null,
};
if (PAIR) { delete saved.key; save(); }

function showView(v) {
  for (const id of ["loading", "asking", "ready", "end"]) $("view-" + id).hidden = id !== v;
}
function renderStatus() {
  const st = $("status");
  let text = "Connecting…", cls = "";
  if (state.ended) text = "";
  else if (!state.connected) text = "Reconnecting…";
  else if (!state.hostOnline) text = "The laptop is offline";
  else if (state.ready) { text = "Connected"; cls = "ok"; }
  st.className = "status " + cls;
  $("status-text").textContent = text;
}
function end(text, sub) {
  state.ended = true;
  clearTimeout(state.waitTimer);
  dropSocket();
  $("end-text").textContent = text;
  $("end-sub").textContent = sub || "";
  showView("end");
  renderStatus();
}
const SCAN_AGAIN = "On the laptop: 📱 Phones, then 📲 Use my phone as a remote. Scan the code it shows.";

// ---- connection ---------------------------------------------------------------------

const OPEN_LIMIT = 8000;
const PONG_LIMIT = 10000;
const PING_EVERY = 20000;
// How long the app has to answer before this page gives up.
const ANSWER_LIMIT = 10000;

function connect() {
  if (state.ended) return;
  dropSocket();
  const proto = location.protocol === "https:" ? "wss://" : "ws://";
  let ws;
  try { ws = new WebSocket(proto + location.host + "/ws/" + ROOM + "?role=guest"); } catch { return retry(); }
  state.ws = ws;
  state.openTimer = setTimeout(() => { if (state.ws === ws) lost(); }, OPEN_LIMIT);
  ws.onopen = () => {
    if (state.ws !== ws) return;
    clearTimeout(state.openTimer);
    state.connected = true;
    state.backoff = 500;
    ping();
    renderStatus();
  };
  ws.onmessage = (e) => {
    if (state.ws !== ws) return;
    clearTimeout(state.pongTimer);
    state.pongTimer = null;
    if (e.data === "pong") { state.pongs = true; return; }
    onRelay(e.data).catch(() => {});
  };
  ws.onclose = (e) => {
    if (state.ws !== ws) return;
    if (e.code === 4001) return end("The karaoke room has closed.", "");
    if (e.code === 4003) return end("The laptop disconnected this phone.", "");
    lost();
  };
}
function dropSocket() {
  const old = state.ws;
  state.ws = null;
  clearTimeout(state.retryTimer);
  clearTimeout(state.openTimer);
  clearTimeout(state.pongTimer);
  state.pongTimer = null;
  state.connected = false;
  state.ready = false;
  state.s = "";
  if (old) try { old.close(); } catch {}
}
function lost() { dropSocket(); renderStatus(); retry(); }
function retry() {
  if (state.ended) return;
  clearTimeout(state.retryTimer);
  state.retryTimer = setTimeout(connect, state.backoff);
  state.backoff = Math.min(state.backoff * 2, 10000);
}
function reconnect() { if (!state.ended) { state.backoff = 500; connect(); renderStatus(); } }
function ping() {
  const ws = state.ws;
  if (!ws || ws.readyState !== 1) return;
  try { ws.send("ping"); } catch {}
  if (!state.pongs) return;
  clearTimeout(state.pongTimer);
  state.pongTimer = setTimeout(() => { if (state.ws === ws) reconnect(); }, PONG_LIMIT);
}
setInterval(() => { if (state.connected && !state.pongTimer && document.visibilityState === "visible") ping(); }, PING_EVERY);
document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") reconnect(); });
window.addEventListener("online", reconnect);

async function sendWith(key, obj) {
  const ws = state.ws;
  if (!ws || ws.readyState !== 1) return false;
  try { ws.send(JSON.stringify({ d: await seal(key, obj) })); return true; } catch { return false; }
}
/** A command for the show (once the connection has its challenge). */
function command(c) {
  if (!state.s || !saved.key) return false;
  state.n += 1;
  return sendWith(saved.key, { t: "cmd", s: state.s, n: state.n, c });
}

/** Waits for the app's answer, or says it didn't come. */
function expectAnswer(text, sub) {
  clearTimeout(state.waitTimer);
  state.waitTimer = setTimeout(() => end(text, sub), ANSWER_LIMIT);
}

function begin() {
  if (saved.key) {
    sendWith(saved.key, { t: "hello", v: PROTOCOL });
    expectAnswer("This phone isn't the remote any more.", SCAN_AGAIN);
  } else if (state.pair) {
    sendWith(state.pair, { t: "pair", device: device() });
    expectAnswer("That code didn't work.", "It may have been used already, or run out (it works for 5 minutes). " + SCAN_AGAIN);
  }
}

async function onRelay(text) {
  const m = JSON.parse(text);
  if (m.t === "hello") {
    if (m.proto !== RELAY_PROTO) return end("This page needs updating.", "Reload the page.");
    state.hostOnline = !!m.host;
    renderStatus();
    if (state.hostOnline) begin();
  } else if (m.t === "host") {
    state.hostOnline = !!m.on;
    state.ready = false;
    renderStatus();
    if (m.on) begin();
  } else if (m.t === "closed") {
    end("The karaoke room has closed.", "");
  } else if (m.t === "msg" && typeof m.d === "string" && !Array.isArray(m.part)) {
    // Guests' messages (sealed with the room key) can't be opened: skipped.
    let msg = null;
    for (const key of [saved.key, state.pair]) {
      if (!key) continue;
      try { msg = await open(key, m.d); break; } catch {}
    }
    if (msg) onApp(msg);
  }
}

async function onApp(m) {
  if (m.t === "pair-wait") {
    clearTimeout(state.waitTimer);
    showView("asking");
  } else if (m.t === "paired" && typeof m.key === "string") {
    saved.key = m.key;
    save();
    state.pair = "";
    begin();
  } else if (m.t === "pair-no") {
    state.pair = "";
    end("The laptop said no.", "");
  } else if (m.t === "challenge" && typeof m.s === "string") {
    clearTimeout(state.waitTimer);
    state.s = m.s;
    state.n = 0;
    if (!(await command({ do: "ready" }))) return;
    state.ready = true;
    showView("ready");
    renderStatus();
  } else if (m.t === "state") {
    state.show = m;
    renderShow();
  } else if (m.t === "old") {
    end("This page needs updating.", "Reload the page.");
  } else if (m.t === "off") {
    delete saved.key;
    save();
    end(m.why === "replaced" ? "Another phone is the remote now." : "The laptop disconnected this phone.",
      m.why === "replaced" ? "" : SCAN_AGAIN);
  }
}

// ---- the buttons ----------------------------------------------------------------

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}
/** A button's icon (drawn by phone.css) and words. */
function label(button, icon, text) {
  const i = el("span", "ic ic-" + icon);
  i.setAttribute("aria-hidden", "true");
  button.replaceChildren(i, document.createTextNode(text));
}
function signed(db) { return db > 0 ? "+" + db + " dB" : db < 0 ? "−" + -db + " dB" : "0 dB"; }

function renderShow() {
  const s = state.show;
  if (!s) return;
  const now = s.now;
  $("rm-now-label").textContent = now ? (now.paused ? "Paused" : "Singing now") : "Nobody's singing";
  // The next singer is the first with a song (the rest have none yet).
  const next = s.up.find((u) => u.title && !u.away);
  $("rm-now-name").textContent = now ? now.name : (next ? "Next: " + next.name : "");
  $("rm-now-song").textContent = now ? now.title + (now.artist ? " · " + now.artist : "")
    : s.countdown != null ? "Starting by itself in " + s.countdown + " s" : "";
  $("rm-pause").hidden = !now;
  $("rm-stop").hidden = !now;
  $("rm-pause").parentElement.hidden = !now;
  if (now && now.paused) label($("rm-pause"), "play", "Resume");
  else label($("rm-pause"), "pause", "Pause");
  label($("rm-stop"), "stop", "Stop");
  if (now) label($("rm-next"), "next", "Next singer");
  else label($("rm-next"), "play", "Start next singer");
  $("rm-next").disabled = !now && !s.can_start;
  $("rm-vol").textContent = s.volume + "%";
  $("rm-vol-down").disabled = s.volume <= 0;
  $("rm-vol-up").disabled = s.volume >= 150;
  $("rm-song-row").hidden = s.song_db == null;
  if (s.song_db != null) {
    $("rm-db").textContent = signed(s.song_db);
    $("rm-db-down").disabled = s.song_db <= -s.max_db;
    $("rm-db-up").disabled = s.song_db >= s.max_db;
  }
  $("rm-music").textContent = s.music ? "🎵 Music between singers: on" : "🎵 Music between singers: off";
  $("rm-music").classList.toggle("primary", s.music);
  renderPads(s.pads || []);
  const list = $("rm-up");
  list.textContent = "";
  $("rm-up-none").hidden = s.up.length > 0;
  // Only singers with a song are in the rotation, so only they move
  // (they come first).
  const inLine = s.up.filter((u) => u.title).length;
  s.up.forEach((u, i) => {
    const li = el("li", u.away ? "away" : "");
    const who = el("div");
    who.appendChild(el("div", "who", (i + 1) + ". " + u.name + (u.away ? " (on a break)" : "")));
    who.appendChild(el("div", "song", u.title ? u.title + (u.artist ? " · " + u.artist : "") : "No song yet"));
    li.appendChild(who);
    if (i >= inLine) { list.appendChild(li); return; }
    const upB = el("button", "", "↑");
    upB.setAttribute("aria-label", "Move " + u.name + " up");
    upB.disabled = i === 0;
    upB.onclick = () => command({ do: "move", singer: u.id, up: true });
    const downB = el("button", "", "↓");
    downB.setAttribute("aria-label", "Move " + u.name + " down");
    downB.disabled = i === inLine - 1;
    downB.onclick = () => command({ do: "move", singer: u.id, up: false });
    li.append(upB, downB);
    list.appendChild(li);
  });
}

/** The sound board's pads (made again only when they change, so a tap
 * isn't lost to a redraw). */
function renderPads(pads) {
  $("rm-board").hidden = pads.length === 0;
  const key = JSON.stringify(pads);
  if (state.padsKey === key) return;
  state.padsKey = key;
  const box = $("rm-pads");
  box.textContent = "";
  for (const p of pads) {
    const b = el("button", "big", p.name);
    b.onclick = () => command({ do: "pad", id: p.id });
    box.appendChild(b);
  }
}
$("rm-pads-stop").onclick = () => command({ do: "pads-stop" });

/** Asks first: a tap in a pocket mustn't end someone's song. */
function ask(text, icon, yes, then) {
  $("rm-confirm-text").textContent = text;
  label($("rm-confirm-yes"), icon, yes);
  state.confirm = then;
  $("rm-confirm").hidden = false;
  clearTimeout(state.confirmTimer);
  state.confirmTimer = setTimeout(closeAsk, 10000);
}
function closeAsk() { $("rm-confirm").hidden = true; state.confirm = null; }
$("rm-confirm-yes").onclick = () => { const f = state.confirm; closeAsk(); if (f) f(); };
$("rm-confirm-no").onclick = closeAsk;
$("rm-confirm").onclick = (e) => { if (e.target === $("rm-confirm")) closeAsk(); };

$("rm-pause").onclick = () => {
  const now = state.show && state.show.now;
  if (now) command({ do: now.paused ? "resume" : "pause" });
};
$("rm-stop").onclick = () => {
  const now = state.show && state.show.now;
  if (now) ask("Stop " + now.name + "'s song?", "stop", "Yes, stop it", () => command({ do: "stop" }));
};
$("rm-next").onclick = () => {
  const now = state.show && state.show.now;
  if (now) ask("End " + now.name + "'s song and start the next singer?", "next", "Yes, next singer", () => command({ do: "next" }));
  else command({ do: "next" });
};
function nudge(field, by, lo, hi, send) {
  const s = state.show;
  if (!s || s[field] == null) return;
  // Shown at once; the app's answer puts it right if it differs.
  s[field] = Math.max(lo, Math.min(hi, s[field] + by));
  renderShow();
  send(s[field]);
}
$("rm-vol-down").onclick = () => nudge("volume", -5, 0, 150, (v) => command({ do: "volume", v }));
$("rm-vol-up").onclick = () => nudge("volume", 5, 0, 150, (v) => command({ do: "volume", v }));
$("rm-db-down").onclick = () => nudge("song_db", -1, -state.show.max_db, state.show.max_db, (db) => command({ do: "song-db", db }));
$("rm-db-up").onclick = () => nudge("song_db", 1, -state.show.max_db, state.show.max_db, (db) => command({ do: "song-db", db }));
$("rm-music").onclick = () => { if (state.show) command({ do: "music", on: !state.show.music }); };

// ---- start --------------------------------------------------------------------------

function start() {
  if (!ROOM || !window.crypto || !crypto.getRandomValues || (!SUBTLE && !LOCAL && !saved.local)) {
    return end("This link isn't complete.", SCAN_AGAIN);
  }
  if (LOCAL) { saved.local = true; save(); }
  if (!saved.key && !state.pair) return end("Scan the remote code on the laptop.", SCAN_AGAIN);
  if (!SUBTLE) gcm().catch(() => {});
  showView("loading");
  renderStatus();
  connect();
}
start();
