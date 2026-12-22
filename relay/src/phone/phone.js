// The phone page for Abyssal karaoke rooms: join with a name, find songs,
// request them, and see the line-up.
//
// Everything sent to and from the KJ's app is encrypted here with the room
// key from the QR link (after "#", which the browser never sends to the
// server). The relay only passes the encrypted text along.
//
// In Wi-Fi only mode the KJ's app serves this page itself, over plain http,
// where browsers don't allow Web Crypto: there the same sealing is done by
// gcm.js (src/host/e2e.rs in the app explains). The message
// format is src/host/protocol.rs in Abyssal CDG Creator; keep the two in
// step (PROTOCOL below is its VERSION).
//
// Works through outages: the song list is saved on the phone, so search
// keeps working, and requests made while disconnected wait in an outbox
// and are sent (once) when the connection is back.
"use strict";

const PROTOCOL = 1;
const RELAY_PROTO = 1;
const $ = (id) => document.getElementById(id);

// ---- room, key and what's saved on this phone -------------------------------

const ROOM = (location.pathname.split("/")[2] || "").replace(/[^A-Za-z0-9_-]/g, "");
const STORE = "abyssal:" + ROOM;
// A room's QR code can stay on the tables for weeks, so the phone keeps
// who it is there (its token, which the KJ's app checks) for as long as
// it keeps coming back. `at` is the last visit: until 0.4.1 it was the
// first, and phones forgot their guest a day and a half after first
// joining, even mid-night.
const FORGET_AFTER = 60 * 24 * 3600 * 1000;
// Requests still waiting to send from an earlier night aren't sent now.
const OUTBOX_STALE = 12 * 3600 * 1000;
// (Defined before loadSaved runs, just below.)
const saved = loadSaved();
const hashParams = new URLSearchParams(location.hash.slice(1));
const hashKey = hashParams.get("k");
if (hashKey) saved.key = hashKey;
if (hashParams.has("local")) saved.local = true;
saveSaved();
// Wi-Fi only mode (the link says "#local"): the KJ's app serves this page
// itself, over plain http. Since 0.5.5 its link has the key too; a code
// printed before that hasn't.
const OLD_CODE = !!saved.local && !saved.key && location.protocol === "http:";

function loadSaved() {
  try {
    const s = JSON.parse(localStorage.getItem(STORE) || "{}");
    if (!s || typeof s !== "object") return {};
    const idle = s.at ? Date.now() - s.at : 0;
    if (idle > FORGET_AFTER) return {};
    if (idle > OUTBOX_STALE) delete s.outbox;
    return s;
  } catch { return {}; }
}
function saveSaved() {
  saved.at = Date.now();
  try { localStorage.setItem(STORE, JSON.stringify(saved)); } catch {}
}

// ---- base64url and the room key ---------------------------------------------

function b64u(bytes) {
  let s = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) s += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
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
// Plain http pages (Wi-Fi only mode) have no Web Crypto. There the same
// AES-GCM comes from gcm.js (noble-ciphers), loaded only then.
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
let keyPromise = null;
function roomKey() {
  if (!keyPromise) {
    keyPromise = crypto.subtle.importKey("raw", unb64u(saved.key || ""), "AES-GCM", false, ["encrypt", "decrypt"]);
  }
  return keyPromise;
}
async function seal(obj) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const aad = enc.encode(ROOM + "|g");
  const data = enc.encode(JSON.stringify(obj));
  const ct = SUBTLE
    ? new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: aad }, await roomKey(), data))
    : (await gcm())(unb64u(saved.key || ""), iv, aad).encrypt(data);
  const out = new Uint8Array(12 + ct.length);
  out.set(iv);
  out.set(ct, 12);
  return b64u(out);
}
async function open(sealed) {
  const raw = unb64u(sealed);
  const iv = raw.subarray(0, 12);
  const aad = enc.encode(ROOM + "|h");
  const pt = SUBTLE
    ? await crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData: aad }, await roomKey(), raw.subarray(12))
    : (await gcm())(unb64u(saved.key || ""), iv, aad).decrypt(raw.subarray(12));
  return JSON.parse(dec.decode(pt));
}

// ---- search (the same folding as the app's search.rs) ------------------------

const LOOKALIKES = {
  "а": "a", "в": "b", "с": "c", "е": "e", "ё": "e", "һ": "h", "і": "i", "ї": "i", "ј": "j", "к": "k",
  "м": "m", "н": "h", "о": "o", "р": "p", "ѕ": "s", "т": "t", "у": "y", "х": "x", "ԁ": "d", "ԛ": "q",
  "ԝ": "w", "α": "a", "β": "b", "ε": "e", "ι": "i", "κ": "k", "ν": "v", "ο": "o", "ρ": "p", "τ": "t",
  "υ": "u", "χ": "x",
};
function normalize(text) {
  let out = "";
  for (const ch of text.normalize("NFKD")) {
    if (/\p{M}/u.test(ch)) continue;
    for (let c of ch.toLowerCase()) {
      c = LOOKALIKES[c] || c;
      if (c === "&") out += " and ";
      else if (c === "'" || c === "’" || c === "`") continue;
      else if (/[\p{L}\p{N}]/u.test(c)) out += c;
      else out += " ";
    }
  }
  return out.split(/\s+/).filter(Boolean).map((w) => (w === "ft" || w === "featuring" ? "feat" : w)).join(" ");
}
function songKey(s) {
  let k = normalize(s.a) + " " + normalize(s.t);
  if (s.d) k += " " + normalize(s.d) + " " + normalize(s.d).replace(/ /g, "");
  return k;
}
function search(q) {
  q = q.trim();
  if (!q) return [];
  const num = /^#?\d+$/.test(q) ? parseInt(q.replace("#", ""), 10) : null;
  const words = normalize(q).split(" ").filter(Boolean);
  const hits = [];
  for (const s of library.songs) {
    if (num !== null && s.n === num) { hits.push([0, s]); continue; }
    if (!words.length) continue;
    let ok = true, prefix = true;
    for (const w of words) {
      if (!s.k.includes(w)) { ok = false; break; }
      if (!s.k.split(" ").some((kw) => kw.startsWith(w))) prefix = false;
    }
    if (ok) hits.push([prefix ? 1 : 2, s]);
  }
  hits.sort((x, y) => x[0] - y[0] || x[1].sa.localeCompare(y[1].sa) || x[1].st.localeCompare(y[1].st));
  return hits.slice(0, 150).map((h) => h[1]);
}

// ---- the saved song list (IndexedDB) ----------------------------------------

