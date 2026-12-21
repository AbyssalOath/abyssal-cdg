// Abyssal relay: passes messages between Abyssal CDG Creator (the karaoke
// host's desktop app) and guests' phones, so guests on any network can
// request songs. See relay/README.md.
//
// What it can and can't see:
// - Everything between the desktop and the phones is encrypted end to end
//   with a room key that never reaches this server (it's in the part of
//   the QR link after "#", which browsers don't send). The relay sees only
//   opaque strings, their sizes and timing.
// - It stores nothing: a room is the live connections in one Durable
//   Object. The only stored value is an alarm time (to close a room whose
//   desktop has been gone for ROOM_GRACE_MS).
//
// Routes:
//   GET /                 a short page saying what this is
//   GET /health           {"ok":true,"proto":PROTO} (the app's Test connection)
//   GET /r/<room>         the phone page
//   GET /k/<room>         the KJ's remote page (its own key, see the app's remote.rs)
//   GET /p/<file>         the phone page's script, style and icon
//   GET /sw.js            the phone page's service worker (offline reload)
//   WS  /ws/<room>?role=host    the desktop (header X-Abyssal-Secret)
//   WS  /ws/<room>?role=guest   a phone
//
// The room ID is the first 22 characters of base64url(SHA-256(secret)), so
// only the desktop holding the secret can host a room, and the relay
// needs no account or storage to check it.
//
// Envelope (plain JSON; "d" is always ciphertext the relay can't read):
//   desktop -> relay  {"to":"<conn>","d":"..."}       one phone
//                     {"all":true,"d":"..."}          every phone
//                     ... either may add "part":[i,n] (a message split up)
//                     {"kick":"<conn>"}              disconnect one phone
//                     {"close":true}                 end the room
//   relay -> desktop  {"t":"hello","proto":PROTO,"guests":["<conn>",...]}
//                     {"t":"join","c":"<conn>"}  {"t":"leave","c":"<conn>"}
//                     {"t":"msg","c":"<conn>","d":"..."}
//   relay -> phone    {"t":"hello","proto":PROTO,"host":bool}
//                     {"t":"host","on":bool}
//                     {"t":"msg","d":"...","part":[i,n]?}
//                     {"t":"closed"} (then the socket closes, code 4001)
//   phone -> relay    {"d":"..."}
//                     ping (bare text; answered pong: is this still working?)
import { DurableObject } from "cloudflare:workers";
import PHONE_HTML from "./phone/index.html";
import PHONE_JS from "./phone/phone.js";
import PHONE_CSS from "./phone/phone.css";
import SW_JS from "./phone/sw.js";
import ICON_SVG from "./phone/icon.svg";
import REMOTE_HTML from "./phone/remote.html";
import REMOTE_JS from "./phone/remote.js";

/** Envelope protocol version. Bump on incompatible changes. */
const PROTO = 1;
/** Version of the KJ's remote page served here (0.5.5: 1). The app checks
 * it before showing a remote code. */
const REMOTE = 1;
/** Biggest message from a phone (they only send small requests). */
const MAX_GUEST_MSG = 16 * 1024;
/** Biggest message from the desktop (Cloudflare's WebSocket limit is 1 MiB). */
const MAX_HOST_MSG = 900 * 1024;
const MAX_GUESTS = 150;
/** Phones from one network address in one room (a venue's shared Wi-Fi
 * can put many guests behind one address, so this is generous). */
const MAX_GUESTS_PER_IP = 60;
/** A phone may send this many messages in a burst, refilled at RATE_PER_S. */
const BURST = 20;
const RATE_PER_S = 2;
/** A room whose desktop has been gone this long is closed. */
const ROOM_GRACE_MS = 15 * 60 * 1000;
const ROOM_RE = /^[A-Za-z0-9_-]{22}$/;

const SECURITY_HEADERS = {
  "x-content-type-options": "nosniff",
  "referrer-policy": "no-referrer",
  "x-frame-options": "DENY",
  "permissions-policy": "camera=(), microphone=(), geolocation=()",
};

