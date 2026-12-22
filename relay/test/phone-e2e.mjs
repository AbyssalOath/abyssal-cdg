// End-to-end test of the phone page in a real (headless) browser, against
// a relay running locally and a real room hosted by the desktop code.
//
//   1. cd relay && npx wrangler dev                       (the relay)
//   2. ABYSSAL_TEST_RELAY=http://127.0.0.1:8787 ABYSSAL_TEST_SECONDS=120 \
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
console.log("link:", link.replace(/k=.*/, "k=…"));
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

  // Browsing by artist: letters, then an artist's songs. "The Beatles"
  // sorts under B, like the songbook.
  assert.ok(await zoe.visible("browse"));
  // At first, every artist, under their letters.
  assert.equal(await zoe.eval(`document.querySelector('#letters button.active').textContent`), "All");
  assert.equal(await zoe.eval(`document.querySelectorAll('#browse-list li.artist').length`), 102);
  assert.equal(await zoe.eval(`document.querySelector('#browse-list li').textContent`), "A");
  assert.match(await zoe.eval(`document.querySelector('#browse-list li.artist').textContent`), /^ABBA1›$/);
  assert.equal(await zoe.eval(`[...document.querySelectorAll('#browse-list li.letter-head')].map((h) => h.textContent).join()`), "A,B,Q,T");
  assert.match(await zoe.text("browse-list"), /›BThe Beatles1›/);
  await zoe.shot("1-all-artists.png");
  // The letter strip down the side jumps through every artist; ↑ is the top.
  assert.ok(await zoe.visible("rail"));
  assert.equal(await zoe.eval(`document.querySelector('#rail button[data-l="Z"]').disabled`), true);
  await zoe.eval(`document.querySelector('#rail button[data-l="Q"]').click()`);
  await waitFor(async () => (await zoe.eval(`scrollY`)) > 1000, "jumped to Q");
  await zoe.eval(`document.querySelector('#rail button.top').click()`);
  await waitFor(async () => (await zoe.eval(`scrollY`)) === 0, "back to the top");
  // A letter: just its artists. "ABBA" plus "Artist 0" to "Artist 96".
  await zoe.eval(`[...document.querySelectorAll('#letters button')].find((b) => b.textContent === 'A').click()`);
  await waitFor(async () => (await zoe.eval(`document.querySelectorAll('#browse-list li').length`)) === 98, "the A artists");
  assert.match(await zoe.eval(`document.querySelector('#browse-list li').textContent`), /^ABBA1›$/);
  assert.equal(await zoe.eval(`document.querySelector('#letters button[aria-label$=" Z"]').disabled`), true);
  await zoe.eval(`[...document.querySelectorAll('#letters button')].find((b) => b.textContent === 'B').click()`);
  await waitFor(async () => (await zoe.text("browse-list")).includes("The Beatles"), "the B artists");
  assert.match(await zoe.text("browse-list"), /Beyoncé.*The Beatles|The Beatles.*Beyoncé/);
  await zoe.shot("1a-letters.png");
  await zoe.eval(`[...document.querySelectorAll('#browse-list li')].find((li) => li.textContent.includes('Beatles')).click()`);
  await waitFor(() => zoe.visible("artist-head"), "the artist's songs");
  assert.equal(await zoe.text("artist-name"), "The Beatles");
  assert.equal(await zoe.text("artist-count"), "1 song");
  assert.match(await zoe.text("browse-list"), /Hey Jude/);
  assert.equal(await zoe.visible("letters"), false);
  assert.equal(await zoe.visible("rail"), false);
  await zoe.shot("1b-artist.png");
  await zoe.click("#browse-list li");
  await waitFor(() => zoe.visible("sheet"), "the song sheet from browsing");
  assert.equal(await zoe.text("sheet-title"), "Hey Jude");
  // Star it: the KJ's app keeps it.
  assert.equal(await zoe.text("sheet-star"), "Add to my favorites");
  assert.equal(await zoe.visible("starred-open"), false);
  await zoe.click("#sheet-star");
  assert.match(await zoe.text("sheet-star"), /^In my favorites/);
  await waitFor(async () => (await zoe.eval(`JSON.stringify(state.you.stars || [])`)) === "[5]", "the star confirmed by the app");
  await new Promise((r) => setTimeout(r, 300));
  assert.match(await zoe.text("sheet-star"), /^In my favorites/, "still on once the app has answered");
  await zoe.shot("1c-star.png");
  await zoe.click("#sheet-cancel");
  assert.equal(await zoe.eval(`document.querySelectorAll('#browse-list .what .t .ic-star').length`), 1);
  // The phone's Back button goes back to the artists.
  await zoe.eval(`history.back()`);
  await waitFor(async () => (await zoe.visible("letters")) && !(await zoe.visible("artist-head")), "back to the letters");
  assert.equal(await zoe.eval(`document.querySelector('#letters button.active').textContent`), "B");
  // And "‹ All artists" does the same.
  await zoe.eval(`[...document.querySelectorAll('#browse-list li')].find((li) => li.textContent.includes('Beyonc')).click()`);
  await waitFor(() => zoe.visible("artist-head"), "another artist");
  await zoe.click("#artist-back");
  await waitFor(() => zoe.visible("letters"), "the letters again");
  // The starred songs, from above the letters.
  assert.equal(await zoe.text("starred-open"), "My favorite songs (1)");
  await zoe.click("#starred-open");
  await waitFor(() => zoe.visible("artist-head"), "the starred songs");
  assert.match(await zoe.text("browse-list"), /Hey Jude.*The Beatles/);
  await zoe.shot("1d-starred.png");
  await zoe.click("#artist-back");
  await waitFor(() => zoe.visible("letters"), "back from the starred songs");

  // Search folds accents and "the".
  await zoe.type("search", "beyonce");
  await waitFor(async () => (await zoe.text("results")).includes("Halo"), "a search result");
  await zoe.shot("2-search.png");
  await zoe.click("#results li");
  await waitFor(() => zoe.visible("sheet"), "the song sheet");
  await zoe.shot("3-sheet.png");
  assert.equal(await zoe.visible("sheet-again"), false);
  // A note for the KJ, a tap away.
  assert.ok(await zoe.visible("kj-note-box"));
  assert.equal(await zoe.visible("kj-note"), false);
  await zoe.click("#kj-note-open");
  await zoe.eval(`document.getElementById('kj-note').value = 'key down 2'`);
  await zoe.click("#sheet-sing");
  await waitFor(async () => (await zoe.text("mine-count")) === "(1)", "the song in my list");
  // A plain answer, and one tap back to the full song list.
  assert.ok(await zoe.visible("done-sheet"));
  assert.equal(await zoe.text("done-title"), "Halo");
  await waitFor(async () => (await zoe.text("done-status")).includes("in your list"), "the app's answer on the sheet");
  assert.equal(await zoe.visible("toast"), false);
  await zoe.shot("3b-done.png");
  // Walk Up is singing and Zoë is next: the big alert (and a buzz).
  await waitFor(() => zoe.visible("up-alert"), "the you're-up alert");
  assert.equal(await zoe.text("up-title"), "You're up next!");
  assert.match(await zoe.eval(`document.title`), /You're up next/);
  await zoe.shot("3c-up.png");
  await zoe.click("#up-ok");
  assert.equal(await zoe.visible("up-alert"), false);
  await zoe.click("#done-more");
  assert.equal(await zoe.visible("done-sheet"), false);
  assert.equal(await zoe.eval(`document.getElementById('search').value`), "");
  assert.ok(await zoe.visible("browse"));
  await zoe.type("search", "#5");
  await waitFor(async () => (await zoe.text("results")).includes("Hey Jude"), "search by number");
  await zoe.click("#results li");
  await zoe.click("#sheet-sing");
  await waitFor(async () => (await zoe.text("mine-count")) === "(2)", "a second song");

  // Your songs, on the line-up tab: reorder.
  await zoe.click("#done-line");
  assert.ok(await zoe.visible("tab-line"));
  await waitFor(async () => (await zoe.eval(`document.querySelectorAll('#mine li button').length`)) === 6, "both songs confirmed by the app");
  assert.match(await zoe.text("mine"), /Halo.*Hey Jude/);
  await zoe.click("#mine li:nth-child(2) button[aria-label=Earlier]");
  await waitFor(async () => /Hey Jude.*Halo/.test(await zoe.text("mine")), "the reorder");
  assert.match(await zoe.text("mine"), /Halo\s*Beyoncé\s*Note: key down 2/);
  // Reordering her own songs doesn't set the alert off again.
  assert.equal(await zoe.visible("up-alert"), false);
  assert.ok(await zoe.eval(`document.getElementById('buzz').checked`));

  // A photo, on the Me tab: a big camera-sized picture, shrunk on the phone to a small
  // square JPEG before it's sent.
  await zoe.click('#tabs button[data-tab="me"]');
  assert.equal(await zoe.text("me-name"), "Zoë");
  assert.ok(await zoe.visible("photo-box"));
  assert.match(await zoe.text("photo-status"), /Add a photo/);
  await zoe.eval(`(async () => {
    const c = document.createElement("canvas");
    c.width = 3000; c.height = 4000;
    const g = c.getContext("2d");
    const grad = g.createLinearGradient(0, 0, 3000, 4000);
    grad.addColorStop(0, "#c06"); grad.addColorStop(1, "#0bf");
    g.fillStyle = grad; g.fillRect(0, 0, 3000, 4000);
    g.fillStyle = "#fff"; g.beginPath(); g.arc(1500, 2000, 900, 0, 7); g.fill();
    const blob = await new Promise((r) => c.toBlob(r, "image/png"));
    await usePhotoFile(new File([blob], "IMG_0001.png", { type: "image/png" }));
  })()`);
  await waitFor(async () => (await zoe.text("photo-status")).includes("shows on the screen"), "the photo arriving");
  const sent = await zoe.eval(`localStorage.getItem("abyssal:photo").length * 0.75`);
  assert.ok(sent > 500 && sent <= 7500, "sent " + sent + " bytes");
  assert.equal(await zoe.eval(`document.getElementById('photo-img').naturalWidth`), 160);
  await zoe.shot("4-me.png");

  // The line-up: the walk-up singer is singing, Zoë is next.
  await zoe.click('#tabs button[data-tab="line"]');
  await waitFor(async () => (await zoe.text("now")).includes("Walk Up"), "someone singing");
  await waitFor(async () => (await zoe.text("place")) === "You're up next!", "my place");
  // Each of Zoë's turns, with its song.
  assert.equal(await zoe.eval(`document.querySelectorAll('#line li').length`), await zoe.eval(`state.you.songs.length`));
  assert.match(await zoe.text("line"), /Zoë\s*Hey Jude — The Beatles[\s\S]*Next/);
  // 5 minutes left of the walk-up's song, then 4 for Hey Jude.
  assert.match(await zoe.text("line"), /Halo — Beyoncé\s*You\s*~9 min/);
  // Cheers for the walk-up singer, added up and sent together.
  assert.ok(await zoe.visible("cheer"));
  assert.equal(await zoe.text("cheer-who"), "Cheer for Walk Up!");
  // The KJ's tip page, opening in a new tab.
  assert.ok(await zoe.visible("tip-link"));
  assert.equal(await zoe.text("tip-link"), "Tip the KJ!");
  assert.equal(await zoe.eval(`$("tip-link").href`), "https://example.com/tip?kj=1");
  assert.equal(await zoe.eval(`$("tip-link").target`), "_blank");
  for (const k of ["clap", "clap", "heart", "clap"]) await zoe.click(`[data-cheer=${k}]`);
  await zoe.shot("5-line.png");
  await sleep(1200); // (the cheers go out within a second)

  // The phone sleeps, and its connection dies without the page being told:
  // it still looks open, but nothing gets through either way.
  const goSilent = `(() => { const w = state.ws; w.send = () => {}; w.onmessage = null; w.onclose = null; window.deadWs = w; })()`;
  const screen = (on) => zoe.eval(`(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => ${on ? '"visible"' : '"hidden"'} });
    document.dispatchEvent(new Event("visibilitychange"));
  })()`);
  const working = async () => (await zoe.eval(`state.ws !== deadWs && canRequest()`)) && (await zoe.text("cheer-who")) === "Cheer for Walk Up!";
  await screen(false);
  await zoe.eval(goSilent);
  await zoe.eval(`state.rotation.react = null; hiddenAt -= 60000`); // slept a minute, before anyone sang
  await screen(true);
  await waitFor(working, "the cheers after sleeping, without a reload", 2500);
  assert.equal(await zoe.visible("cheer"), true);
  assert.equal(await zoe.visible("banner"), false);
  // Away for only a moment: checked, and replaced when there's no answer.
  // Meanwhile the cheers stay where they were, greyed out.
  await waitFor(() => zoe.eval(`state.pongs`), "an answer to a ping");
  await screen(false);
  await zoe.eval(goSilent);
  await screen(true);
  await waitFor(working, "the cheers after a moment away", 5500);
  // A working connection is kept.
  await zoe.eval(`window.deadWs = state.ws`);
  await screen(false);
  await screen(true);
  await sleep(3500);
  assert.equal(await zoe.eval(`state.ws === deadWs && canRequest()`), true);
  // Dead while the page is open: the regular check notices.
  await zoe.eval(goSilent);
  await zoe.eval(`ping(PONG_LIMIT)`);
  await waitFor(working, "the cheers after the regular check", 13000);
  // Reconnecting: the cheers are greyed out, not gone.
  await zoe.eval(`dropSocket(); renderStatus()`);
  assert.equal(await zoe.visible("cheer"), true);
  assert.equal(await zoe.text("cheer-who"), "Reconnecting…");
  assert.equal(await zoe.eval(`document.querySelector("[data-cheer=clap]").disabled`), true);
  await zoe.shot("5b-reconnecting.png");
  await zoe.eval(`reconnect()`);
  await waitFor(working, "the cheers back");
  // Scrolled to the bottom, the last singer clears the tab bar (until
  // 0.4.3 a page longer than the screen lost its end under it).
  await zoe.eval(`document.getElementById('line').append(...Array.from({ length: 30 }, (_, i) => { const li = document.createElement('li'); li.textContent = 'Filler ' + i; return li; }))`);
  await zoe.eval(`window.scrollTo(0, document.documentElement.scrollHeight)`);
  assert.ok(await zoe.eval(`document.querySelector('#line li:last-child').getBoundingClientRect().bottom <= document.getElementById('tabs').getBoundingClientRect().top`),
    "the end of the line-up hidden under the tab bar");
  await zoe.eval(`renderLine()`);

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
  // Tapping Songs while on it goes back to the start, from a search or an
  // artist's songs.
  await zoe.click('#tabs button[data-tab="songs"]');
  assert.equal(await zoe.eval(`document.getElementById('search').value`), "");
  assert.ok(await zoe.visible("letters"));
  await zoe.click("#browse-list li.artist");
  await waitFor(() => zoe.visible("artist-head"), "an artist's songs");
  await zoe.click('#tabs button[data-tab="songs"]');
  await waitFor(() => zoe.visible("letters"), "back to every artist");
  assert.equal(await zoe.eval(`browse.artist`), null);
  // Popular tonight: the song on stage and the songs in line.
  await waitFor(() => zoe.visible("popular-open"), "Popular tonight");
  await zoe.click("#popular-open");
  await waitFor(() => zoe.visible("artist-head"), "the popular songs");
  assert.match(await zoe.text("artist-name"), /Popular tonight/);
  assert.match(await zoe.text("browse-list"), /Dancing Queen/);
  assert.match(await zoe.text("browse-list"), /Halo/);
  await zoe.shot("1e-popular.png");
  await zoe.click("#artist-back");
  await waitFor(() => zoe.visible("letters"), "back from the popular songs");
  // Surprise me: a random song, and another.
  await zoe.click("#surprise");
  assert.ok(await zoe.visible("sheet"));
  assert.ok(await zoe.visible("sheet-again"));
  assert.ok((await zoe.text("sheet-title")).length > 0);
  await zoe.shot("1f-surprise.png");
  await zoe.click("#sheet-again");
  assert.ok(await zoe.visible("sheet"));
  await zoe.click("#sheet-cancel");
  // "Oops" right after asking takes the song off again.
  await zoe.type("search", "africa");
  await waitFor(async () => (await zoe.text("results")).includes("Africa"), "Africa again");
  await zoe.click("#results li");
  await zoe.click("#sheet-sing");
  await waitFor(async () => (await zoe.text("done-status")).includes("in your list"), "Africa in my list");
  assert.match(await zoe.text("done-timer"), /Closes by itself in \d/);
  // Toto has only this one song: no "More by".
  assert.equal(await zoe.visible("done-artist"), false);
  await zoe.click("#done-undo");
  assert.equal(await zoe.visible("done-sheet"), false);
  await waitFor(async () => (await zoe.text("mine-count")) === "(2)", "Africa off again");
  assert.doesNotMatch(await zoe.text("mine"), /Africa/);
  // From the search: "More by" opens that artist's songs.
  await zoe.type("search", "#98");
  await waitFor(async () => (await zoe.text("results")).includes("Song number 98"), "a song by Artist 1");
  // (The sheet as after Sing this, without asking for another song: the
  // app only takes a few in a row.)
  await zoe.eval(`openDone(library.byNum.get(98), "test")`);
  assert.equal(await zoe.text("done-artist"), "More by Artist 1");
  await zoe.shot("3d-more-by.png");
  await zoe.click("#done-artist");
  assert.equal(await zoe.visible("done-sheet"), false);
  assert.ok(await zoe.visible("artist-head"));
  assert.equal(await zoe.text("artist-name"), "Artist 1");
  assert.equal(await zoe.eval(`document.getElementById('search').value`), "");
  // Already in the artist's songs, scrolled down: the sheet closing by
  // itself leaves the guest where they were, and so does "More by".
  await zoe.eval(`window.scrollTo(0, 400)`);
  const y = await zoe.eval(`window.scrollY`);
  assert.ok(y > 300, "scrolled " + y);
  await zoe.eval(`doneSeconds = 1`);
  await zoe.click("#browse-list li:nth-child(6)");
  await zoe.click("#sheet-sing");
  await waitFor(async () => !(await zoe.visible("done-sheet")), "the sheet closing by itself", 8000);
  assert.equal(await zoe.eval(`browse.artist`), "artist 1");
  assert.equal(await zoe.eval(`window.scrollY`), y);
  await waitFor(async () => (await zoe.text("mine-count")) === "(3)", "a song by Artist 1 in my list");
  await zoe.eval(`doneSeconds = 60; openDone(library.byNum.get(195), "test")`);
  await zoe.click("#done-artist");
  assert.equal(await zoe.visible("done-sheet"), false);
  assert.equal(await zoe.eval(`browse.artist`), "artist 1");
  assert.equal(await zoe.eval(`window.scrollY`), y);
  // Taken off again from the line-up tab.
  await zoe.eval(`window.confirm = () => true`);
  for (const n of [3]) {
    await zoe.click(`#mine li:nth-child(3) button[aria-label=Remove]`);
    await waitFor(async () => (await zoe.text("mine-count")) === "(" + (n - 1) + ")", "a song off, " + (n - 1) + " left");
  }
  await zoe.click('#tabs button[data-tab="songs"]');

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

  // The KJ adds the song: Zoë's phone says so, and "Sing it!" opens it.
  await waitFor(() => zoe.visible("added-alert"), "the song-is-here alert");
  assert.equal(await zoe.text("added-title"), "Rosanna");
  assert.equal(await zoe.text("added-artist"), "Toto");
  assert.equal(await zoe.text("added-num"), "Song #2000");
  await zoe.shot("6c-added.png");
  await zoe.click("#added-sing");
  assert.equal(await zoe.visible("added-alert"), false);
  assert.ok(await zoe.visible("sheet"));
  assert.equal(await zoe.text("sheet-title"), "Rosanna");
  await zoe.shot("6d-added-sheet.png");
  await zoe.eval(`closeSheet()`);
  // Seen: not shown again, even after a reload.
  await waitFor(async () => (await zoe.eval(`(state.you.added || []).length`)) === 0, "the app hearing it was seen");
  await zoe.reload();
  await waitFor(async () => (await zoe.eval(`document.readyState`)) === "complete", "reload");
  await waitFor(async () => (await zoe.text("status-text")) === "Connected", "reconnected after reload");
  await sleep(1000);
  assert.equal(await zoe.visible("added-alert"), false);

  // Offline: the request waits in the outbox, then goes once (and only
  // once) when the connection is back.
  await zoe.offline(true);
  await zoe.eval(`state.ws.close()`);
  await waitFor(async () => (await zoe.text("status-text")) === "Reconnecting…", "losing the connection");
  await zoe.type("search", "bohemian");
  await waitFor(async () => (await zoe.text("results")).includes("Bohemian"), "search while offline");
  await zoe.click("#results li");
  await zoe.click("#sheet-sing");
  assert.match(await zoe.text("done-status"), /Not connected/);
  await zoe.click("#done-line");
  await waitFor(async () => (await zoe.text("mine")).includes("Waiting to send"), "the outbox");
  await waitFor(() => zoe.visible("banner"), "the banner", 6000);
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
  // Last here two days ago: still the same guest (until 0.4.1 a phone
  // forgot a day and a half after first joining, even mid-night).
  await zoe.eval(`(() => { const s = JSON.parse(localStorage.getItem(STORE)); s.at = Date.now() - 48 * 3600 * 1000; localStorage.setItem(STORE, JSON.stringify(s)); })()`);
  await zoe.reload();
  await waitFor(async () => (await zoe.eval(`document.readyState`)) === "complete", "reload after two days");
  await waitFor(async () => (await zoe.text("status-text")) === "Connected", "reconnected after two days");
  await waitFor(async () => (await zoe.text("mine-count")) === "(3)", "my songs after two days");
  assert.equal(await zoe.visible("view-join"), false);

  // Duets. Nobody else is here yet: no button. Then Bo joins.
  await zoe.click('#tabs button[data-tab="line"]');
  assert.equal(await zoe.eval(`document.querySelectorAll('.with-row').length`), 0);
  const bo = await phone("Bo");
  current = bo;
  await bo.go(link);
  await waitFor(() => bo.visible("view-join"), "Bo's join form");
  await bo.eval(`document.getElementById('join-name').value = 'Bo'`);
  await bo.click("#join-form button");
  await waitFor(async () => (await bo.text("lib-status")).includes("songs"), "Bo's song list");
  // Bo sang here on another night: his songs, once the KJ says it's him.
  await waitFor(() => bo.visible("before-ask"), "the songs-from-before button");
  assert.ok(await bo.visible("here-open"));
  await bo.shot("8-before.png");
  await bo.click("#before-ask");
  await waitFor(() => bo.eval(`document.getElementById('before-ask').disabled`), "waiting for the KJ");
  await waitFor(() => bo.visible("again-open"), "Bo's songs from before", 8000);
  assert.match(await bo.text("toast"), /The KJ said yes!/);
  assert.equal(await bo.visible("before-ask"), false);
  await bo.click("#again-open");
  assert.match(await bo.text("browse-list"), /Africa\s*Toto\s*In key \+2/);
  await bo.shot("8-again.png");
  await bo.click("#artist-back");
  await bo.click("#here-open");
  assert.match(await bo.text("artist-name"), /Popular here/);
  assert.match(await bo.text("browse-list"), /Hey Jude[\s\S]*Africa/);
  await bo.click("#artist-back");
  current = zoe;
  await waitFor(async () => (await zoe.eval(`document.querySelectorAll('.with-row').length`)) === 3, "Sing with someone, on each song");
  // Zoë asks Bo to sing Hey Jude with her.
  await zoe.click("#mine li:nth-child(1) .with-row");
  assert.ok(await zoe.visible("with-sheet"));
  assert.equal(await zoe.text("with-list"), "Bo");
  assert.equal(await zoe.visible("with-solo"), false);
  await zoe.shot("8a-with.png");
  await zoe.click("#with-list button");
  await waitFor(async () => (await zoe.text("mine")).includes("Asked Bo. No answer yet."), "Bo being asked");
  current = bo;
  await waitFor(() => bo.visible("invite-alert"), "the question on Bo's phone");
  assert.equal(await bo.text("invite-who"), "Zoë wants to sing with you!");
  assert.equal(await bo.text("invite-title"), "Hey Jude");
  // A tap meant for something else doesn't answer.
  await bo.click("#invite-no");
  assert.ok(await bo.visible("invite-alert"));
  await waitFor(() => bo.eval(`!document.getElementById('invite-yes').disabled`), "the buttons");
  await bo.shot("8b-invite.png");
  await bo.click("#invite-yes");
  assert.equal(await bo.visible("invite-alert"), false);
  // Bo has no song of his own, but Hey Jude is next: buzzed too.
  await waitFor(() => bo.visible("up-alert"), "Bo's you're-up alert");
  assert.equal(await bo.text("up-title"), "You're up next!");
  await bo.click("#up-ok");
  await bo.click('#tabs button[data-tab="line"]');
  assert.equal(await bo.text("place"), "You're up next!");
  assert.match(await bo.text("mine"), /Hey Jude\s*The Beatles\s*With Zoë/);
  assert.match(await bo.text("line"), /Zoë & Bo/);
  assert.equal(await bo.eval(`document.querySelectorAll('#line li.you').length`), 1);
  await bo.shot("8c-duet-line.png");
  current = zoe;
  await waitFor(async () => (await zoe.text("mine")).includes("With Bo"), "Bo's yes on Zoë's phone");
  assert.match(await zoe.text("toast"), /Bo said yes!/);
  await zoe.shot("8d-duet-yes.png");
  // Halo too: Bo says no, and can't be asked for it again.
  await zoe.click("#mine li:nth-child(2) .with-row");
  await zoe.click("#with-list button");
  await waitFor(() => bo.visible("invite-alert"), "the second question");
  await waitFor(() => bo.eval(`!document.getElementById('invite-no').disabled`), "the buttons again");
  await bo.click("#invite-no");
  await waitFor(async () => (await zoe.text("mine")).includes("Bo can't sing this one."), "Bo's no on Zoë's phone");
  await zoe.click("#mine li:nth-child(2) .with-row");
  await zoe.click("#with-list button");
  await waitFor(async () => (await zoe.text("toast")).includes("already said no"), "no is final");
  // From a song's sheet: Bo asks for Africa, with Zoë.
  current = bo;
  await bo.click('#tabs button[data-tab="songs"]');
  await bo.type("search", "africa");
  await waitFor(async () => (await bo.text("results")).includes("Africa"), "Bo finding Africa");
  await bo.click("#results li");
  assert.ok(await bo.visible("sheet-with"));
  assert.equal(await bo.text("sheet-key-text"), "Like last time: key +2");
  await bo.shot("8e-sheet.png");
  await bo.click("#sheet-with");
  await bo.click("#with-list button");
  await waitFor(async () => (await bo.text("done-status")) === "It's in your list, and we asked Zoë.", "the app's answer to Bo");
  await bo.shot("8f-done.png");
  await waitFor(() => zoe.visible("invite-alert"), "the question on Zoë's phone");
  await waitFor(() => zoe.eval(`!document.getElementById('invite-yes').disabled`), "Zoë's buttons");
  await zoe.click("#invite-yes");
  await waitFor(async () => (await bo.text("mine")).includes("With Zoë"), "Zoë's yes");
  // Back to a solo: Bo's own choice.
  await bo.click("#done-line");
  await bo.eval(`[...document.querySelectorAll('#mine .with-row')][0].click()`);
  await bo.click("#with-solo");
  await waitFor(async () => (await bo.text("mine")).match(/With Zoë/g)?.length === 1, "a solo again (and still in Hey Jude)");
  current = zoe;

  // Another phone with Zoë's name is asked for another one, not numbered.
  const other = await phone("other");
  await other.go(link);
  await waitFor(() => other.visible("view-join"), "the second phone's join form");
  await other.eval(`document.getElementById('join-name').value = 'zoë'`);
  await other.click("#join-form button");
  await waitFor(() => other.visible("name-sheet"), "the question what to call them");
  assert.match(await other.text("name-title"), /already a singer called zoë/);
  assert.match(await other.text("name-ideas"), /DJ zoë/);
  await other.shot("9-name.png");
  // Bo's is taken too; then back to the start.
  await other.eval(`document.getElementById('name-new').value = 'bo'`);
  await other.click("#name-form button[type=submit]");
  await waitFor(() => other.visible("name-error"), "that one's taken too");
  assert.equal(await other.text("name-me"), "That's me! I'm bo");
  await other.click("#name-cancel");
  assert.ok(await other.visible("view-join"));
  // "That's me!": in, and the KJ is asked. They say no: a name, please.
  await other.eval(`document.getElementById('join-name').value = 'zoë'`);
  await other.click("#join-form button");
  await waitFor(() => other.visible("name-me"), "That's me");
  await other.click("#name-me");
  await waitFor(() => other.visible("view-app"), "the second phone joining");
  assert.equal(await other.eval(`state.name`), "zoë (new phone)");
  assert.equal(await other.visible("name-sheet"), false);
  assert.match(await other.text("toast"), /We asked the KJ/);
  assert.equal(await other.text("mine-count"), "");
  await waitFor(() => other.visible("name-sheet"), "the KJ's no", 8000);
  await other.shot("9a-pick.png");
  await other.eval(`[...document.querySelectorAll('#name-ideas button')].find((b) => b.textContent === 'DJ zoë').click()`);
  await waitFor(async () => !(await other.visible("name-sheet")), "the name taken over");
  assert.equal(await other.eval(`state.name`), "DJ zoë");
  // Another name, from the Me tab. It's kept over a reload.
  await other.click('#tabs button[data-tab="me"]');
  await other.shot("9a-me.png");
  await other.click("#me-change");
  await other.eval(`document.getElementById('name-new').value = 'Bo'`);
  await other.click("#name-form button[type=submit]");
  await waitFor(() => other.visible("name-error"), "Bo's name refused");
  await other.shot("9a-change.png");
  await other.eval(`document.getElementById('name-new').value = 'Amy'`);
  await other.click("#name-form button[type=submit]");
  await waitFor(async () => (await other.text("me-name")) === "Amy", "Amy on the Me tab");
  await other.eval(`window.beforeReload = true`);
  await other.reload();
  await waitFor(() => other.eval(`!window.beforeReload && document.readyState === "complete" && state.joined`), "back in as Amy");
  assert.equal(await other.eval(`state.name`), "Amy");
  // What a phone shows while it waits for the KJ (with approval on).
  await other.eval(`state.pending = true; showView("app"); renderStatus()`);
  assert.equal(await other.text("status-text"), "Waiting for the KJ");
  assert.ok(await other.visible("pending"));
  await other.shot("9b-waiting.png");
  if (!link.includes("#local")) {
    // A relay link without the key is refused before anything is sent.
    await other.go(link.replace(/#.*/, "#"));
    await other.eval(`localStorage.clear()`);
    await other.reload();
    await waitFor(() => other.visible("view-end"), "the incomplete-link message");
    assert.match(await other.text("end-text"), /isn't complete/);
    assert.equal(await other.eval(`SUBTLE`), true);
  } else {
    // Wi-Fi only mode: really an insecure page, so no Web Crypto. Everything
    // above was sealed with gcm.js instead (the app opens nothing else).
    assert.equal(await other.eval(`window.isSecureContext`), false);
    assert.equal(await other.eval(`SUBTLE`), false);
    assert.equal(await other.eval(`typeof window.AbyssalGcm`), "function");
    // A code printed before 0.5.5 (no key) says it's out of date.
    await other.go(link.replace(/#.*/, "#local"));
    await other.eval(`localStorage.clear()`);
    await other.reload();
    await waitFor(() => other.visible("view-end"), "the old-code message");
    assert.match(await other.text("end-text"), /out of date/);
  }

  // The KJ's remote: its own code, the laptop's OK (the host test gives
  // it), then the remote's own key, kept for the next visit.
  const kj = await phone("KJ");
  await kj.go(readFileSync(linkFile + ".remote", "utf8").trim());
  await waitFor(() => kj.visible("view-ready"), "the remote, allowed");
  assert.equal(await kj.text("status-text"), "Connected");
  await waitFor(async () => (await kj.text("rm-now-name")) === "Walk Up", "what's on, on the remote");
  assert.equal(await kj.text("rm-vol"), "100%");
  assert.match(await kj.text("rm-up"), /1\. Zoë\s*Halo/);
  await kj.shot("20-remote.png");
  // Louder: shown at once, and what the app sends back agrees.
  await kj.click("#rm-vol-up");
  assert.equal(await kj.text("rm-vol"), "105%");
  await kj.click("#rm-pause");
  await waitFor(async () => (await kj.text("rm-pause")).includes("Resume"), "paused, on the remote");
  // Stop asks first; "No" sends nothing. Then yes.
  await kj.click("#rm-stop");
  assert.ok(await kj.visible("rm-confirm"));
  assert.match(await kj.text("rm-confirm-text"), /Stop Walk Up's song\?/);
  await kj.shot("21-remote-ask.png");
  await kj.click("#rm-confirm-no");
  assert.equal(await kj.visible("rm-confirm"), false);
  // The sound board: its pads, and stopping them.
  assert.equal(await kj.visible("rm-board"), true);
  assert.equal(await kj.text("rm-pads"), "ApplauseAir horn");
  await kj.click("#rm-pads button:nth-child(2)");
  await kj.click("#rm-pads-stop");
  await kj.shot("22-remote-pads.png");
  await kj.click("#rm-next");
  await kj.click("#rm-confirm-yes");
  await kj.click("#rm-db-down");
  // The last one can't go further down, nor the first up.
  assert.equal(await kj.eval(`document.querySelector("#rm-up li:nth-child(2) button:last-child").disabled`), true);
  assert.match(await kj.text("rm-up"), /2\. Bo \(on a break\)Africa/);
  // Cy has no song yet: not in the rotation, so no arrows.
  assert.match(await kj.text("rm-up"), /3\. CyNo song yet$/);
  assert.equal(await kj.eval(`document.querySelectorAll("#rm-up li:nth-child(3) button").length`), 0);
  await kj.click("#rm-up li:first-child button:last-child");
  await sleep(500);
  await waitFor(async () => (await kj.text("rm-vol")) === "105%", "the volume, from the app");
  // The pairing key isn't left in the address.
  assert.equal(await kj.eval(`location.hash`), "");
  assert.equal(await kj.eval(`typeof JSON.parse(localStorage.getItem(STORE)).key`), "string");
  await kj.eval(`window.beforeReload = true`);
  await kj.reload();
  await waitFor(() => kj.eval(`!window.beforeReload && document.readyState === "complete"`), "the remote reloaded");
  await waitFor(() => kj.visible("view-ready"), "the remote, back on its own key");
  // A guest's page can't read what the remote is sent, nor the reverse.
  assert.equal(await kj.eval(`saved.key !== undefined && saved.key.length`), 43);
  // Then the KJ presses Disconnect on the laptop: the phone is told, and
  // forgets the key.
  await waitFor(() => kj.visible("view-end"), "the remote, disconnected");
  assert.equal(await kj.text("end-text"), "The laptop disconnected this phone.");
  assert.equal(await kj.eval(`JSON.parse(localStorage.getItem(STORE)).key`), undefined);

  for (const p of [zoe, bo, other, kj]) assert.deepEqual(p.errors, [], p.name + " had page errors");
  writeFileSync(resultFile + ".done", "");
  console.log("browser steps passed; waiting for the host's result…");
  const result = JSON.parse(await waitFor(() => existsSync(resultFile) && readFileSync(resultFile, "utf8"), "the host's result", 120000));
  const z = result.singers.find((s) => s.name === "Zoë");
  assert.ok(z, JSON.stringify(result));
  // Hey Jude moved up; Halo; then Bohemian Rhapsody (sent from the outbox once).
  assert.deepEqual(z.songs, [5, 4, 1]);
  assert.deepEqual(z.with, ["Bo", null, null]);
  const b = result.singers.find((s) => s.name === "Bo");
  assert.deepEqual([b.songs, b.with, b.keys], [[2], [null], [2]]);
  assert.deepEqual(result.guests, ["Zoë", "Bo", "Amy"]);
  assert.deepEqual(result.photos, ["Zoë"]);
  assert.deepEqual(result.stars, { "Zoë": [5] });
  assert.deepEqual(result.asks, [{ artist: "Toto", title: "Rosanna", note: "the live one", from: "Zoë" }]);
  assert.equal(result.added, 0);
  // The app noticed the old Wi-Fi only code (and only in that mode).
  assert.equal(result.old_code, link.includes("#local"));
  // The laptop was asked once, and the remote connected twice (the reload).
  assert.match(result.remote_asked, /^(A phone|Android phone|iPhone)$/);
  assert.equal(result.remote_ready, 2);
  assert.deepEqual(result.remote_cmds, [
    "Ready", "Volume { v: 105 }", "Pause", "Pad { id: 4 }", "PadsStop", "Next", "SongDb { db: -1 }",
    "Move { singer: 7, up: false }", "Ready",
  ]);
  assert.deepEqual(result.cheers, [3, 0, 1, 0, 0]);
  console.log("PASS", JSON.stringify(result));
} finally {
  writeFileSync(resultFile + ".done", "");
  browser.close();
  proc.kill();
  await sleep(300);
  rmSync(profile, { recursive: true, force: true });
}