const library = { ver: null, songs: [], byNum: new Map(), groups: { byKey: new Map(), letters: new Map() } };
function db() {
  return new Promise((resolve, reject) => {
    const r = indexedDB.open("abyssal-songs", 1);
    r.onupgradeneeded = () => r.result.createObjectStore("lists");
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
async function loadLibrary() {
  try {
    const d = await db();
    const v = await new Promise((res, rej) => {
      const r = d.transaction("lists").objectStore("lists").get(ROOM);
      r.onsuccess = () => res(r.result);
      r.onerror = () => rej(r.error);
    });
    if (v && v.ver && typeof v.tsv === "string") setLibrary(v.ver, v.tsv);
  } catch {}
}
async function storeLibrary(ver, tsv) {
  try {
    const d = await db();
    d.transaction("lists", "readwrite").objectStore("lists").put({ ver, tsv, at: Date.now() }, ROOM);
  } catch {}
}
function setLibrary(ver, tsv) {
  const songs = [];
  const byNum = new Map();
  for (const line of tsv.split("\n")) {
    if (!line) continue;
    const [n, a, t, d] = line.split("\t");
    const s = { n: parseInt(n, 10), a: a || "", t: t || "", d: d || "" };
    s.k = songKey(s);
    s.sa = normalize(s.a.replace(/^the /i, ""));
    s.st = normalize(s.t);
    songs.push(s);
    byNum.set(s.n, s);
  }
  library.ver = ver;
  library.songs = songs;
  library.byNum = byNum;
  library.groups = groupArtists(songs);
  renderResults();
}
async function gunzip(bytes) {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
  return await new Response(stream).text();
}

// ---- the outbox -------------------------------------------------------------

// Requests are kept (and shown as "waiting to send") until the app answers.
// Each has its own ID, so a retry after a dropped connection is never
// applied twice.
saved.outbox = Array.isArray(saved.outbox) ? saved.outbox : [];
let seq = 0;
function newId() {
  return Date.now().toString(36) + "-" + (seq++).toString(36) + "-" + Math.random().toString(36).slice(2, 7);
}
function request(msg) {
  msg.r = newId();
  saved.outbox.push(msg);
  saveSaved();
  flushOutbox();
  renderMine();
  return msg.r;
}
let inFlight = new Set();
async function flushOutbox() {
  if (!canRequest()) return;
  for (const m of saved.outbox) {
    if (inFlight.has(m.r)) continue;
    inFlight.add(m.r);
    await send(m);
  }
}
function canRequest() {
  return state.connected && state.hostOnline && state.joined && !state.pending;
}

// ---- connection -------------------------------------------------------------

const state = {
  ws: null, connected: false, hostOnline: false, joined: false, pending: false,
  name: saved.name || "", rotation: null, you: null, ended: false, backoff: 500,
  parts: [], everConnected: false, paused: false, guests: [],
  // Let in at least once; when the connection went (0: it's fine); whether
  // this server answers pings.
  wasIn: false, lostAt: 0, pongs: false,
  // They said the name they gave is theirs ("That's me!").
  me: false,
  // The KJ is being asked for this guest's songs from other nights.
  askedBefore: false,
};

// How long to wait: for a connection to open; for a "ping" to be answered;
// and for the same when the page has just come back to the screen. (The
// answer waits behind whatever is arriving, and a part of the song list can
// take seconds on a weak signal: too short would drop a good connection.)
const OPEN_LIMIT = 8000;
const PONG_LIMIT = 10000;
const PONG_LIMIT_BACK = 3000;
const PING_EVERY = 20000;
// Hidden longer than this, the connection isn't trusted: it's replaced.
const HIDDEN_LIMIT = 5000;
// A gap shorter than this doesn't get the banner, only the status.
const BANNER_AFTER = 4000;

function connect() {
  if (state.ended) return;
  dropSocket();
  const proto = location.protocol === "https:" ? "wss://" : "ws://";
  let ws;
  try {
    ws = new WebSocket(proto + location.host + "/ws/" + ROOM + "?role=guest");
  } catch { return retry(); }
  state.ws = ws;
  // Only the current connection counts: one that was given up on may still
  // open, close or deliver something later.
  state.openTimer = setTimeout(() => { if (state.ws === ws) lost(); }, OPEN_LIMIT);
  ws.onopen = () => {
    if (state.ws !== ws) return;
    clearTimeout(state.openTimer);
    state.connected = true;
    state.backoff = 500;
    state.everConnected = true;
    state.lostAt = 0;
    ping(PONG_LIMIT);
    renderStatus();
  };
  ws.onmessage = (e) => {
    if (state.ws !== ws) return;
    // Anything at all shows the connection works.
    clearTimeout(state.pongTimer);
    state.pongTimer = null;
    if (e.data === "pong") { state.pongs = true; return; }
    onRelay(e.data).catch(() => {});
  };
  ws.onclose = (e) => {
    if (state.ws !== ws) return;
    if (e.code === 4001) return end("This karaoke room has closed.", "Scan the new QR code if there is one.");
    if (e.code === 4003) return end("The KJ removed you from the room.", "");
    lost();
  };
}
/** Lets go of the current connection, whatever state it's in. */
function dropSocket() {
  const old = state.ws;
  state.ws = null;
  clearTimeout(state.retryTimer);
  clearTimeout(state.openTimer);
  clearTimeout(state.pongTimer);
  state.pongTimer = null;
  if (state.connected) state.lostAt = Date.now();
  state.connected = false;
  state.joined = false;
  state.parts = [];
  inFlight = new Set();
  if (old) try { old.close(); } catch {}
}
function lost() {
  dropSocket();
  renderStatus();
  retry();
}
function retry() {
  if (state.ended) return;
  clearTimeout(state.retryTimer);
  state.retryTimer = setTimeout(connect, state.backoff);
  state.backoff = Math.min(state.backoff * 2, 10000);
}
/** A new connection now, without waiting for the next try. */
function reconnect() {
  if (state.ended) return;
  state.backoff = 500;
  connect();
  renderStatus();
}

// A phone that slept, or changed networks, can lose its connection without
// the page ever being told: it still looks open, but nothing arrives and
// what's sent goes nowhere. So the page asks ("ping"; the relay and
// local.rs answer "pong"), and gives up on a connection that's silent.
function ping(limit) {
  const ws = state.ws;
  if (!ws || ws.readyState !== 1) return;
  try { ws.send("ping"); } catch {}
  // A server that has never answered one doesn't know how to.
  if (!state.pongs) return;
  clearTimeout(state.pongTimer);
  state.pongTimer = setTimeout(() => { if (state.ws === ws) reconnect(); }, limit);
}
setInterval(() => {
  if (state.connected && !state.pongTimer && document.visibilityState === "visible") ping(PONG_LIMIT);
}, PING_EVERY);

let hiddenAt = document.visibilityState === "hidden" ? Date.now() : 0;
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState !== "visible") {
    hiddenAt = Date.now();
    // Timers stop with the page: one left running would go off on return.
    clearTimeout(state.pongTimer);
    state.pongTimer = null;
    return;
  }
  const away = hiddenAt ? Date.now() - hiddenAt : 0;
  hiddenAt = 0;
  if (!state.connected || away > HIDDEN_LIMIT) reconnect();
  else ping(PONG_LIMIT_BACK);
});
// Brought back whole from the browser's back/forward cache.
window.addEventListener("pageshow", (e) => { if (e.persisted) reconnect(); });
// Back on a network, maybe a different one.
window.addEventListener("online", reconnect);

async function send(obj) {
  const ws = state.ws;
  if (!ws || ws.readyState !== 1) return false;
  try { ws.send(JSON.stringify({ d: await seal(obj) })); return true; } catch { return false; }
}

async function onRelay(text) {
  const m = JSON.parse(text);
  if (m.t === "hello") {
    if (m.proto !== RELAY_PROTO) return end("This page needs updating.", "Reload the page. If it keeps happening, tell the KJ.");
    state.hostOnline = !!m.host;
    renderStatus();
    if (state.hostOnline) hello();
  } else if (m.t === "host") {
    state.hostOnline = !!m.on;
    if (!m.on) { state.joined = false; inFlight = new Set(); }
    renderStatus();
    if (m.on) hello();
  } else if (m.t === "closed") {
    end("This karaoke room has closed.", "Scan the new QR code if there is one.");
  } else if (m.t === "slow") {
    toast("Slow down a little and try again.");
  } else if (m.t === "msg" && typeof m.d === "string") {
    let sealed = m.d;
    if (Array.isArray(m.part)) {
      const [i, n] = m.part;
      if (i === 0) state.parts = [];
      state.parts.push(m.d);
      if (i < n - 1) return;
      sealed = state.parts.join("");
      state.parts = [];
    }
    let msg;
    try { msg = await open(sealed); } catch { return; }
    onApp(msg);
  }
}

function hello() {
  if (saved.token) send({ t: "hello", v: PROTOCOL, token: saved.token });
  else if (state.name) helloAs(state.name);
  else showView("join");
}
// A new guest. `pick`: this page can ask for another name if that one is
// taken ("name-in-use"); `me`: they said that's them. (An older app gives
// them a number instead.)
function helloAs(name) {
  send({ t: "hello", v: PROTOCOL, name, pick: true, me: state.me || undefined });
}

function askLibrary() {
  send({ t: "library", have: library.ver || undefined, gzip: typeof DecompressionStream === "function" });
}

async function onApp(m) {
  switch (m.t) {
    case "welcome":
      if (m.token) { saved.token = m.token; }
      // Someone here already has that name: they were given a number.
      if (m.token && state.name && m.name.startsWith(state.name + " ")) {
        toast(state.me
          ? "You're in! We asked the KJ if you're really " + state.name + "."
          : state.name + " is taken, so you're " + m.name + " tonight.", 8000);
      }
      state.me = false;
      if (naming === "join") closeNaming();
      saved.name = state.name = m.name;
      saveSaved();
      state.joined = true;
      state.pending = !!m.pending;
      if (!state.pending) state.wasIn = true;
      $("room").textContent = m.room || "Karaoke";
      document.title = (m.room || "Karaoke") + " - requests";
      showView("app");
      renderStatus();
      if (!library.songs.length || !state.askedLibrary) { state.askedLibrary = true; askLibrary(); }
      flushOutbox();
      break;
    case "name-in-use":
      nameInUse(m);
      break;
    case "refused":
      onRefused(m.why);
      break;
    case "rotation":
      state.rotation = m;
      state.paused = !!m.paused;
      state.ask = !!m.ask;
      state.askLink = webLink(m.ask_link);
      state.tipLink = webLink(m.tip_link);
      state.tipLabel = typeof m.tip_label === "string" && m.tip_label.trim() ? m.tip_label.trim().slice(0, 30) : "Tip the KJ";
      renderTip();
      renderLine();
      renderStatus();
      renderAsk();
      syncPhoto();
      renderPhoto();
      renderResults();
      break;
    case "guests":
      state.guests = m.list || [];
      renderMine();
      renderSheetWith();
      break;
    case "you":
      duetNews(state.you, m);
      // (The KJ's yes comes a moment before the songs do.)
      if (m.before === "asked") state.askedBefore = true;
      if (state.askedBefore && (m.again || []).length) {
        state.askedBefore = false;
        toast("The KJ said yes! Your songs from before are under Songs.", 6000);
      }
      state.you = m;
      renderNaming();
      undoNow();
      checkAdded();
      checkInvites();
      $("away").checked = !!m.away;
      renderMine();
      renderLine();
      renderResults();
      renderSheetStar();
      syncPhoto();
      renderPhoto();
      break;
    case "ack":
      onAck(m);
      break;
    case "library":
      try {
        const tsv = m.gzip ? await gunzip(unb64u(m.songs)) : m.songs;
        setLibrary(m.ver, tsv);
        storeLibrary(m.ver, tsv);
      } catch { toast("Couldn't read the song list. Try reloading the page."); }
      break;
    case "library-same":
      break;
    case "library-changed":
      if (m.ver !== library.ver) setTimeout(askLibrary, Math.random() * 5000);
      break;
    case "bye":
      if (m.why === "declined") end("The KJ didn't let this phone in.", "Ask the KJ if you think that's a mistake.");
      else end("The KJ removed you from the room.", "");
      break;
  }
}

function onRefused(why) {
  switch (why) {
    case "version":
      return end("The KJ's app and this page don't match.", "Reload the page. If it still happens, the KJ needs to update Abyssal.");
    case "kicked":
      return end("The KJ removed you from the room.", "");
    case "declined":
      return end("The KJ didn't let this phone in.", "");
    case "not-joined":
      // The room was reopened (or our token is from another night): join again.
      delete saved.token;
      saveSaved();
      if (state.name) helloAs(state.name);
      else showView("join");
      return;
    case "name-taken":
      delete saved.token;
      state.name = "";
      saveSaved();
      showView("join");
      return joinError("Someone already has that name. Try adding an initial.");
    case "bad-name":
      state.name = "";
      showView("join");
      return joinError("Please type a name.");
    case "full":
      showView("join");
      return joinError("The room isn't taking more guests right now.");
  }
}

