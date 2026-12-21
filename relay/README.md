# Abyssal relay

The relay passes messages between Abyssal CDG Creator's Host mode (the
karaoke host's desktop app) and guests' phones. With it, guests on any
network (venue Wi-Fi, guest Wi-Fi, mobile data) can request songs. It
also serves the phone page itself.

It's a [Cloudflare Worker](https://developers.cloudflare.com/workers/)
with one [Durable Object](https://developers.cloudflare.com/durable-objects/)
per room, using the WebSocket Hibernation API, so an idle room costs
nothing. The free Workers plan is plenty for one host's nights.

Most hosts don't need this folder: **⚙ Host settings → 📱 Phones → Set
one up on my Cloudflare account** uploads these same files (built into
the app) to the host's own Cloudflare account. This README is for people
who want to run or check the relay themselves.

With no internet at all, the app doesn't need a relay: its local-only
mode serves the same phone page (from `src/phone/`) to phones on its own
Wi-Fi and speaks the relay's side of the protocol itself
(`src/host/local.rs` in the app). Change the envelope here, and change it
there too.

## What the relay can and can't see

- **Messages are end-to-end encrypted** (AES-256-GCM) between the desktop
  and the phones. The key is in the part of the QR link after `#`, which
  browsers never send to a server, so the relay never has it. It sees
  only opaque strings, their sizes and timing, and the phones' IP
  addresses (as any web server does).
- **It stores nothing.** A room is just the live connections in one
  Durable Object. The only stored value is an alarm time that closes a
  room 15 minutes after its desktop disconnects.
- **Only the desktop can host its room.** The room ID is the first 22
  characters of base64url(SHA-256(secret)), and the desktop proves it holds
  the secret when it connects. The relay needs no accounts or storage to
  check that.
- The relay assigns each phone connection its ID. A phone can't send as
  another phone or read messages meant for another.
- **Trust:** the relay serves the phone page's code, so whoever runs the
  relay could change that code to read what guests type on it. That's why
  the default is a relay on your own account, and why this code is
  public: what Abyssal uploads is exactly what's here.

## Limits

| | |
|---|---|
| Message from a phone | 16 KB |
| Message from the desktop | 900 KB (bigger ones, like the song list, are split up) |
| Phones per room | 150 |
| Phones per room from one IP address | 60 |
| Messages from one phone | bursts of 20, then 2 a second (beyond that, a message is dropped and the phone is told to slow down) |
| A room after its desktop leaves | closed after 15 minutes |

`/k/<room>` serves the KJ's remote page (`phone/remote.html`, from 0.5.5;
`/health` says `"remote": 1`). It uses its own key, never the guests', and
the relay can't read it either.

The desktop app adds its own limits per guest (how fast they can send
anything, and how fast they can add songs) and cleans up names.

## Run it locally

You need [Node.js](https://nodejs.org/) 20 or later.

```sh
cd relay
npx wrangler dev          # serves http://127.0.0.1:8787
curl http://127.0.0.1:8787/health
```

In Abyssal, choose **My own relay**, enter `http://127.0.0.1:8787` and
press **Test connection**. A plain `http://` relay only works for phones
on the same computer (browsers need https for the page's encryption), so
it's for testing.

## Deploy it yourself

```sh
cd relay
npx wrangler login
npx wrangler deploy
```

Wrangler prints the relay's address (`https://abyssal-relay.<you>.workers.dev`).
Enter it under **My own relay**. To use your own domain, add a
[custom domain](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/)
to the Worker in the Cloudflare dashboard.

The `[[ratelimits]]` block in `wrangler.toml` limits how often one IP
address can start hosting. It matters only for a relay shared by many
hosts. Remove it if your account doesn't offer the binding; the relay
works without it.

## Tests

`test/phone-e2e.mjs` drives the phone page in headless Chromium against
a local relay and a room hosted by the real desktop code. The steps are
at the top of the file. The desktop side's tests are in
`src/host/relay.rs` and `src/host/phones.rs`; the ones that need a
running relay are `#[ignore]`d and read `ABYSSAL_TEST_RELAY`.

## Files

| File | What it is |
|---|---|
| `src/worker.js` | The Worker and the `Room` Durable Object: routing, limits, the envelope protocol (described at the top of the file). |
| `src/phone/index.html`, `phone.js`, `phone.css` | The phone page. All text is set with `textContent`, and the relay serves it with a strict Content-Security-Policy. |
| `src/phone/sw.js` | The page's service worker, so a reload works with a weak signal. |
| `src/phone/icon.svg` | The page's icon. |
| `wrangler.toml` | Worker configuration. |

## Versions

The relay's envelope protocol and the encrypted protocol inside it both
carry version numbers (`PROTO` in `worker.js`, `PROTOCOL` in `phone.js`,
`RELAY_PROTO` and `VERSION` in `src/host/protocol.rs`). The desktop's
**Test connection** checks the relay's version. A relay set up by the
app is marked with the app version that uploaded it, and the app offers
**Update the relay** after an upgrade.
