// End-to-end test of the phone page in a real (headless) browser, against
// a relay running locally and a real room hosted by the desktop code.
//
//   1. cd relay && npx wrangler dev                       (the relay)
//   2. ABYSSAL_TEST_RELAY=http://127.0.0.1:8787 ABYSSAL_TEST_SECONDS=90 \
//      ABYSSAL_TEST_LINK_FILE=/tmp/link ABYSSAL_TEST_RESULT_FILE=/tmp/result \
//      cargo test host_a_room_for_a_browser_test -- --ignored   (the host)
//   3. node relay/test/phone-e2e.mjs /tmp/link /tmp/result <screenshot dir>
//
// Local-only mode (the app serves the page itself, unencrypted): skip
// step 1 and use ABYSSAL_TEST_RELAY=local in step 2, plus
// ABYSSAL_TEST_ADDRESS=<a non-loopback address of this computer>, so the
// page isn't on localhost (which browsers treat as secure) but plain http,
// as it is on a real phone.
//
// Needs Chromium (CHROME=/path/to/chrome to choose one). Uses only Node's
// built-in WebSocket and fetch: nothing to install.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";

const [linkFile, resultFile, shots = join(tmpdir(), "abyssal-phone-shots")] = process.argv.slice(2);
mkdirSync(shots, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let current = null;

async function waitFor(fn, what, ms = 15000) {
  const t = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - t > ms) {
      const where = current ? await current.eval(`location.href.replace(/#.*/, '') + ' | ' + document.body.innerText.slice(0, 300)`).catch((e) => String(e)) : "";
      throw new Error("timed out waiting for " + what + "\n  page: " + where);
    }
    await sleep(100);
  }
}

// ---- a minimal DevTools protocol client -------------------------------------

const chrome = process.env.CHROME || "chromium-browser";
const profile = mkdtempSync(join(tmpdir(), "abyssal-chrome-"));
const port = 9300 + Math.floor(Math.random() * 500);
const proc = spawn(chrome, [
  "--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`,
  "--no-first-run", "--no-default-browser-check", "--disable-gpu", "about:blank",
], { stdio: "ignore" });

const version = await waitFor(async () => {
  try { return await (await fetch(`http://127.0.0.1:${port}/json/version`)).json(); } catch { return null; }
}, "Chromium to start");
const browser = new WebSocket(version.webSocketDebuggerUrl);
await new Promise((r) => browser.addEventListener("open", r, { once: true }));
let nextId = 1;
const pending = new Map();
const listeners = [];
browser.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) {
    const { resolve, reject } = pending.get(m.id);
    pending.delete(m.id);
    m.error ? reject(new Error(JSON.stringify(m.error))) : resolve(m.result);
  } else if (m.method) for (const l of listeners) l(m);
});
function cdp(method, params = {}, sessionId) {
  const id = nextId++;
  browser.send(JSON.stringify({ id, method, params, sessionId }));
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}