const WHY_TEXT = {
  paused: "The KJ has paused song requests for now.",
  "no-such-song": "That song isn't in the list any more.",
  "not-yours": "That song isn't in your list any more.",
  "queue-full": "Your list is full. Sing one first!",
  slow: "That's a lot of songs at once. Try again in a moment.",
  pending: "The KJ hasn't let you in yet.",
  "not-joined": "Not connected yet. It'll be sent when you're back.",
  "name-taken": "Someone else has your name now. Ask the KJ.",
  "asks-off": "The KJ isn't taking requests for other songs right now.",
  "empty-ask": "Type an artist or a title.",
  "photos-off": "The KJ isn't taking photos right now.",
  "photo-blocked": "The KJ took your photo off.",
  "bad-photo": "That photo didn't work. Try another one.",
  "duets-off": "The KJ turned off asking people to sing together.",
  "no-such-guest": "They're not in the room any more.",
  "said-no": "They already said no to this one.",
  "too-many-invites": "You've already asked two people. Wait for an answer first.",
  "invite-gone": "That song isn't waiting for you any more.",
  "too-many-stars": "That's as many favorites as you can have. Take another song off them first.",
};
function onAck(m) {
  const i = saved.outbox.findIndex((x) => x.r === m.r);
  if (i < 0) return;
  const req = saved.outbox[i];
  inFlight.delete(m.r);
  if (!m.ok && (m.why === "not-joined" || m.why === "pending")) {
    // Kept: sent again once we're in.
    return;
  }
  saved.outbox.splice(i, 1);
  saveSaved();
  // Refused after "Oops": nothing to take off.
  if (m.r === undoReq) { if (!m.ok) undoSong = null; undoReq = null; }
  if (req.t === "queue" && doneAck(m)) { /* shown on the sheet */ }
  else if (req.t === "rename") renameAck(m, req);
  else if (req.t === "before") toast(m.ok ? "We asked the KJ. Your songs show up here when they say yes." : "That didn't work. Ask the KJ.", 6000);
  else if (!m.ok) toast(WHY_TEXT[m.why] || "The KJ's app said no to that.");
  else if (req.t === "queue") toast(m.why ? "Added to your songs. " + WHY_TEXT[m.why] : "Added to your songs.");
  else if (req.t === "duet") toast(req.with ? "We asked " + guestName(req.with) + "." : "OK, it's just you on that one.");
  else if (req.t === "ask") toast("Sent to the KJ. Thanks!");
  else if (req.t === "photo" && !req.quiet) toast(req.jpeg ? "Photo added." : "Photo removed.");
  // A photo the app can't use (or the KJ removed) isn't offered again.
  if (req.t === "photo" && !m.ok && req.jpeg && (m.why === "bad-photo" || m.why === "photo-blocked")) setSavedPhoto("");
  if (req.t === "star") {
    // Applied now, so the star doesn't flicker off until the app's list
    // (which follows) arrives.
    if (m.ok && state.you) {
      const list = (state.you.stars || []).filter((n) => n !== req.song);
      if (req.on) list.unshift(req.song);
      state.you.stars = list;
    }
    renderSheetStar();
  }
  renderPhoto();
  renderMine();
  renderResults();
}

function end(text, sub) {
  state.ended = true;
  dropSocket();
  $("end-text").textContent = text;
  $("end-sub").textContent = sub || "";
  showView("end");
  renderStatus();
}

// ---- views ------------------------------------------------------------------

function showView(v) {
  for (const id of ["loading", "join", "app", "end"]) $("view-" + id).hidden = id !== v;
  $("tabs").hidden = v !== "app";
  $("pending").hidden = !state.pending;
  if (v === "join") setTimeout(() => $("join-name").focus(), 50);
}

function joinError(t) {
  $("join-error").textContent = t;
  $("join-error").hidden = false;
}

function renderStatus() {
  const el = $("status");
  let text, cls;
  if (state.ended) { text = "Closed"; cls = "bad"; }
  else if (!state.connected) { text = state.everConnected ? "Reconnecting…" : "Connecting…"; cls = "bad"; }
  else if (!state.hostOnline) { text = "KJ offline"; cls = ""; }
  else if (state.pending) { text = "Waiting for the KJ"; cls = ""; }
  else { text = "Connected"; cls = "ok"; }
  el.className = "status " + cls;
  renderCheer();
  $("status-text").textContent = text;
  const banner = $("banner");
  let b = "";
  if (!state.ended && state.joined !== null) {
    // Coming back from sleep takes a moment: not worth a banner.
    const blip = state.lostAt ? BANNER_AFTER - (Date.now() - state.lostAt) : 0;
    clearTimeout(state.bannerTimer);
    if (!state.connected && blip > 0) {
      state.bannerTimer = setTimeout(renderStatus, blip + 50);
    } else if (state.everConnected && (!state.connected || !state.hostOnline)) {
      b = "Requests paused: we'll send yours when we're back. In a hurry? Use “Show the KJ” on a song.";
    } else if (state.paused) {
      b = "The KJ has paused song requests for now.";
    }
  }
  banner.textContent = b;
  banner.hidden = !b;
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}
function songRow(n, title, artist) {
  const li = el("li");
  li.append(el("span", "num", "#" + n));
  const w = el("div", "what");
  w.append(el("div", "t", title), el("div", "a", artist));
  li.append(w);
  return li;
}

function mineNumbers() {
  const s = new Set();
  for (const x of (state.you && state.you.songs) || []) s.add(x.number);
  for (const x of saved.outbox) if (x.t === "queue") s.add(x.song);
  return s;
}

let lastQuery = "";
function renderResults() {
  const list = $("results");
  const q = $("search").value;
  const y = window.scrollY;
  const sameSearch = q === lastQuery;
  lastQuery = q;
  list.replaceChildren();
  const status = $("lib-status");
  const browsing = !q.trim();
  $("browse").hidden = !browsing || !library.songs.length;
  list.hidden = browsing;
  if (!library.songs.length) {
    status.textContent = library.ver
      ? "No songs yet: the host is still setting up."
      : state.connected ? "Getting the song list…" : "The song list arrives once you're connected.";
    return;
  }
  if (browsing) {
    status.textContent = count(library.songs.length, "song") + " by " +
      count(library.groups.byKey.size, "artist") + ". Search, scroll the artists, or pick a letter.";
    return renderBrowse();
  }
  const hits = search(q);
  if (!hits.length) status.textContent = "No songs match.";
  else status.textContent = hits.length >= 150 ? "Showing the first 150. Type more to narrow it down." : "";
  const mine = mineNumbers();
  const stars = new Set(starredList());
  for (const s of hits) {
    const li = songRow(s.n, s.t, s.a);
    li.classList.add("song");
    markSong(li, s, mine, stars);
    li.addEventListener("click", () => openSheet(s));
    list.append(li);
  }
  // A line-up update while reading results: stay put.
  if (sameSearch) keepScroll(y);
}

function count(n, what) {
  return n.toLocaleString() + " " + what + (n === 1 ? "" : "s");
}

// ---- browsing by artist ------------------------------------------------------

// Artists grouped the way search folds names (so "TOTO" and "Toto" are one)
// and sorted like the songbook ("The Who" under W), by first letter. One
// letter's artists are shown at a time, which keeps the page quick on an
// old phone with a 50,000-song list.
const LETTERS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ", "#"];
function letterOf(sa) {
  const c = sa.charAt(0);
  return c >= "a" && c <= "z" ? c.toUpperCase() : "#";
}
function groupArtists(songs) {
  const byKey = new Map();
  for (const s of songs) {
    let a = byKey.get(s.sa);
    if (!a) {
      a = { key: s.sa, name: s.a.trim() || "Unknown artist", songs: [] };
      byKey.set(s.sa, a);
    }
    a.songs.push(s);
  }
  const artists = [...byKey.values()].sort((x, y) => x.key.localeCompare(y.key) || x.name.localeCompare(y.name));
  const letters = new Map();
  for (const a of artists) {
    a.songs.sort((x, y) => x.st.localeCompare(y.st) || x.n - y.n);
    const l = letterOf(a.key);
    if (!letters.has(l)) letters.set(l, []);
    letters.get(l).push(a);
  }
  return { byKey, letters };
}