function page(body, type, extra = {}) {
  return new Response(body, {
    headers: { "content-type": type, ...SECURITY_HEADERS, ...extra },
  });
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    const parts = url.pathname.split("/").filter(Boolean);
    if (req.method !== "GET") return new Response("method not allowed", { status: 405 });

    if (parts.length === 0) {
      return page(LANDING, "text/html; charset=utf-8", { "cache-control": "public, max-age=3600" });
    }
    if (parts[0] === "health" && parts.length === 1) {
      return page(JSON.stringify({ ok: true, proto: PROTO, app: "abyssal-relay", remote: REMOTE }), "application/json", {
        "cache-control": "no-store",
        "access-control-allow-origin": "*",
      });
    }
    if ((parts[0] === "r" || parts[0] === "k") && parts.length === 2 && ROOM_RE.test(parts[1])) {
      const wsOrigin = (url.protocol === "https:" ? "wss://" : "ws://") + url.host;
      return page(parts[0] === "k" ? REMOTE_HTML : PHONE_HTML, "text/html; charset=utf-8", {
        "cache-control": "no-cache",
        "content-security-policy":
          `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; ` +
          `connect-src 'self' ${wsOrigin}; manifest-src 'self'; worker-src 'self'; ` +
          `base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
      });
    }
    if (parts[0] === "p" && parts.length === 2) {
      const cache = { "cache-control": "no-cache" };
      if (parts[1] === "phone.js") return page(PHONE_JS, "text/javascript; charset=utf-8", cache);
      if (parts[1] === "remote.js") return page(REMOTE_JS, "text/javascript; charset=utf-8", cache);
      if (parts[1] === "phone.css") return page(PHONE_CSS, "text/css; charset=utf-8", cache);
      if (parts[1] === "icon.svg") return page(ICON_SVG, "image/svg+xml", cache);
    }
    if (parts[0] === "sw.js" && parts.length === 1) {
      return page(SW_JS, "text/javascript; charset=utf-8", { "cache-control": "no-cache" });
    }
    if (parts[0] === "ws" && parts.length === 2 && ROOM_RE.test(parts[1])) {
      if (req.headers.get("Upgrade") !== "websocket") {
        return new Response("expected a WebSocket", { status: 426 });
      }
      const role = url.searchParams.get("role");
      if (role === "host") {
        const secret = req.headers.get("X-Abyssal-Secret") || "";
        if (!(await secretMatches(secret, parts[1]))) {
          return new Response("not this room's host", { status: 403 });
        }
        // Optional, for a shared relay: limit how often one address can
        // start hosting (a binding configured in wrangler.toml).
        if (env.HOST_LIMIT) {
          const ip = req.headers.get("CF-Connecting-IP") || "unknown";
          const { success } = await env.HOST_LIMIT.limit({ key: ip });
          if (!success) return new Response("too many rooms from this address", { status: 429 });
        }
      } else if (role !== "guest") {
        return new Response("bad role", { status: 400 });
      }
      const stub = env.ROOMS.get(env.ROOMS.idFromName(parts[1]));
      return stub.fetch(req);
    }
    return new Response("not found", { status: 404, headers: SECURITY_HEADERS });
  },
};

/** Does SHA-256(secret) start with the room ID? Constant-time compare. */
async function secretMatches(secret, room) {
  if (secret.length < 32 || secret.length > 128) return false;
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(secret));
  const want = b64url(new Uint8Array(digest)).slice(0, 22);
  let diff = 0;
  for (let i = 0; i < 22; i++) diff |= want.charCodeAt(i) ^ room.charCodeAt(i);
  return diff === 0;
}

function b64url(bytes) {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function randomId() {
  const b = new Uint8Array(12);
  crypto.getRandomValues(b);
  return b64url(b);
}

export class Room extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    /** Per-phone rate limit buckets (lost on hibernation, which is fine). */
    this.buckets = new Map();
    // Phones check their connection with "ping". Cloudflare answers for the
    // room, without waking it.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(req) {
    const url = new URL(req.url);
    const role = url.searchParams.get("role");
    const ip = req.headers.get("CF-Connecting-IP") || "local";
    if (role === "guest") {
      const guests = this.ctx.getWebSockets("guest");
      if (guests.length >= MAX_GUESTS) return new Response("room full", { status: 429 });
      const fromIp = guests.filter((ws) => (ws.deserializeAttachment() || {}).ip === ip).length;
      if (fromIp >= MAX_GUESTS_PER_IP) return new Response("too many phones from this address", { status: 429 });
    }
    const [client, server] = Object.values(new WebSocketPair());
    if (role === "host") {
      for (const old of this.ctx.getWebSockets("host")) {
        try { old.close(4000, "replaced by a newer connection from the desktop"); } catch {}
      }
      this.ctx.acceptWebSocket(server, ["host"]);
      server.serializeAttachment({ role: "host" });
      await this.ctx.storage.deleteAlarm();
      const ids = this.ctx.getWebSockets("guest").map((ws) => ws.deserializeAttachment().c);
      server.send(JSON.stringify({ t: "hello", proto: PROTO, guests: ids }));
      this.toGuests({ t: "host", on: true });
    } else {
      const c = randomId();
      this.ctx.acceptWebSocket(server, ["guest", "c:" + c]);
      server.serializeAttachment({ role: "guest", c, ip });
      server.send(JSON.stringify({ t: "hello", proto: PROTO, host: this.hostOnline() }));
      this.toHost({ t: "join", c });
    }
    return new Response(null, { status: 101, webSocket: client });
  }

  hostOnline() {
    return this.ctx.getWebSockets("host").length > 0;
  }

  toHost(obj) {
    const s = JSON.stringify(obj);
    for (const ws of this.ctx.getWebSockets("host")) try { ws.send(s); } catch {}
  }

  toGuests(obj, only) {
    const s = JSON.stringify(obj);
    const list = only ? this.ctx.getWebSockets("c:" + only) : this.ctx.getWebSockets("guest");
    for (const ws of list) try { ws.send(s); } catch {}
  }

  /** Token bucket per phone connection. */
  allow(c) {
    const now = Date.now();
    let b = this.buckets.get(c);
    if (!b) { b = { tokens: BURST, at: now }; this.buckets.set(c, b); }
    b.tokens = Math.min(BURST, b.tokens + ((now - b.at) / 1000) * RATE_PER_S);
    b.at = now;
    if (b.tokens < 1) return false;
    b.tokens -= 1;
    return true;
  }

  async webSocketMessage(ws, msg) {
    const a = ws.deserializeAttachment() || {};
    if (typeof msg !== "string") return ws.close(1003, "text only");
    if (a.role === "guest") {
      if (msg.length > MAX_GUEST_MSG) return ws.close(1009, "message too big");
      if (!this.allow(a.c)) return ws.send(JSON.stringify({ t: "slow" }));
      let m;
      try { m = JSON.parse(msg); } catch { return; }
      if (typeof m.d !== "string") return;
      if (!this.hostOnline()) return ws.send(JSON.stringify({ t: "host", on: false }));
      this.toHost({ t: "msg", c: a.c, d: m.d });
      return;
    }
    // From the desktop.
    if (msg.length > MAX_HOST_MSG) return ws.close(1009, "message too big");
    let m;
    try { m = JSON.parse(msg); } catch { return; }
    if (m.close === true) {
      for (const g of this.ctx.getWebSockets("guest")) {
        try { g.send(JSON.stringify({ t: "closed" })); g.close(4001, "room closed"); } catch {}
      }
      return;
    }
    if (typeof m.kick === "string") {
      for (const g of this.ctx.getWebSockets("c:" + m.kick)) {
        try { g.close(4003, "removed by the host"); } catch {}
      }
      // Tell the desktop now rather than when the phone answers the close
      // (a second "leave" later is harmless).
      this.toHost({ t: "leave", c: m.kick });
      return;
    }
    if (typeof m.d !== "string") return;
    const out = { t: "msg", d: m.d };
    if (Array.isArray(m.part) && m.part.length === 2) out.part = [m.part[0] | 0, m.part[1] | 0];
    if (m.all === true) this.toGuests(out);
    else if (typeof m.to === "string") this.toGuests(out, m.to);
  }

  async webSocketClose(ws, code, reason) {
    const a = ws.deserializeAttachment() || {};
    if (a.role === "guest") {
      this.buckets.delete(a.c);
      this.toHost({ t: "leave", c: a.c });
    } else if (this.ctx.getWebSockets("host").every((h) => h === ws)) {
      // The desktop's last connection went (a replaced one doesn't count).
      this.toGuests({ t: "host", on: false });
      await this.ctx.storage.setAlarm(Date.now() + ROOM_GRACE_MS);
    }
  }

  async webSocketError(ws) {
    await this.webSocketClose(ws, 1006, "error");
  }

  async alarm() {
    if (this.hostOnline()) return;
    for (const g of this.ctx.getWebSockets("guest")) {
      try { g.send(JSON.stringify({ t: "closed" })); g.close(4001, "room closed"); } catch {}
    }
  }
}

const LANDING = `<!doctype html><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>Abyssal relay</title>
<style>body{font:16px/1.5 system-ui,sans-serif;max-width:36em;margin:3em auto;padding:0 1em;color:#222}</style>
<h1>Abyssal relay</h1>
<p>This server passes song requests between guests' phones and the karaoke host's
<a href="https://github.com/AbyssalOath/abyssal-cdg">Abyssal CDG Creator</a> app.</p>
<p>Messages are encrypted on the phone and in the app with a key this server never
receives, and nothing is stored. To join a karaoke room, scan the QR code on the screen
at the venue.</p>`;