/** A phone: its own browser profile (separate storage), phone-sized. */
async function phone(name) {
  const { browserContextId } = await cdp("Target.createBrowserContext");
  const { targetId } = await cdp("Target.createTarget", { url: "about:blank", browserContextId });
  const { sessionId } = await cdp("Target.attachToTarget", { targetId, flatten: true });
  const s = (m, p) => cdp(m, p, sessionId);
  await s("Page.enable");
  await s("Runtime.enable");
  await s("Network.enable");
  await s("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  const errors = [];
  listeners.push((m) => {
    if (m.sessionId !== sessionId) return;
    if (m.method === "Runtime.exceptionThrown") errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text);
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") errors.push(m.params.args.map((a) => a.value).join(" "));
  });
  const p = {
    name, errors,
    async eval(expr) {
      const r = await s("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
      if (r.exceptionDetails) throw new Error(name + ": " + (r.exceptionDetails.exception?.description || r.exceptionDetails.text));
      return r.result.value;
    },
    go: (url) => s("Page.navigate", { url }),
    reload: () => s("Page.reload", { ignoreCache: false }),
    text: (id) => p.eval(`document.getElementById(${JSON.stringify(id)}).textContent`),
    visible: (id) => p.eval(`(() => { const e = document.getElementById(${JSON.stringify(id)}); return !!e && !e.closest('[hidden]'); })()`),
    click: (sel) => p.eval(`document.querySelector(${JSON.stringify(sel)}).click()`),
    type: (id, v) => p.eval(`(() => { const e = document.getElementById(${JSON.stringify(id)}); e.value = ${JSON.stringify(v)}; e.dispatchEvent(new Event('input', {bubbles: true})); })()`),
    async shot(file) {
      const { data } = await s("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(shots, file), Buffer.from(data, "base64"));
    },
    offline: (on) => s("Network.emulateNetworkConditions", { offline: on, latency: 0, downloadThroughput: -1, uploadThroughput: -1 }),
  };
  return p;
}

// ---- the test ---------------------------------------------------------------

const link = await waitFor(() => existsSync(linkFile) && readFileSync(linkFile, "utf8").trim(), "the host's link");
console.log("link:", link.replace(/#k=.*/, "#k=…"));
const zoe = await phone("Zoë");
current = zoe;
try {
  await zoe.go(link);
  await waitFor(() => zoe.visible("view-join"), "the join form");
  await zoe.shot("1-join.png");
  await zoe.eval(`document.getElementById('join-name').value = 'Zoë'`);
  await zoe.click("#join-form button");
  await waitFor(() => zoe.visible("view-app"), "joining");
  await waitFor(async () => (await zoe.text("lib-status")).includes("songs"), "the song list");
  assert.match(await zoe.text("lib-status"), /1,999 songs/);
  assert.equal(await zoe.text("room"), "Test Night");
  assert.equal(await zoe.text("status-text"), "Connected");

  // Search folds accents and "the".
  await zoe.type("search", "beyonce");
  await waitFor(async () => (await zoe.text("results")).includes("Halo"), "a search result");
  await zoe.shot("2-search.png");
  await zoe.click("#results li");
  await waitFor(() => zoe.visible("sheet"), "the song sheet");
  await zoe.shot("3-sheet.png");
  await zoe.click("#sheet-sing");
  await waitFor(async () => (await zoe.text("mine-count")) === "(1)", "the song in my list");
  await zoe.type("search", "#5");
  await waitFor(async () => (await zoe.text("results")).includes("Hey Jude"), "search by number");
  await zoe.click("#results li");
  await zoe.click("#sheet-sing");
  await waitFor(async () => (await zoe.text("mine-count")) === "(2)", "a second song");

  // My songs: reorder.
  await zoe.click('#tabs button[data-tab="mine"]');
  await waitFor(async () => (await zoe.eval(`document.querySelectorAll('#mine li button').length`)) === 6, "both songs confirmed by the app");
  assert.match(await zoe.text("mine"), /Halo.*Hey Jude/);
  await zoe.click("#mine li:nth-child(2) button[aria-label=Earlier]");
  await waitFor(async () => /Hey Jude.*Halo/.test(await zoe.text("mine")), "the reorder");
  await zoe.shot("4-mine.png");

  // The line-up: the walk-up singer is singing, Zoë is next.
  await zoe.click('#tabs button[data-tab="line"]');
  await waitFor(async () => (await zoe.text("now")).includes("Walk Up"), "someone singing");
  await waitFor(async () => (await zoe.text("place")) === "You're up next!", "my place");
  await zoe.shot("5-line.png");

  // Show the KJ.
  await zoe.click('#tabs button[data-tab="songs"]');
  await zoe.type("search", "africa");
  await waitFor(async () => (await zoe.text("results")).includes("Africa"), "Africa");
  await zoe.click("#results li");
  await zoe.click("#sheet-show");
  assert.equal(await zoe.text("card-num"), "#2");
  assert.equal(await zoe.text("card-name"), "Zoë");
  await zoe.shot("6-card.png");
  await zoe.click("#card");

  // Asking for a song that isn't in the list.
  await zoe.type("search", "Rosanna");
  await waitFor(async () => (await zoe.text("lib-status")) === "No songs match.", "no match");
  assert.ok(await zoe.visible("ask-box"));
  await zoe.click("#ask-open");
  assert.equal(await zoe.eval(`document.getElementById('ask-title').value`), "Rosanna");
  await zoe.eval(`document.getElementById('ask-artist').value = 'Toto'`);
  await zoe.eval(`document.getElementById('ask-note').value = 'the live one'`);
  await zoe.shot("6b-ask.png");
  await zoe.click("#ask-form button[type=submit]");
  await waitFor(async () => (await zoe.text("toast")).includes("Sent to the KJ"), "the request sent");
  assert.equal(await zoe.visible("ask-sheet"), false);

  // Offline: the request waits in the outbox, then goes once (and only
  // once) when the connection is back.
  await zoe.offline(true);
  await zoe.eval(`state.ws.close()`);
  await waitFor(async () => (await zoe.text("status-text")) === "Reconnecting…", "losing the connection");
  await zoe.type("search", "bohemian");
  await waitFor(async () => (await zoe.text("results")).includes("Bohemian"), "search while offline");
  await zoe.click("#results li");
  await zoe.click("#sheet-sing");
  await zoe.click('#tabs button[data-tab="mine"]');
  await waitFor(async () => (await zoe.text("mine")).includes("Waiting to send"), "the outbox");
  assert.ok(await zoe.visible("banner"));
  await zoe.shot("7-offline.png");
  await zoe.offline(false);
  await zoe.eval(`state.backoff = 100`);
  await waitFor(async () => (await zoe.text("status-text")) === "Connected", "reconnecting", 20000);
  await waitFor(async () => !(await zoe.text("mine")).includes("Waiting to send"), "the outbox to empty");
  await waitFor(async () => (await zoe.text("mine-count")) === "(3)", "three songs");

  // A reload keeps who you are (the token) and the saved song list.
  await zoe.reload();
  await waitFor(async () => (await zoe.eval(`document.readyState`)) === "complete", "reload");
  await waitFor(async () => (await zoe.text("status-text")) === "Connected", "reconnected after reload");
  await waitFor(async () => (await zoe.text("mine-count")) === "(3)", "my songs after reload");
  assert.equal(await zoe.eval(`state.name`), "Zoë");

  // Another phone can't take Zoë's name.
  const other = await phone("other");
  await other.go(link);
  await waitFor(() => other.visible("view-join"), "the second phone's join form");
  await other.eval(`document.getElementById('join-name').value = 'zoë'`);
  await other.click("#join-form button");
  await waitFor(() => other.visible("join-error"), "the name-taken message");
  assert.match(await other.text("join-error"), /already has that name/);
  if (link.includes("#k=")) {
    // A relay link without the key is refused before anything is sent.
    await other.go(link.replace(/#.*/, "#"));
    await other.eval(`localStorage.clear()`);
    await other.reload();
    await waitFor(() => other.visible("view-end"), "the incomplete-link message");
    assert.match(await other.text("end-text"), /isn't complete/);
    // ...even on a plain http relay (like this test's): only a "#local"
    // link means no encryption.
    assert.equal(await other.eval(`PLAIN`), false);
  } else {
    // Local-only mode: really an insecure page, so no Web Crypto at all.
    assert.equal(await other.eval(`window.isSecureContext`), false);
    assert.equal(await other.eval(`PLAIN`), true);
  }

  for (const p of [zoe, other]) assert.deepEqual(p.errors, [], p.name + " had page errors");
  console.log("browser steps passed; waiting for the host's result…");
  const result = JSON.parse(await waitFor(() => existsSync(resultFile) && readFileSync(resultFile, "utf8"), "the host's result", 120000));
  const z = result.singers.find((s) => s.name === "Zoë");
  assert.ok(z, JSON.stringify(result));
  // Hey Jude moved up; Halo; then Bohemian Rhapsody (sent from the outbox once).
  assert.deepEqual(z.songs, [5, 4, 1]);
  assert.deepEqual(result.guests, ["Zoë"]);
  assert.deepEqual(result.asks, [{ artist: "Toto", title: "Rosanna", note: "the live one", from: "Zoë" }]);
  console.log("PASS", JSON.stringify(result));
} finally {
  browser.close();
  proc.kill();
  await sleep(300);
  rmSync(profile, { recursive: true, force: true });
}