// Where the guest is: a letter, and maybe one artist. Opening an artist
// adds a history entry, so the phone's Back button returns to the list.
// letter null: every artist, A to Z, added to the page as it scrolls.
const browse = { letter: null, artist: null, scroll: 0, shown: 0 };
const BROWSE_CHUNK = 200;
// What the artist list on the page shows (see renderBrowse).
let browseView = "";
// The starred list, shown like an artist's songs (no artist's key can be
// this: keys are folded to letters and digits).
const STARRED = "★";
// Popular tonight, popular here (over all nights) and the songs this guest
// sang before, shown the same way.
const POPULAR = "🔥";
const HERE = "🏠";
const AGAIN = "🎤";
function hereSongs() {
  const r = state.rotation;
  return ((r && r.popular_here) || []).map((n) => library.byNum.get(n)).filter(Boolean);
}
function againSongs() {
  return ((state.you && state.you.again) || []).map((x) => library.byNum.get(x.number)).filter(Boolean);
}
// The key they last sang a song in, if it wasn't the song's own.
function againKey(n) {
  const x = ((state.you && state.you.again) || []).find((y) => y.number === n);
  return (x && x.adjust) || "";
}
const LISTS = {
  [STARRED]: {
    songs: () => starredSongs(), icon: () => starIcon(true), title: "My favorite songs",
    some: (n) => count(n, "song"), none: "None yet. Tap a song, then Add to my favorites.",
  },
  [POPULAR]: {
    songs: popularSongs, icon: () => icon("fire"), title: "Popular tonight",
    some: () => "What people are singing tonight, most popular first.", none: "Nothing yet tonight. Be the first!",
  },
  [HERE]: {
    songs: hereSongs, icon: () => icon("list"), title: "Popular here",
    some: () => "The songs sung most here, over all nights.", none: "Nothing yet.",
  },
  [AGAIN]: {
    songs: againSongs, icon: () => icon("mic"), title: "Songs I sang before",
    some: () => "The latest first. Tap one to sing it again.", none: "Nothing yet.",
  },
};
function popularSongs() {
  const r = state.rotation;
  return ((r && r.popular) || []).map((n) => library.byNum.get(n)).filter(Boolean);
}
function renderBrowse() {
  const groups = library.groups;
  const listView = browse.artist !== null && LISTS[browse.artist];
  const artist = browse.artist !== null && !listView ? groups.byKey.get(browse.artist) : null;
  if (!artist && !listView) browse.artist = null; // gone after the list changed
  const inList = !!artist || !!listView;
  if (inList) showRail(false);
  $("letters").hidden = inList;
  $("artist-head").hidden = !inList;
  const starred = starredSongs();
  const open = $("starred-open");
  open.hidden = inList || !canStar() || !starred.length;
  open.replaceChildren(starIcon(true), "My favorite songs (" + starred.length + ")");
  const popular = popularSongs();
  $("popular-open").hidden = inList || !popular.length;
  $("popular-open").replaceChildren(icon("fire"), "Popular tonight (" + popular.length + ")");
  const here = hereSongs();
  $("here-open").hidden = inList || !here.length;
  $("here-open").replaceChildren(icon("list"), "Popular here (" + here.length + ")");
  const again = againSongs();
  $("again-open").hidden = inList || !again.length;
  $("again-open").replaceChildren(icon("mic"), "Songs I sang before (" + again.length + ")");
  const before = state.you && state.you.before;
  const askedNow = before === "asked" || saved.outbox.some((m) => m.t === "before");
  $("before-ask").hidden = inList || !state.joined || !(before === "maybe" || askedNow);
  $("before-ask").disabled = askedNow;
  $("before-ask").replaceChildren(icon("mic"), askedNow ? "Waiting for the KJ to find your songs…" : "I've sung here before: get my songs");
  $("surprise").hidden = inList;
  const list = $("browse-list");
  // The artists (all, or one letter's) depend only on the song list and
  // the letter: line-up and "you" updates, which come often while songs
  // play, leave them alone. Rebuilding would lose the guest's place.
  const view = inList ? "" : library.ver + "|" + browse.letter;
  if (view && view === browseView && list.childElementCount) return;
  browseView = view;
  const y = window.scrollY;
  list.replaceChildren();
  if (listView) {
    const songs = listView.songs();
    $("artist-name").replaceChildren(listView.icon(), listView.title);
    $("artist-count").textContent = songs.length ? listView.some(songs.length) : listView.none;
    const mine = mineNumbers();
    const stars = new Set(starredList());
    for (const s of songs) {
      const li = songRow(s.n, s.t, s.a);
      const key = browse.artist === AGAIN && againKey(s.n);
      if (key) li.querySelector(".what").append(el("div", "key", "In " + key));
      li.classList.add("song");
      markSong(li, s, mine, stars);
      li.addEventListener("click", () => openSheet(s));
      list.append(li);
    }
    keepScroll(y);
    return;
  }
  if (artist) {
    $("artist-name").textContent = artist.name;
    $("artist-count").textContent = count(artist.songs.length, "song");
    const mine = mineNumbers();
    const stars = new Set(starredList());
    for (const s of artist.songs) {
      const li = songRow(s.n, s.t, s.d);
      li.classList.add("song");
      markSong(li, s, mine, stars);
      li.addEventListener("click", () => openSheet(s));
      list.append(li);
    }
    keepScroll(y);
    return;
  }
  if (browse.letter !== null && !groups.letters.has(browse.letter)) browse.letter = null;
  showRail(browse.letter === null);
  const bar = $("letters");
  bar.replaceChildren();
  const all = el("button", browse.letter === null ? "active all" : "all", "All");
  all.type = "button";
  all.setAttribute("aria-pressed", String(browse.letter === null));
  all.setAttribute("aria-label", "All artists");
  all.addEventListener("click", () => {
    browse.letter = null;
    browse.shown = 0;
    renderBrowse();
  });
  bar.append(all);
  for (const l of LETTERS) {
    const b = el("button", l === browse.letter ? "active" : "", l);
    b.type = "button";
    b.disabled = !groups.letters.has(l);
    b.setAttribute("aria-pressed", String(l === browse.letter));
    b.setAttribute("aria-label", l === "#" ? "Artists starting with a number or symbol" : "Artists starting with " + l);
    b.addEventListener("click", () => {
      browse.letter = l;
      browse.shown = 0;
      renderBrowse();
    });
    bar.append(b);
  }
  if (browse.letter !== null) {
    for (const a of groups.letters.get(browse.letter) || []) list.append(artistRow(a));
    keepScroll(y);
    return;
  }
  // Every artist, under their letters. A big songbook has thousands, so
  // they're added a few hundred at a time as the list scrolls.
  const rows = [];
  for (const l of LETTERS) {
    const artists = groups.letters.get(l);
    if (!artists) continue;
    rows.push(l);
    for (const a of artists) rows.push(a);
  }
  let at = 0;
  const more = el("li", "more");
  // The rail jumps to a letter, adding the rows down to it first.
  jumpTo = (l) => {
    const i = rows.indexOf(l);
    if (i < 0) return;
    if (i >= at) addRows(i - at + BROWSE_CHUNK);
    const head = list.querySelector('li.letter-head[data-l="' + CSS.escape(l) + '"]');
    if (!head) return;
    const top = document.querySelector("header").offsetHeight;
    window.scrollTo(0, head.getBoundingClientRect().top + window.scrollY - top - 4);
  };
  const addRows = (n) => {
    const end = Math.min(rows.length, at + n);
    const frag = document.createDocumentFragment();
    for (; at < end; at++) {
      const r = rows[at];
      if (typeof r === "string") {
        const head = el("li", "letter-head", r === "#" ? "#  (numbers and symbols)" : r);
        head.dataset.l = r;
        frag.append(head);
      } else frag.append(artistRow(r));
    }
    browse.shown = at;
    more.before(frag);
    if (at >= rows.length) {
      more.remove();
      if (watcher) watcher.disconnect();
    }
  };
  list.append(more);
  const watcher = "IntersectionObserver" in window
    ? new IntersectionObserver((seen) => { if (seen.some((e) => e.isIntersecting)) addRows(BROWSE_CHUNK); }, { rootMargin: "800px" })
    : null;
  addRows(Math.max(BROWSE_CHUNK, browse.shown));
  if (at < rows.length) {
    if (watcher) watcher.observe(more);
    else addRows(rows.length);
  }
  keepScroll(y);
}
// After a list was rebuilt (the song list changed, say): back to where the
// guest was, if the browser moved them.
function keepScroll(y) {
  if (Math.abs(window.scrollY - y) > 1) window.scrollTo(0, y);
}
// The letter strip down the side of every artist: tap a letter, or slide a
// finger along the strip, to jump there; ↑ goes back to the top.
let jumpTo = () => {};
function showRail(on) {
  const rail = $("rail");
  rail.hidden = !on;
  $("browse").classList.toggle("with-rail", on);
  if (!on) return;
  rail.style.top = document.querySelector("header").offsetHeight + "px";
  rail.replaceChildren();
  const top = el("button", "top", "↑");
  top.type = "button";
  top.dataset.l = "top";
  top.setAttribute("aria-label", "Back to the top");
  rail.append(top);
  for (const l of LETTERS) {
    const b = el("button", "", l);
    b.type = "button";
    b.dataset.l = l;
    b.disabled = !library.groups.letters.has(l);
    b.setAttribute("aria-label", l === "#" ? "Jump to numbers and symbols" : "Jump to " + l);
    rail.append(b);
  }
}
function railGo(b) {
  if (!b || b.disabled || !b.dataset.l) return;
  for (const o of $("rail").querySelectorAll("button.on")) o.classList.remove("on");
  b.classList.add("on");
  if (b.dataset.l === "top") window.scrollTo(0, 0);
  else jumpTo(b.dataset.l);
}
{
  const rail = $("rail");
  let sliding = false;
  const at = (e) => {
    const b = document.elementFromPoint(e.clientX, e.clientY);
    return b && b.closest ? b.closest("#rail button") : null;
  };
  const stop = () => {
    sliding = false;
    setTimeout(() => { for (const o of rail.querySelectorAll("button.on")) o.classList.remove("on"); }, 400);
  };
  rail.addEventListener("pointerdown", (e) => {
    sliding = true;
    if (rail.setPointerCapture) rail.setPointerCapture(e.pointerId);
    railGo(at(e));
    e.preventDefault();
  });
  rail.addEventListener("pointermove", (e) => {
    if (!sliding) return;
    const b = at(e);
    if (b && !b.classList.contains("on")) railGo(b);
  });
  rail.addEventListener("pointerup", stop);
  rail.addEventListener("pointercancel", stop);
  // Keyboards (and screen readers) press the buttons instead.
  rail.addEventListener("click", (e) => { if (e.detail === 0) railGo(e.target.closest("button")); });
}
window.addEventListener("resize", () => {
  if (!$("rail").hidden) $("rail").style.top = document.querySelector("header").offsetHeight + "px";
});

function artistRow(a) {
  const li = el("li", "artist");
  const w = el("div", "what");
  w.append(el("div", "t", a.name));
  li.append(w, el("span", "count", String(a.songs.length)), el("span", "go", "›"));
  li.addEventListener("click", () => openArtist(a.key));
  return li;
}
function openArtist(key) {
  browse.scroll = window.scrollY;
  browse.artist = key;
  history.pushState({ artist: key }, "");
  renderBrowse();
  window.scrollTo(0, 0);
}
function closeArtist() {
  browse.artist = null;
  renderBrowse();
  window.scrollTo(0, browse.scroll);
}
$("starred-open").addEventListener("click", () => openArtist(STARRED));
$("popular-open").addEventListener("click", () => openArtist(POPULAR));
$("here-open").addEventListener("click", () => openArtist(HERE));
$("again-open").addEventListener("click", () => openArtist(AGAIN));
$("before-ask").addEventListener("click", () => {
  request({ t: "before" });
  renderBrowse();
});
function icon(name) {
  const i = el("span", "ic ic-" + name);
  i.setAttribute("aria-hidden", "true");
  return i;
}
$("artist-back").addEventListener("click", () => {
  if (history.state && history.state.artist !== undefined) history.back(); // -> popstate
  else closeArtist();
});
window.addEventListener("popstate", () => {
  if (browse.artist !== null) closeArtist();
});

let searchTimer = null;
$("search").addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => { if ($("search").value !== lastQuery) renderResults(); }, 120);
});

function renderMine() {
  const list = $("mine");
  list.replaceChildren();
  const songs = (state.you && state.you.songs) || [];
  songs.forEach((s, i) => {
    const li = songRow(s.number, s.title, s.artist);
    if (s.note) li.querySelector(".what").append(el("div", "note", "Note: " + s.note));
    const up = el("button", "mini", "↑");
    up.setAttribute("aria-label", "Earlier");
    up.disabled = i === 0;
    up.addEventListener("click", () => request({ t: "move", entry: s.entry, up: true }));
    const down = el("button", "mini", "↓");
    down.setAttribute("aria-label", "Later");
    down.disabled = i === songs.length - 1;
    down.addEventListener("click", () => request({ t: "move", entry: s.entry, up: false }));
    const rm = el("button", "mini", "×");
    rm.setAttribute("aria-label", "Remove");
    rm.addEventListener("click", () => {
      if (confirm("Take “" + s.title + "” off your list?")) request({ t: "remove", entry: s.entry });
    });
    li.append(up, down, rm);
    renderWith(li.querySelector(".what"), s);
    list.append(li);
  });
  // Other people's songs they're singing too.
  const duets = (state.you && state.you.duets) || [];
  for (const d of duets) {
    const li = songRow(d.number, d.title, d.artist);
    li.querySelector(".what").append(el("div", "duet-state yes", "With " + d.from));
    const rm = el("button", "mini", "×");
    rm.setAttribute("aria-label", "Don't sing this one");
    rm.addEventListener("click", () => {
      if (confirm("Not singing “" + d.title + "” with " + d.from + "?")) request({ t: "duet-answer", entry: d.entry, yes: false });
    });
    li.append(rm);
    list.append(li);
  }
  for (const m of saved.outbox) {
    if (m.t !== "queue") continue;
    const s = library.byNum.get(m.song);
    const li = songRow(m.song, s ? s.t : "Song " + m.song, s ? s.a : "");
    li.append(el("span", "tag wait", "Waiting to send"));
    list.append(li);
  }
  const count = songs.length + duets.length + saved.outbox.filter((m) => m.t === "queue").length;
  $("mine-count").textContent = count ? "(" + count + ")" : "";
  $("mine-empty").hidden = count > 0;
  const limit = state.you && state.you.limit;
  $("mine-limit").textContent = limit ? "Up to " + limit + " songs at a time." : "";
  $("me-name").textContent = state.name || "";
}
$("mine-find").addEventListener("click", () => { showTab("songs"); goHome(); });

$("away").addEventListener("change", (e) => request({ t: "away", on: e.target.checked }));

// On stage now, alone or in a duet (an older app only says the name).
function amSinging() {
  const now = state.rotation && state.rotation.now;
  if (!now) return false;
  const me = state.you && state.you.singer;
  return now.ids ? now.ids.includes(me) : now.name === state.name;
}
function aboutMins(m) {
  return m == null ? "" : "~" + Math.max(1, m) + " min";
}
function renderLine() {
  const r = state.rotation;
  const me = state.you && state.you.singer;
  const now = $("now");
  if (r && r.now) {
    now.replaceChildren(el("div", "label", "Singing now"), el("div", "who", r.now.name),
      el("div", "a", r.now.title + " — " + r.now.artist));
    now.hidden = false;
  } else now.hidden = true;
  const line = $("line");
  line.replaceChildren();
  const up = (r && r.up) || [];
  let place = -1;
  // Each turn: who, their song (unless the KJ keeps songs private) and
  // about how long until it starts (from an app that can tell).
  up.forEach((p, i) => {
    const li = el("li");
    const w = el("div", "what");
    w.append(el("div", "t", p.name));
    if (p.title) w.append(el("div", "a", p.artist ? p.title + " — " + p.artist : p.title));
    li.append(el("span", "num", String(i + 1)), w);
    if (me && (p.id === me || p.with === me)) {
      li.classList.add("you");
      li.append(el("span", "tag mine", "You"));
      if (place < 0) place = i;
    }
    const when = i === 0 ? "Next" : aboutMins(p.mins);
    if (when) li.append(el("span", "when", when));
    line.append(li);
  });
  $("line-empty").hidden = up.length > 0;
  let text = "";
  const mins = place > 0 ? up[place].mins : null;
  if (me && amSinging()) text = "You're singing now!";
  else if (place === 0) text = "You're up next!";
  else if (place > 0 && mins != null) text = "You're up in about " + mins + (mins === 1 ? " minute" : " minutes") + " (number " + (place + 1) + " in line).";
  else if (place > 0) text = "You're number " + (place + 1) + " in line.";
  else if (state.you && state.you.away) text = "You're on a break. Untick it below when you're back.";
  else if (state.you && !state.you.songs.length && !(state.you.duets || []).length) text = "Pick a song to get in line.";
  $("place").textContent = text;
  checkBuzz(place);
  renderCheer();
}

// ---- cheers -----------------------------------------------------------------------
//
// Taps for whoever is singing, which float up the singer screen. Sent at
// most once a second, added up, and not kept in the outbox: a cheer that
// arrives after the song is no use.
const CHEER_EVERY = 1000;
let cheers = {};
let cheerTimer = null;
let cheerSent = 0;
function renderCheer() {
  // (An older app doesn't say `react`.)
  const who = state.rotation && state.rotation.react;
  const ids = state.rotation && state.rotation.react_ids;
  const me = ids ? ids.includes(state.you && state.you.singer) : who === state.name;
  const on = !!who && !me && canRequest();
  // Kept in place but greyed out while reconnecting, so they don't vanish.
  const back = !!who && !me && !on && state.wasIn && !state.pending && !state.ended && state.hostOnline;
  $("cheer").hidden = !on && !back;
  for (const b of document.querySelectorAll("[data-cheer]")) b.disabled = !on;
  if (on) $("cheer-who").textContent = "Cheer for " + who + "!";
  else if (back) $("cheer-who").textContent = "Reconnecting…";
  if (!on) cheers = {};
}
function sendCheers() {
  cheerTimer = null;
  const taps = cheers;
  cheers = {};
  if (!Object.keys(taps).length) return;
  cheerSent = Date.now();
  send({ t: "react", ...taps });
}
for (const b of document.querySelectorAll("[data-cheer]")) {
  b.addEventListener("click", () => {
    const kind = b.dataset.cheer;
    cheers[kind] = Math.min((cheers[kind] || 0) + 1, 9);
    if (!cheerTimer) cheerTimer = setTimeout(sendCheers, Math.max(0, CHEER_EVERY - (Date.now() - cheerSent)));
    if (navigator.vibrate) { try { navigator.vibrate(15); } catch {} }
    if (b.querySelectorAll(".cheer-pop").length < 6) {
      const pop = icon(kind);
      pop.classList.add("cheer-pop");
      pop.addEventListener("animationend", () => pop.remove());
      b.append(pop);
    }
  });
}

// ---- buzz when it's nearly your turn ---------------------------------------------
//
// While the page is open: at 2 singers away, and again when up next, the
// phone vibrates (Android; iPhones don't let pages do that), beeps and
// shows a big alert. Each once per song on stage (remembered across
// reloads), never while on a break or singing.
const BUZZ_SOON = 2;
function buzzOn() { return saved.buzz !== false; }
$("buzz").checked = buzzOn();
$("buzz").addEventListener("change", (e) => {
  saved.buzz = e.target.checked;
  saveSaved();
  if (e.target.checked) { unlockSound(); beep(false); }
});
function checkBuzz(place) {
  const you = state.you;
  // (Their next song, or the next one they're singing with someone.)
  const next = you && (you.songs[0] || (you.duets || [])[0]);
  if (!buzzOn() || !you || you.away || place < 0 || !next) return;
  // On stage now: no alerts about their next song until they're done.
  const r = state.rotation;
  if (amSinging()) return;
  const stage = place === 0 ? "up" : place <= BUZZ_SOON ? "soon" : "";
  if (!stage) return;
  // Once per song on stage: the line moves on when it ends. (Not the
  // guest's own song, which changes when they reorder their list.)
  // Between songs (nobody on stage), their own next song tells one wait
  // from another.
  const key = r && r.now ? r.now.name + "|" + r.now.title + "|" + r.now.artist : "-|" + next.entry;
  const done = (saved.buzzed && saved.buzzed[key]) || "";
  if (done === stage || done === "up") return;
  saved.buzzed = { [key]: stage }; // only the current song matters
  saveSaved();
  showUpAlert(stage, place);
}
let titleBefore = null;
function showUpAlert(stage, place) {
  const up = stage === "up";
  $("up-title").textContent = up ? "You're up next!" : "Nearly your turn!";
  $("up-sub").textContent = up
    ? "Head to the stage now."
    : place === 1 ? "One singer before you. Start heading over." : place + " singers before you. Start heading over.";
  $("up-alert").classList.toggle("now", up);
  $("up-alert").hidden = false;
  if (navigator.vibrate) {
    try { navigator.vibrate(up ? [600, 200, 600, 200, 600] : [300, 150, 300]); } catch {}
  }
  beep(up);
  if (titleBefore === null) titleBefore = document.title;
  document.title = up ? "🎤 You're up next!" : "🎤 Nearly your turn!";
}
function closeUpAlert() {
  $("up-alert").hidden = true;
  if (titleBefore !== null) { document.title = titleBefore; titleBefore = null; }
}
$("up-ok").addEventListener("click", closeUpAlert);
// A song the guest asked for is in the library now: a big alert, once.
// "Sing it!" opens the song (to request it as usual); either button tells
// the app it's been seen.
let addedSong = null;
function checkAdded() {
  const list = (state.you && state.you.added) || [];
  if (addedSong) {
    if (list.some((a) => a.ask === addedSong.ask)) return; // still showing
    closeAdded();
  }
  const seen = new Set(saved.addedSeen || []);
  const next = list.find((a) => !seen.has(a.ask));
  if (!next) return;
  addedSong = next;
  $("added-title").textContent = next.title;
  $("added-artist").textContent = next.artist;
  $("added-num").textContent = "Song #" + next.number;
  $("added-alert").hidden = false;
  $("toast").hidden = true;
  if (buzzOn()) {
    if (navigator.vibrate) { try { navigator.vibrate([200, 100, 200]); } catch {} }
    beep(false);
  }
}
function closeAdded() {
  $("added-alert").hidden = true;
  addedSong = null;
}
function seenAdded() {
  const a = addedSong;
  if (!a) return null;
  // Remembered here too, so it doesn't pop up again before the app's
  // answer arrives.
  saved.addedSeen = [...(saved.addedSeen || []), a.ask].slice(-20);
  saveSaved();
  request({ t: "ask-seen", ask: a.ask });
  closeAdded();
  return a;
}
$("added-sing").addEventListener("click", () => {
  const a = seenAdded();
  if (!a) return;
  // The phone may not have the new song list yet.
  const s = library.byNum.get(a.number) || { n: a.number, t: a.title, a: a.artist };
  showTab("songs");
  openSheet(s);
  checkAdded();
});
$("added-later").addEventListener("click", () => { seenAdded(); checkAdded(); });

// ---- singing with someone ---------------------------------------------------------
//
// A guest asks another to sing one of their songs too. The song is in line
// as a solo meanwhile, so nobody waits for an answer. The other phone gets
// a big Yes / No; the app keeps track of who was asked and who said no.

// Who can be asked: the other guests (nobody, with an older app or when the
// KJ turned it off).
function otherGuests() {
  const me = state.you && state.you.guest;
  return state.joined && !state.pending && me ? state.guests.filter((g) => g.id !== me) : [];
}
function guestName(id) {
  const g = state.guests.find((x) => x.id === id);
  return g ? g.name : "them";
}
// Under one of your songs: who's singing it with you, and the button to
// ask (someone else).
function renderWith(box, s) {
  const taken = s.with || s.asked;
  if (s.with) box.append(el("div", "duet-state yes", "With " + s.with));
  else if (s.asked) box.append(el("div", "duet-state", "Asked " + s.asked + ". No answer yet."));
  else if (s.no) box.append(el("div", "duet-state", s.no + " can't sing this one."));
  if (!taken && !otherGuests().length) return;
  const b = el("button", "with-row", taken ? "Change" : s.no ? "Ask someone else" : "Sing with someone");
  b.type = "button";
  b.addEventListener("click", () => openWith((id) => request({ t: "duet", entry: s.entry, with: id || undefined }), !!taken));
  box.append(b);
}
function renderSheetWith() {
  $("sheet-with").hidden = !sheetSong || $("sheet-sing").disabled || !otherGuests().length;
}
let withPick = null;
// The list of guests; `pick` gets the one tapped (null: "Just me").
function openWith(pick, solo) {
  withPick = pick;
  const list = $("with-list");
  list.replaceChildren();
  for (const g of otherGuests()) {
    const b = el("button", "", g.name);
    b.type = "button";
    b.addEventListener("click", () => pickWith(g.id));
    list.append(b);
  }
  list.scrollTop = 0;
  $("with-solo").hidden = !solo;
  $("with-sheet").hidden = false;
}
function closeWith() { $("with-sheet").hidden = true; withPick = null; }
function pickWith(id) {
  const pick = withPick;
  closeWith();
  if (pick) pick(id);
}
$("with-solo").addEventListener("click", () => pickWith(null));
$("with-cancel").addEventListener("click", closeWith);
$("with-sheet").addEventListener("click", (e) => { if (e.target === $("with-sheet")) closeWith(); });

// Someone answered: say so.
function duetNews(before, now) {
  if (!before) return;
  for (const s of now.songs || []) {
    const old = (before.songs || []).find((x) => x.entry === s.entry);
    if (!old) continue;
    if (old.asked && s.with === old.asked) {
      toast(s.with + " said yes! You're singing “" + s.title + "” together.");
      if (buzzOn() && navigator.vibrate) { try { navigator.vibrate([200, 100, 200]); } catch {} }
    } else if ((old.asked || old.with) && s.no && s.no === (old.asked || old.with)) {
      toast(s.no + " can't sing “" + s.title + "”. It's still in line for you.");
    }
  }
}

let invite = null;
let inviteTimer = null;
function checkInvites() {
  const answered = new Set(saved.outbox.filter((m) => m.t === "duet-answer").map((m) => m.entry));
  const list = ((state.you && state.you.invites) || []).filter((i) => !answered.has(i.entry));
  if (invite) {
    if (list.some((i) => i.entry === invite.entry)) return; // still showing
    closeInvite(); // taken back, or the song has started
  }
  if (!list.length) return;
  invite = list[0];
  $("invite-who").textContent = invite.from + " wants to sing with you!";
  $("invite-title").textContent = invite.title;
  $("invite-artist").textContent = invite.artist;
  // It can pop up under a finger that was tapping something else: the
  // buttons wait a moment.
  for (const id of ["invite-yes", "invite-no"]) $(id).disabled = true;
  clearTimeout(inviteTimer);
  inviteTimer = setTimeout(() => {
    for (const id of ["invite-yes", "invite-no"]) $(id).disabled = false;
  }, 800);
  $("invite-alert").hidden = false;
  if (buzzOn()) {
    if (navigator.vibrate) { try { navigator.vibrate([200, 100, 200]); } catch {} }
    beep(false);
  }
}
function closeInvite() { $("invite-alert").hidden = true; invite = null; }
function answerInvite(yes) {
  const i = invite;
  if (!i) return;
  closeInvite();
  request({ t: "duet-answer", entry: i.entry, yes });
  toast(yes ? "You're singing “" + i.title + "” with " + i.from + "!" : "OK, we'll tell " + i.from + ".");
  checkInvites();
}
$("invite-yes").addEventListener("click", () => answerInvite(true));
$("invite-no").addEventListener("click", () => answerInvite(false));

// Browsers only let a page make sound after a tap, so the sound is set up
// on the guest's first tap anywhere.
let audio = null;
function unlockSound() {
  try {
    if (!audio) {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (AC) audio = new AC();
    }
    if (audio && audio.state === "suspended") audio.resume();
  } catch {}
}
document.addEventListener("pointerdown", unlockSound, { capture: true, passive: true });
function beep(up) {
  if (!audio || audio.state !== "running") return;
  const notes = up ? [880, 1175, 1568] : [880, 1175];
  let t = audio.currentTime;
  for (const f of notes) {
    const o = audio.createOscillator();
    const g = audio.createGain();
    o.type = "sine";
    o.frequency.value = f;
    g.gain.setValueAtTime(0.0001, t);
    g.gain.exponentialRampToValueAtTime(0.5, t + 0.02);
    g.gain.exponentialRampToValueAtTime(0.0001, t + 0.25);
    o.connect(g).connect(audio.destination);
    o.start(t);
    o.stop(t + 0.3);
    t += 0.3;
  }
}

// ---- favorite songs (called stars in the messages) ------------------------------------------------------------

// The KJ's app keeps each guest's stars (so they're there on another phone,
// and for regulars next time). Shown as the app last said, with changes
// still waiting to send applied on top, newest first.
function canStar() {
  return !!(state.rotation && state.rotation.stars && state.joined && !state.pending);
}
function starredList() {
  let list = ((state.you && state.you.stars) || []).slice();
  for (const m of saved.outbox) {
    if (m.t !== "star") continue;
    list = list.filter((n) => n !== m.song);
    if (m.on) list.unshift(m.song);
  }
  return list;
}
function starredSongs() {
  return starredList().map((n) => library.byNum.get(n)).filter(Boolean);
}
function toggleStar(n) {
  const on = !starredList().includes(n);
  // Only the last change for a song matters.
  saved.outbox = saved.outbox.filter((m) => !(m.t === "star" && m.song === n && !inFlight.has(m.r)));
  request({ t: "star", song: n, on });
  renderResults();
}
function starIcon(filled, label) {
  const i = el("span", filled ? "ic-star" : "ic-star empty");
  if (label) { i.setAttribute("role", "img"); i.setAttribute("aria-label", label); }
  else i.setAttribute("aria-hidden", "true");
  return i;
}
function markSong(li, s, mine, stars) {
  if (stars.has(s.n)) li.querySelector(".what .t").prepend(starIcon(true, "Favorite"));
  if (mine.has(s.n)) li.append(el("span", "tag mine", "In your list"));
}

// ---- your photo ---------------------------------------------------------------

// Kept on this phone for every room (so it's there next time), and sent
// when joining if the KJ's app doesn't have it. The phone crops and
// shrinks it first: a small square JPEG, drawn again on a canvas, so the
// photo's location and other details never leave the phone.
const PHOTO_KEY = "abyssal:photo";
const PHOTO_MAX = 7500; // bytes; the app takes up to 8 KB
function savedPhoto() {
  try { return localStorage.getItem(PHOTO_KEY) || ""; } catch { return ""; }
}
function setSavedPhoto(b64) {
  try { b64 ? localStorage.setItem(PHOTO_KEY, b64) : localStorage.removeItem(PHOTO_KEY); } catch {}
}
// Read as a data: address (the page's security policy allows those for
// pictures, not blob: ones).
function loadImage(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error("can't read"));
    reader.onload = () => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => reject(new Error("can't open"));
      img.src = reader.result;
    };
    reader.readAsDataURL(file);
  });
}
async function shrinkPhoto(file) {
  const img = await loadImage(file); // browsers turn it the right way up
  const w = img.naturalWidth, h = img.naturalHeight;
  const side = Math.min(w, h);
  if (side < 32) throw new Error("too small");
  const canvas = document.createElement("canvas");
  for (const px of [160, 128, 96]) {
    canvas.width = canvas.height = px;
    const g = canvas.getContext("2d");
    g.imageSmoothingQuality = "high";
    g.drawImage(img, (w - side) / 2, (h - side) / 2, side, side, 0, 0, px, px);
    for (const q of [0.85, 0.75, 0.65, 0.5, 0.4]) {
      const url = canvas.toDataURL("image/jpeg", q);
      const b64 = url.slice(url.indexOf(",") + 1);
      if (url.startsWith("data:image/jpeg") && b64.length * 0.75 <= PHOTO_MAX) return b64;
    }
  }
  throw new Error("too big");
}
function sendPhoto(jpeg, quiet) {
  saved.outbox = saved.outbox.filter((m) => m.t !== "photo");
  const msg = { t: "photo", jpeg };
  if (quiet) msg.quiet = true;
  request(msg);
  if (!canRequest() && !quiet) toast("Not connected right now: it'll be sent when we're back.");
}
async function usePhotoFile(file) {
  if (!file) return;
  let b64;
  try { b64 = await shrinkPhoto(file); } catch {
    return toast("That photo couldn't be used. Try another one.");
  }
  setSavedPhoto(b64);
  sendPhoto(b64, false);
  renderPhoto();
}
// The KJ's app doesn't have the photo this phone keeps (a new room, or
// it was sent while offline): send it, once per visit.
function syncPhoto() {
  const you = state.you, rot = state.rotation;
  if (!you || !rot || !rot.photos) return;
  if (you.photo === "blocked") {
    if (savedPhoto()) { setSavedPhoto(""); toast("The KJ took your photo off."); }
    return;
  }
  if (you.photo === "set" || state.photoSynced) return;
  const p = savedPhoto();
  if (p && !saved.outbox.some((m) => m.t === "photo")) {
    state.photoSynced = true;
    sendPhoto(p, true);
  }
}
function renderPhoto() {
  const you = state.you, rot = state.rotation;
  const on = !!(rot && rot.photos && state.joined && !state.pending);
  $("photo-box").hidden = !on;
  if (!on) return;
  const blocked = you && you.photo === "blocked";
  const p = blocked ? "" : savedPhoto();
  const sending = saved.outbox.some((m) => m.t === "photo" && m.jpeg);
  const img = $("photo-img");
  img.hidden = !p;
  if (p) img.src = "data:image/jpeg;base64," + p;
  else img.removeAttribute("src");
  $("photo-add").hidden = blocked;
  $("photo-add").textContent = p ? "Change" : "Add a photo";
  $("photo-remove").hidden = blocked || !p;
  $("photo-status").textContent = blocked
    ? "The KJ took your photo off."
    : sending ? "Sending your photo…"
    : p ? "Your photo shows on the screen when you're up."
    : "Add a photo for the screen when you're up (optional).";
}
$("photo-add").addEventListener("click", () => $("photo-file").click());
$("photo-file").addEventListener("change", (e) => {
  const f = e.target.files && e.target.files[0];
  e.target.value = "";
  usePhotoFile(f);
});
$("photo-remove").addEventListener("click", () => {
  setSavedPhoto("");
  sendPhoto("", false);
  renderPhoto();
});

// ---- asking for a song that isn't in the list --------------------------------

// The KJ's own request page, only if it's a plain web address (never a
// script: the app checks this too).
function webLink(s) {
  if (typeof s !== "string") return null;
  try {
    const u = new URL(s);
    return u.protocol === "https:" || u.protocol === "http:" ? u.href : null;
  } catch { return null; }
}
/** The KJ's tip page, if they have one (opens in a new tab). */
function renderTip() {
  const a = $("tip-link");
  a.hidden = !state.tipLink;
  if (state.tipLink) {
    a.href = state.tipLink;
    a.textContent = state.tipLabel;
  } else {
    a.removeAttribute("href");
  }
}
function renderAsk() {
  const on = state.ask || !!state.askLink;
  $("ask-box").hidden = !on;
  $("ask-open").hidden = !state.ask;
  const link = $("ask-link");
  link.hidden = !state.askLink;
  if (state.askLink) link.href = state.askLink;
  else link.removeAttribute("href");
}
$("ask-open").addEventListener("click", () => {
  if (!saved.token && !state.name) return showView("join");
  $("ask-artist").value = "";
  $("ask-title").value = $("search").value.trim().slice(0, 100);
  $("ask-note").value = "";
  $("ask-error").hidden = true;
  $("ask-sheet").hidden = false;
  setTimeout(() => $("ask-artist").focus(), 50);
});
function closeAsk() { $("ask-sheet").hidden = true; }
$("ask-cancel").addEventListener("click", closeAsk);
$("ask-sheet").addEventListener("click", (e) => { if (e.target === $("ask-sheet")) closeAsk(); });
$("ask-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const artist = $("ask-artist").value.trim();
  const title = $("ask-title").value.trim();
  if (!artist && !title) {
    $("ask-error").textContent = "Type an artist or a title.";
    $("ask-error").hidden = false;
    return;
  }
  request({ t: "ask", artist, title, note: $("ask-note").value.trim(), anonymous: !$("ask-named").checked });
  if (!canRequest()) toast("Not connected right now: it'll be sent when we're back.");
  closeAsk();
});

// The sheet for one song.
let sheetSong = null;
function openSheet(s, surprise) {
  sheetSong = s;
  $("sheet-again").hidden = !surprise;
  // A note for the KJ: a tap away, so it doesn't get in the way.
  const canNote = !!(state.rotation && state.rotation.notes && state.joined);
  $("kj-note-box").hidden = !canNote;
  $("kj-note-open").hidden = false;
  $("kj-note").hidden = true;
  $("kj-note").value = "";
  $("sheet-num").textContent = "Song #" + s.n + (s.d ? "  ·  " + s.d : "");
  $("sheet-title").textContent = s.t;
  $("sheet-artist").textContent = s.a;
  const note = $("sheet-note");
  const mine = mineNumbers().has(s.n);
  note.textContent = mine ? "It's already in your list." : (!state.joined ? "Join first to request songs." : "");
  note.hidden = !note.textContent;
  $("sheet-sing").disabled = mine;
  const key = againKey(s.n);
  $("sheet-key").hidden = !key || mine;
  $("sheet-key-on").checked = !!key;
  $("sheet-key-text").textContent = "Like last time: " + key;
  renderSheetWith();
  renderSheetStar();
  $("sheet").hidden = false;
}
function renderSheetStar() {
  const b = $("sheet-star");
  b.hidden = !sheetSong || !canStar();
  if (b.hidden) return;
  const on = starredList().includes(sheetSong.n);
  b.replaceChildren(starIcon(on), on ? "In my favorites (tap to take it off)" : "Add to my favorites");
  b.classList.toggle("on", on);
  b.setAttribute("aria-pressed", String(on));
}
$("sheet-star").addEventListener("click", () => {
  if (!sheetSong) return;
  toggleStar(sheetSong.n);
  renderSheetStar();
});
function closeSheet() { $("sheet").hidden = true; sheetSong = null; }
$("kj-note-open").addEventListener("click", () => {
  $("kj-note-open").hidden = true;
  $("kj-note").hidden = false;
  $("kj-note").focus();
});
$("kj-note").addEventListener("keydown", (e) => { if (e.key === "Enter") $("kj-note").blur(); });

// Surprise me: a random song, a bit more often one that's popular tonight
// or a favorite. Already in your list: another one.
function surpriseSong() {
  const mine = mineNumbers();
  const fav = [...popularSongs(), ...starredSongs()].filter((s) => !mine.has(s.n));
  const pool = fav.length && Math.random() < 0.35 ? fav : library.songs;
  for (let i = 0; i < 20; i++) {
    const s = pool[Math.floor(Math.random() * pool.length)];
    if (s && !mine.has(s.n) && s !== sheetSong) return s;
  }
  return pool[Math.floor(Math.random() * pool.length)];
}
$("surprise").addEventListener("click", () => { if (library.songs.length) openSheet(surpriseSong(), true); });
$("sheet-again").addEventListener("click", () => openSheet(surpriseSong(), true));
$("sheet-cancel").addEventListener("click", closeSheet);
$("sheet").addEventListener("click", (e) => { if (e.target === $("sheet")) closeSheet(); });
$("sheet-sing").addEventListener("click", () => singSheet(null));
$("sheet-with").addEventListener("click", () => openWith(singSheet, false));
// Asks for the song on the sheet, to sing with guest `withId` if given.
function singSheet(withId) {
  if (!sheetSong) return;
  if (!saved.token && !state.name) { closeSheet(); return showView("join"); }
  const song = sheetSong;
  const msg = { t: "queue", song: song.n };
  const note = $("kj-note").value.trim();
  if (note && !$("kj-note-box").hidden) msg.note = note;
  if (withId) msg.with = withId;
  if (againKey(song.n) && $("sheet-key-on").checked) msg.again = true;
  const r = request(msg);
  closeSheet();
  openDone(song, r, withId ? guestName(withId) : "");
}
$("sheet-show").addEventListener("click", () => {
  if (!sheetSong) return;
  $("card-name").textContent = state.name || "";
  $("card-num").textContent = "#" + sheetSong.n;
  $("card-title").textContent = sheetSong.t;
  $("card-artist").textContent = sheetSong.a;
  closeSheet();
  $("card").hidden = false;
});
$("card").addEventListener("click", () => { $("card").hidden = true; });

// ---- getting around -------------------------------------------------------------
//
// Made for a loud, dark room late in the night: big buttons, and always
// one tap back to the start. Tapping Songs while already there, "Pick
// another song" after asking for one, and the ✕ in the search box all go
// back to the full song list, at the top.

let tab = "songs";
// Where each tab was scrolled to, so switching back finds the same place.
const tabScroll = {};
function showTab(t) {
  if (t === tab) return; // already there: stay put
  tabScroll[tab] = window.scrollY;
  tab = t;
  for (const x of document.querySelectorAll("#tabs button")) {
    const on = x.dataset.tab === t;
    x.classList.toggle("active", on);
    x.setAttribute("aria-current", on ? "page" : "false");
  }
  for (const n of ["songs", "line", "me"]) $("tab-" + n).hidden = n !== t;
  window.scrollTo(0, t === "songs" ? tabScroll.songs || 0 : 0);
}
function goHome() {
  $("search").value = "";
  $("search").blur();
  renderSearchClear();
  browse.letter = null;
  browse.shown = 0;
  const inArtist = browse.artist !== null;
  browse.artist = null; // first: the popstate that history.back() fires then does nothing
  if (inArtist && history.state && history.state.artist !== undefined) history.back();
  renderResults();
  window.scrollTo(0, 0);
  tabScroll.songs = 0;
}
for (const b of document.querySelectorAll("#tabs button")) {
  b.addEventListener("click", () => {
    if (b.dataset.tab === "songs" && tab === "songs") goHome();
    else showTab(b.dataset.tab);
  });
}
function renderSearchClear() {
  $("search-clear").hidden = !$("search").value;
}
$("search").addEventListener("input", renderSearchClear);
$("search-clear").addEventListener("click", () => {
  goHome();
  $("search").focus();
});
function setHeadHeight() {
  document.documentElement.style.setProperty("--head-h", document.querySelector("header").offsetHeight + "px");
}
setHeadHeight();
window.addEventListener("resize", setHeadHeight);

// After "Sing this": a big, plain answer, and what people want next: more
// by the same artist (often the next pick), the whole song list, or the
// line-up. It says whether the KJ's app took the song once it answers,
// offers "Oops" for a wrong tap, and (once the song is safely in, or
// waiting to send) closes by itself after a few seconds, leaving the guest
// where they were (until 0.4.5 it went back to the top of the list, which
// lost their place in an artist's songs).
let doneSeconds = 8;
const done = { r: null, song: null, who: "", timer: null, left: 0 };
function openDone(song, r, who) {
  done.r = r;
  done.who = who || "";
  done.song = song;
  $("done-title").textContent = song.t;
  $("done-undo").hidden = false;
  // More by the same artist, if they have more than this one.
  const a = library.groups.byKey.get(song.sa);
  const more = $("done-artist");
  more.hidden = !a || a.songs.length < 2;
  if (a) more.textContent = "More by " + a.name;
  if (canRequest()) renderDone("Sending it to the KJ…", "");
  else {
    renderDone("Not connected right now: it'll be sent when we're back.", "");
    startDoneTimer();
  }
  $("done-sheet").hidden = false;
}
function renderDone(text, cls) {
  const st = $("done-status");
  st.textContent = text;
  st.className = "done-status " + cls;
  const bad = cls === "bad";
  $("done-mark").textContent = bad ? "!" : "✓";
  $("done-mark").classList.toggle("bad", bad);
}
function renderDoneMore() {
  $("done-timer").textContent = done.timer ? "Closes by itself in " + done.left + "…" : "";
}
function startDoneTimer() {
  stopDoneTimer();
  done.left = doneSeconds;
  done.timer = setInterval(() => {
    if (--done.left > 0) return renderDoneMore();
    closeDone();
  }, 1000);
  renderDoneMore();
}
function stopDoneTimer() {
  clearInterval(done.timer);
  done.timer = null;
  renderDoneMore();
}
function closeDone() {
  stopDoneTimer();
  $("done-sheet").hidden = true;
  done.r = null;
  done.song = null;
}
// Answered while the sheet is open: shown there, not as a toast.
function doneAck(m) {
  if ($("done-sheet").hidden || m.r !== done.r) return false;
  if (m.ok) {
    renderDone(m.why ? "It's in your list, but just for you. " + WHY_TEXT[m.why]
      : done.who ? "It's in your list, and we asked " + done.who + "."
      : "It's in your list. Listen for your name!", "ok");
    startDoneTimer();
  } else {
    renderDone(WHY_TEXT[m.why] || "The KJ's app said no to that.", "bad");
    $("done-undo").hidden = true;
    stopDoneTimer();
  }
  return true;
}
$("done-artist").addEventListener("click", () => {
  const song = done.song;
  closeDone();
  if (!song) return;
  showTab("songs");
  // Already looking at that artist's songs: stay put.
  if (browse.artist === song.sa && !$("search").value) return;
  $("search").value = "";
  $("search").blur();
  renderSearchClear();
  if (browse.artist !== null && history.state && history.state.artist !== undefined) {
    // From another list (favorites, popular): swap it, so Back still goes
    // to all the artists.
    browse.artist = song.sa;
    history.replaceState({ artist: song.sa }, "");
    renderResults();
    window.scrollTo(0, 0);
  } else {
    renderResults();
    openArtist(song.sa);
  }
});
$("done-more").addEventListener("click", () => { closeDone(); showTab("songs"); goHome(); });
$("done-line").addEventListener("click", () => { closeDone(); showTab("line"); });
$("done-sheet").addEventListener("click", (e) => { if (e.target === $("done-sheet")) closeDone(); });
// "Oops": takes the song just asked for off again. Still waiting to send,
// it's simply dropped; sent, its entry is taken off once the app's list
// (which follows the answer) has it.
let undoSong = null, undoReq = null;
$("done-undo").addEventListener("click", () => {
  const { r, song } = done;
  closeDone();
  if (!song) return;
  const i = saved.outbox.findIndex((m) => m.r === r);
  if (i >= 0 && !inFlight.has(r)) {
    saved.outbox.splice(i, 1);
    saveSaved();
    renderMine();
    renderResults();
  } else {
    undoSong = song.n;
    undoReq = r;
    undoNow();
  }
  toast("OK, “" + song.t + "” is off your list.");
});
function undoNow() {
  if (undoSong === null || !state.you) return;
  // The newest entry for that song: an earlier request for it stays.
  const mine = (state.you.songs || []).filter((x) => x.number === undoSong);
  if (!mine.length) return;
  request({ t: "remove", entry: mine[mine.length - 1].entry });
  undoSong = null;
}

let toastTimer = null;
function toast(t, ms = 3500) {
  const e = $("toast");
  e.textContent = t;
  e.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { e.hidden = true; }, ms);
}

// ---- choosing another name ----------------------------------------------------------
//
// Nobody is made "Amy 2": if the name is taken, the guest is asked what to
// call them, or says they're that Amy (a phone that forgot them; the KJ is
// asked). The same sheet changes a name later, from the Me tab.

// "join" (not in yet), "pick" (the KJ said they're not who they said),
// "change", or null: closed.
let naming = null;
let pickLater = false;
function openNaming(mode, name, ideas, me) {
  const fresh = naming !== mode;
  naming = mode;
  const change = mode === "change";
  $("name-title").textContent = change ? "Change your name" : "There's already a singer called " + name + "!";
  $("name-hint").textContent = change
    ? "The KJ calls it out and shows it on the screen."
    : "What should we call you? Tap one, or type your own.";
  if (fresh) $("name-new").value = change ? name : "";
  $("name-new").placeholder = change ? "" : name + " B";
  nameError(!fresh && mode === "join" ? "That one's taken too." : "");
  $("name-ideas").replaceChildren(...ideas.map((idea) => {
    const b = el("button", "", idea);
    b.type = "button";
    b.addEventListener("click", () => chooseName(idea));
    return b;
  }));
  $("name-me").hidden = !me;
  $("name-me").textContent = "That's me! I'm " + name;
  $("name-cancel").textContent = mode === "pick" ? "Later" : "Back";
  $("name-sheet").hidden = false;
  if (change) $("name-new").focus();
}
function closeNaming() { $("name-sheet").hidden = true; naming = null; }
function nameError(t) {
  $("name-error").textContent = t;
  $("name-error").hidden = !t;
}
// The app says the name they gave is somebody's.
function nameInUse(m) {
  delete saved.token;
  saveSaved();
  state.me = false;
  state.joined = false;
  // Joined before the app could be reached: they can keep looking at songs.
  if (!saved.name) showView("join");
  openNaming("join", m.name, m.ideas || [], !!m.me);
}
function chooseName(name) {
  name = name.trim();
  if (!name) return nameError("Please type a name.");
  if (naming === "join") {
    state.me = false;
    state.name = name;
    if (state.connected && state.hostOnline) helloAs(name);
    else nameError("Not connected right now. Hang on, we'll keep trying.");
    return;
  }
  if (name === state.name) return closeNaming();
  if (!canRequest()) return nameError("Not connected right now. Try again in a moment.");
  request({ t: "rename", name });
}
function renameAck(m, req) {
  if (m.ok) {
    if (naming) closeNaming();
    toast("You're " + req.name + " now.");
    return;
  }
  const why = {
    "name-taken": "Someone already has that name. Try another one.",
    "bad-name": "That name doesn't work. Try another one.",
    slow: "You've changed it a few times already. Try again in a few minutes.",
    "rename-off": "The KJ is keeping your name as it is. Ask them to change it.",
  }[m.why] || "That didn't work. Ask the KJ.";
  if (naming) nameError(why);
  else toast(why);
}
function renderNaming() {
  const you = state.you;
  $("me-change").hidden = !(you && you.rename);
  $("me-ask").hidden = !!(you && you.rename);
  if (!you || !you.pick_name) {
    pickLater = false;
    if (naming === "pick") closeNaming();
  } else if (!naming && !pickLater) {
    const name = you.name.replace(/ \(new phone\).*$/, "");
    openNaming("pick", name, ["Superstar " + name, "DJ " + name, name + " the Great", name + " from work"], false);
  }
}
$("me-change").addEventListener("click", () => openNaming("change", state.name, [], false));
$("name-me").addEventListener("click", () => {
  state.me = true;
  // (Another name may have been tried since.)
  state.name = $("name-me").textContent.replace("That's me! I'm ", "");
  if (state.connected && state.hostOnline) helloAs(state.name);
  else nameError("Not connected right now. Hang on, we'll keep trying.");
});
$("name-cancel").addEventListener("click", () => {
  if (naming === "pick") pickLater = true;
  if (naming === "join") {
    $("join-name").value = "";
    state.name = "";
    delete saved.name;
    saveSaved();
    showView("join");
  }
  closeNaming();
});
$("name-form").addEventListener("submit", (e) => { e.preventDefault(); chooseName($("name-new").value); });

$("join-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const name = $("join-name").value.trim();
  if (!name) return joinError("Please type a name.");
  $("join-error").hidden = true;
  state.name = name;
  state.me = false;
  if (state.connected && state.hostOnline) helloAs(name);
  else {
    // Browse meanwhile; we'll join when the KJ's app is reachable.
    saved.name = name;
    saveSaved();
    showView("app");
    renderStatus();
  }
});

// ---- start ------------------------------------------------------------------

function start() {
  if (ROOM && OLD_CODE) {
    // Lets the KJ's app say so too, so they print the new one.
    fetch("/r/" + ROOM + "/old-code").catch(() => {});
    return end("This QR code is out of date.", "Ask the KJ for the new one.");
  }
  if (!ROOM || !saved.key || !window.crypto || !crypto.getRandomValues || (!SUBTLE && !saved.local)) {
    return end("This link isn't complete.", "Scan the QR code again. (The page needs the whole link, including the part after #.)");
  }
  if ("serviceWorker" in navigator) navigator.serviceWorker.register("/sw.js").catch(() => {});
  if (saved.token || saved.name) { showView("app"); }
  if (!SUBTLE) gcm().catch(() => {});
  loadLibrary().then(renderMine);
  renderStatus();
  connect();
}
start();
