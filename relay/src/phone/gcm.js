// AES-256-GCM for the phone page in Wi-Fi only mode, where the page is plain
// http and browsers don't offer Web Crypto. Everywhere else the page uses
// Web Crypto, and doesn't load this file.
//
// It's the `gcm` of noble-ciphers 2.5.0 (https://github.com/paulmillr/noble-ciphers,
// audited), unchanged, bundled into one file. Its license is below.
//
//   npm install @noble/ciphers@2.5.0 esbuild
//   echo 'import { gcm } from "@noble/ciphers/aes.js"; globalThis.AbyssalGcm = gcm;' > entry.js
//   npx esbuild entry.js --bundle --format=iife --target=es2019 --legal-comments=inline --outfile=gcm.js
// then this comment put on top.
//
// The MIT License (MIT)
//
// Copyright (c) 2022 Paul Miller (https://paulmillr.com)
// Copyright (c) 2016 Thomas Pornin <pornin@bolet.org>
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the “Software”), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.
(() => {
  var __getOwnPropNames = Object.getOwnPropertyNames;
  var __esm = (fn, res, err) => function __init() {
    if (err) throw err[0];
    try {
      return fn && (res = (0, fn[__getOwnPropNames(fn)[0]])(fn = 0)), res;
    } catch (e) {
      throw err = [e], e;
    }
  };
  var __commonJS = (cb, mod) => function __require() {
    try {
      return mod || (0, cb[__getOwnPropNames(cb)[0]])((mod = { exports: {} }).exports, mod), mod.exports;
    } catch (e) {
      throw mod = 0, e;
    }
  };

  // node_modules/@noble/ciphers/utils.js
  function isBytes(a) {
    return a instanceof Uint8Array || ArrayBuffer.isView(a) && a.constructor.name === "Uint8Array" && "BYTES_PER_ELEMENT" in a && a.BYTES_PER_ELEMENT === 1;
  }
  function anumber(n, title = "") {
    if (typeof n !== "number")
      throw new TypeError(atitle(title) + "expected number, got " + typeof n);
    if (!Number.isSafeInteger(n) || n < 0)
      throw new RangeError(atitle(title) + "expected integer >= 0, got " + n);
    return n;
  }
  function abytes(value, length, title = "") {
    if (isBytes(value) && (length === void 0 || value.length === length))
      return value;
    if (length !== void 0)
      anumber(length, "length");
    const bytes = isBytes(value);
    const ofLen = length !== void 0 ? ` of length ${length}` : "";
    const got = bytes ? `length=${value.length}` : `type=${typeof value}`;
    const message = atitle(title) + "expected Uint8Array" + ofLen + ", got " + got;
    if (!bytes)
      throw new TypeError(message);
    throw new RangeError(message);
  }
  function clean(...arrays) {
    for (let i = 0; i < arrays.length; i++) {
      arrays[i].fill(0);
    }
  }
  function byteSwap(word) {
    return word << 24 & 4278190080 | word << 8 & 16711680 | word >>> 8 & 65280 | word >>> 24 & 255;
  }
  function equalBytes(a, b) {
    a = abytes(a);
    b = abytes(b);
    if (a.length !== b.length)
      return false;
    let diff = 0;
    for (let i = 0; i < a.length; i++)
      diff |= a[i] ^ b[i];
    return diff === 0;
  }
  function _checkExtraAAD(args, withAAD, start = 0) {
    for (let i = start; i < args.length; i++) {
      if (isBytes(args[i]))
        throw new TypeError(withAAD ? "AAD expected as a single argument" : "AAD not supported");
    }
  }
  function _consumeEncryption(consumed) {
    if (!consumed)
      return true;
    const error = new Error("cannot encrypt() twice with same key + nonce");
    Object.defineProperty(error, "code", { value: "ERR_CIPHER_ENCRYPT_TWICE" });
    throw error;
  }
  function copyBytes(bytes) {
    abytes(bytes);
    const res = new Uint8Array(bytes.length);
    res.set(bytes);
    return res;
  }
  var atitle, isLE, wrapCipher;
  var init_utils = __esm({
    "node_modules/@noble/ciphers/utils.js"() {
      /*! noble-ciphers - MIT License (c) 2023 Paul Miller (paulmillr.com) */
      atitle = (title) => title ? `"${title}" ` : "";
      isLE = /* @__PURE__ */ (() => new Uint8Array(new Uint32Array([287454020]).buffer)[0] === 68)();
      wrapCipher = /* @__NO_SIDE_EFFECTS__ */ (params, constructor) => {
        function wrappedCipher(key, ...args) {
          abytes(key, void 0, "key");
          if (params.nonceLength !== void 0) {
            const nonce = args[0];
            abytes(nonce, params.varSizeNonce ? void 0 : params.nonceLength, "nonce");
            args[0] = copyBytes(nonce);
          }
          const tagl = params.tagLength;
          const aadStart = params.nonceLength !== void 0 ? 1 : 0;
          if (!params.withAAD)
            _checkExtraAAD(args, false, aadStart);
          if (params.withAAD && args[aadStart] !== void 0)
            abytes(args[aadStart], void 0, "AAD");
          const cipher = constructor(key, ...args);
          const checkOutput = (fnLength, output) => {
            if (output !== void 0) {
              if (fnLength !== 2)
                throw new TypeError("cipher output not supported");
              abytes(output, void 0, "output");
            }
          };
          let consumed = false;
          const wrCipher = {
            encrypt(data, output) {
              consumed = _consumeEncryption(consumed);
              abytes(data, void 0, "data");
              checkOutput(cipher.encrypt.length, output);
              return cipher.encrypt(data, output);
            },
            decrypt(data, output) {
              abytes(data, void 0, "data");
              if (tagl && data.length < tagl)
                throw new Error('"ciphertext" expected length >= tagLength=' + tagl);
              checkOutput(cipher.decrypt.length, output);
              return cipher.decrypt(data, output);
            }
          };
          return wrCipher;
        }
        Object.assign(wrappedCipher, params);
        return wrappedCipher;
      };
    }
  });

  // node_modules/@noble/ciphers/_polyval.js
  function fillTables(w0, w1, w2, w3, tables, bits, h0, h1, h2, h3) {
    const n = 1 << bits;
    for (let t = 0; t < tables; t++) {
      const off = t * n;
      w0[off] = 0;
      w1[off] = 0;
      w2[off] = 0;
      w3[off] = 0;
      for (let bit = n >>> 1; bit >= 1; bit >>>= 1) {
        const idx = off + bit;
        w0[idx] = h0;
        w1[idx] = h1;
        w2[idx] = h2;
        w3[idx] = h3;
        const m = -(h3 & 1);
        h3 = h3 >>> 1 | h2 << 31;
        h2 = h2 >>> 1 | h1 << 31;
        h1 = h1 >>> 1 | h0 << 31;
        h0 = h0 >>> 1 ^ 3774873600 & m;
      }
      for (let i = 2; i < n; i <<= 1) {
        const bi = off + i;
        const b0 = w0[bi];
        const b1 = w1[bi];
        const b2 = w2[bi];
        const b3 = w3[bi];
        for (let j = 1; j < i; j++) {
          const ji = off + j;
          const di = bi + j;
          w0[di] = b0 ^ w0[ji];
          w1[di] = b1 ^ w1[ji];
          w2[di] = b2 ^ w2[ji];
          w3[di] = b3 ^ w3[ji];
        }
      }
    }
  }
  function mulBlock(w0, w1, w2, w3, big, s0, s1, s2, s3) {
    let z0 = 0;
    let z1 = 0;
    let z2 = 0;
    let z3 = 0;
    for (let wi = 3; wi >= 0; wi--) {
      let w = wi === 3 ? s3 : wi === 2 ? s2 : wi === 1 ? s1 : s0;
      if (big) {
        if (wi < 3) {
          const a = z3;
          z3 = z2;
          z2 = z1;
          z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
          z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        }
        const i0 = w >>> 24;
        const i1 = (w >>> 16 & 255) + 256;
        const i2 = (w >>> 8 & 255) + 512;
        const i3 = (w & 255) + 768;
        z0 ^= w0[i0] ^ w0[i1] ^ w0[i2] ^ w0[i3];
        z1 ^= w1[i0] ^ w1[i1] ^ w1[i2] ^ w1[i3];
        z2 ^= w2[i0] ^ w2[i1] ^ w2[i2] ^ w2[i3];
        z3 ^= w3[i0] ^ w3[i1] ^ w3[i2] ^ w3[i3];
      } else {
        for (let k = 0; k < 4; k++) {
          const r = R8[z3 & 255];
          z3 = z3 >>> 8 | z2 << 24;
          z2 = z2 >>> 8 | z1 << 24;
          z1 = z1 >>> 8 | z0 << 24;
          z0 = z0 >>> 8 ^ r;
          const hi = w >>> 4 & 15;
          const lo = (w & 15) + 16;
          z0 ^= w0[hi] ^ w0[lo];
          z1 ^= w1[hi] ^ w1[lo];
          z2 ^= w2[hi] ^ w2[lo];
          z3 ^= w3[hi] ^ w3[lo];
          w >>>= 8;
        }
      }
    }
    ST[0] = z0;
    ST[1] = z1;
    ST[2] = z2;
    ST[3] = z3;
  }
  function qm8ScratchBlocks(data, fullBytes, rev) {
    let s0 = ST[0], s1 = ST[1], s2 = ST[2], s3 = ST[3];
    if (!rev) {
      for (let p = 0; p < fullBytes; p += 16) {
        let i0 = s3 >>> 24 ^ data[p + 12], i1 = ((s3 >>> 16 ^ data[p + 13]) & 255) + 256;
        let i2 = ((s3 >>> 8 ^ data[p + 14]) & 255) + 512, i3 = ((s3 ^ data[p + 15]) & 255) + 768;
        let z0 = W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3], z1 = W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        let z2 = W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3], z3 = W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
        let a = z3;
        z3 = z2;
        z2 = z1;
        z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
        z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        i0 = s2 >>> 24 ^ data[p + 8];
        i1 = ((s2 >>> 16 ^ data[p + 9]) & 255) + 256;
        i2 = ((s2 >>> 8 ^ data[p + 10]) & 255) + 512;
        i3 = ((s2 ^ data[p + 11]) & 255) + 768;
        z0 ^= W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3];
        z1 ^= W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        z2 ^= W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3];
        z3 ^= W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
        a = z3;
        z3 = z2;
        z2 = z1;
        z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
        z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        i0 = s1 >>> 24 ^ data[p + 4];
        i1 = ((s1 >>> 16 ^ data[p + 5]) & 255) + 256;
        i2 = ((s1 >>> 8 ^ data[p + 6]) & 255) + 512;
        i3 = ((s1 ^ data[p + 7]) & 255) + 768;
        z0 ^= W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3];
        z1 ^= W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        z2 ^= W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3];
        z3 ^= W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
        a = z3;
        z3 = z2;
        z2 = z1;
        z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
        z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        i0 = s0 >>> 24 ^ data[p];
        i1 = ((s0 >>> 16 ^ data[p + 1]) & 255) + 256;
        i2 = ((s0 >>> 8 ^ data[p + 2]) & 255) + 512;
        i3 = ((s0 ^ data[p + 3]) & 255) + 768;
        s0 = z0 ^ W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3];
        s1 = z1 ^ W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        s2 = z2 ^ W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3];
        s3 = z3 ^ W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
      }
    } else {
      for (let p = 0; p < fullBytes; p += 16) {
        let i0 = s3 >>> 24 ^ data[p + 3], i1 = ((s3 >>> 16 ^ data[p + 2]) & 255) + 256;
        let i2 = ((s3 >>> 8 ^ data[p + 1]) & 255) + 512, i3 = ((s3 ^ data[p]) & 255) + 768;
        let z0 = W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3], z1 = W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        let z2 = W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3], z3 = W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
        let a = z3;
        z3 = z2;
        z2 = z1;
        z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
        z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        i0 = s2 >>> 24 ^ data[p + 7];
        i1 = ((s2 >>> 16 ^ data[p + 6]) & 255) + 256;
        i2 = ((s2 >>> 8 ^ data[p + 5]) & 255) + 512;
        i3 = ((s2 ^ data[p + 4]) & 255) + 768;
        z0 ^= W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3];
        z1 ^= W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        z2 ^= W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3];
        z3 ^= W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
        a = z3;
        z3 = z2;
        z2 = z1;
        z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
        z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        i0 = s1 >>> 24 ^ data[p + 11];
        i1 = ((s1 >>> 16 ^ data[p + 10]) & 255) + 256;
        i2 = ((s1 >>> 8 ^ data[p + 9]) & 255) + 512;
        i3 = ((s1 ^ data[p + 8]) & 255) + 768;
        z0 ^= W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3];
        z1 ^= W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        z2 ^= W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3];
        z3 ^= W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
        a = z3;
        z3 = z2;
        z2 = z1;
        z1 = z0 ^ a << 31 ^ a << 30 ^ a << 25;
        z0 = a ^ a >>> 1 ^ a >>> 2 ^ a >>> 7;
        i0 = s0 >>> 24 ^ data[p + 15];
        i1 = ((s0 >>> 16 ^ data[p + 14]) & 255) + 256;
        i2 = ((s0 >>> 8 ^ data[p + 13]) & 255) + 512;
        i3 = ((s0 ^ data[p + 12]) & 255) + 768;
        s0 = z0 ^ W0[i0] ^ W0[i1] ^ W0[i2] ^ W0[i3];
        s1 = z1 ^ W1[i0] ^ W1[i1] ^ W1[i2] ^ W1[i3];
        s2 = z2 ^ W2[i0] ^ W2[i1] ^ W2[i2] ^ W2[i3];
        s3 = z3 ^ W3[i0] ^ W3[i1] ^ W3[i2] ^ W3[i3];
      }
    }
    ST[0] = s0;
    ST[1] = s1;
    ST[2] = s2;
    ST[3] = s3;
  }
  function _ghashScratchInit(h0, h1, h2, h3, totalLen) {
    ST[0] = 0;
    ST[1] = 0;
    ST[2] = 0;
    ST[3] = 0;
    const big = totalLen > BIG_THRESHOLD;
    fillTables(W0, W1, W2, W3, big ? 4 : 2, big ? 8 : 4, h0, h1, h2, h3);
    return big ? 1024 : 32;
  }
  function _ghashScratchReset() {
    ST[0] = 0;
    ST[1] = 0;
    ST[2] = 0;
    ST[3] = 0;
  }
  function _ghashScratchUpdate(wipeLen, data, rev) {
    const len = data.length;
    const full = len - len % BLOCK_SIZE;
    if (full > 0) {
      if (wipeLen === 1024) {
        qm8ScratchBlocks(data, full, rev);
      } else {
        for (let p = 0; p < full; p += BLOCK_SIZE) {
          if (!rev) {
            mulBlock(W0, W1, W2, W3, false, ST[0] ^ be32(data, p), ST[1] ^ be32(data, p + 4), ST[2] ^ be32(data, p + 8), ST[3] ^ be32(data, p + 12));
          } else {
            mulBlock(W0, W1, W2, W3, false, ST[0] ^ rbe32(data, p + 12), ST[1] ^ rbe32(data, p + 8), ST[2] ^ rbe32(data, p + 4), ST[3] ^ rbe32(data, p));
          }
        }
      }
    }
    if (full < len) {
      PAD.fill(0);
      PAD.set(data.subarray(full));
      try {
        if (wipeLen === 1024)
          qm8ScratchBlocks(PAD, BLOCK_SIZE, rev);
        else if (!rev)
          mulBlock(W0, W1, W2, W3, false, ST[0] ^ be32(PAD, 0), ST[1] ^ be32(PAD, 4), ST[2] ^ be32(PAD, 8), ST[3] ^ be32(PAD, 12));
        else
          mulBlock(W0, W1, W2, W3, false, ST[0] ^ rbe32(PAD, 12), ST[1] ^ rbe32(PAD, 8), ST[2] ^ rbe32(PAD, 4), ST[3] ^ rbe32(PAD, 0));
      } finally {
        PAD.fill(0);
      }
    }
  }
  function _ghashScratchWord(wipeLen, w0, w1, w2, w3) {
    mulBlock(W0, W1, W2, W3, wipeLen === 1024, ST[0] ^ w0, ST[1] ^ w1, ST[2] ^ w2, ST[3] ^ w3);
  }
  function _ghashScratchState() {
    return ST;
  }
  function _ghashScratchDigest(out, off, m0, m1, m2, m3, rev) {
    putBE32(out, off, ST[0] ^ m0);
    putBE32(out, off + 4, ST[1] ^ m1);
    putBE32(out, off + 8, ST[2] ^ m2);
    putBE32(out, off + 12, ST[3] ^ m3);
    if (rev)
      out.subarray(off, off + BLOCK_SIZE).reverse();
  }
  function _ghashScratchWipe(wipeLen) {
    ST.fill(0);
    PAD.fill(0);
    W0.fill(0, 0, wipeLen);
    W1.fill(0, 0, wipeLen);
    W2.fill(0, 0, wipeLen);
    W3.fill(0, 0, wipeLen);
  }
  var BLOCK_SIZE, BIG_THRESHOLD, R8, W0, W1, W2, W3, ST, PAD, be32, rbe32, putBE32;
  var init_polyval = __esm({
    "node_modules/@noble/ciphers/_polyval.js"() {
      BLOCK_SIZE = 16;
      BIG_THRESHOLD = 512;
      R8 = /* @__PURE__ */ (() => {
        const t = new Int32Array(256);
        for (let i = 0; i < 256; i++) {
          let r = 0;
          for (let b = 0; b < 8; b++)
            if (i & 1 << b)
              r ^= 3774873600 >>> 7 - b;
          t[i] = r;
        }
        return t;
      })();
      W0 = /* @__PURE__ */ new Int32Array(1024);
      W1 = /* @__PURE__ */ new Int32Array(1024);
      W2 = /* @__PURE__ */ new Int32Array(1024);
      W3 = /* @__PURE__ */ new Int32Array(1024);
      ST = /* @__PURE__ */ new Int32Array(4);
      PAD = /* @__PURE__ */ new Uint8Array(BLOCK_SIZE);
      be32 = (b, i) => b[i] << 24 | b[i + 1] << 16 | b[i + 2] << 8 | b[i + 3];
      rbe32 = (b, i) => b[i + 3] << 24 | b[i + 2] << 16 | b[i + 1] << 8 | b[i];
      putBE32 = (o, off, v) => {
        o[off] = v >>> 24;
        o[off + 1] = v >>> 16;
        o[off + 2] = v >>> 8;
        o[off + 3] = v;
      };
    }
  });

  // node_modules/@noble/ciphers/aes.js
  function validateKeyLength(key) {
    if (![16, 24, 32].includes(key.length))
      throw new Error('"aes key" expected Uint8Array of length 16/24/32, got length=' + key.length);
  }
  function mul2(n) {
    return n << 1 ^ POLY & -(n >> 7);
  }
  function mul(a, b) {
    let res = 0;
    for (; b > 0; b >>= 1) {
      res ^= a & -(b & 1);
      a = mul2(a);
    }
    return res;
  }
  function expandKeyInto(key, out) {
    abytes(key, void 0, "aes key");
    validateKeyLength(key);
    const len = key.length;
    const nk = len >>> 2;
    const totalWords = len + 28;
    for (let i = 0, p = 0; i < nk; i++, p += 4)
      out[i] = le32(key, p);
    for (let i = nk; i < totalWords; i++) {
      let t = out[i - 1];
      if (i % nk === 0)
        t = subWord(rotr32_8(t)) ^ xPowers[i / nk - 1];
      else if (nk > 6 && (i & 7) === 4)
        t = subWord(t);
      out[i] = out[i - nk] ^ t;
    }
    return totalWords;
  }
  function aesEncBlockXK(s0, s1, s2, s3, totalWords) {
    const rkEnd = totalWords - 4;
    s0 ^= XK[0];
    s1 ^= XK[1];
    s2 ^= XK[2];
    s3 ^= XK[3];
    let t0 = 0, t1 = 0, t2 = 0, t3 = 0;
    for (let k = 4; k < rkEnd - 4; k += 8) {
      t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ XK[k];
      t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ XK[k + 1];
      t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ XK[k + 2];
      t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ XK[k + 3];
      s0 = TE0[t0 & 255] ^ TE1[t1 >>> 8 & 255] ^ TE2[t2 >>> 16 & 255] ^ TE3[t3 >>> 24] ^ XK[k + 4];
      s1 = TE0[t1 & 255] ^ TE1[t2 >>> 8 & 255] ^ TE2[t3 >>> 16 & 255] ^ TE3[t0 >>> 24] ^ XK[k + 5];
      s2 = TE0[t2 & 255] ^ TE1[t3 >>> 8 & 255] ^ TE2[t0 >>> 16 & 255] ^ TE3[t1 >>> 24] ^ XK[k + 6];
      s3 = TE0[t3 & 255] ^ TE1[t0 >>> 8 & 255] ^ TE2[t1 >>> 16 & 255] ^ TE3[t2 >>> 24] ^ XK[k + 7];
    }
    t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ XK[rkEnd - 4];
    t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ XK[rkEnd - 3];
    t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ XK[rkEnd - 2];
    t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ XK[rkEnd - 1];
    BLK[0] = (sbox[t0 & 255] | sbox[t1 >>> 8 & 255] << 8 | sbox[t2 >>> 16 & 255] << 16 | sbox[t3 >>> 24] << 24) ^ XK[rkEnd];
    BLK[1] = (sbox[t1 & 255] | sbox[t2 >>> 8 & 255] << 8 | sbox[t3 >>> 16 & 255] << 16 | sbox[t0 >>> 24] << 24) ^ XK[rkEnd + 1];
    BLK[2] = (sbox[t2 & 255] | sbox[t3 >>> 8 & 255] << 8 | sbox[t0 >>> 16 & 255] << 16 | sbox[t1 >>> 24] << 24) ^ XK[rkEnd + 2];
    BLK[3] = (sbox[t3 & 255] | sbox[t0 >>> 8 & 255] << 8 | sbox[t1 >>> 16 & 255] << 16 | sbox[t2 >>> 24] << 24) ^ XK[rkEnd + 3];
  }
  function ctrChunkR12Univ(r1_t0_base, u0_base, u1_base, u2_base, u3_base, lo, kb, isCtrLE, src32, dst32, p, end, o) {
    const m0 = XK[o], m1 = XK[o + 1], m2 = XK[o + 2], m3 = XK[o + 3];
    const m4 = XK[o + 4], m5 = XK[o + 5], m6 = XK[o + 6], m7 = XK[o + 7];
    const m8 = XK[o + 8], m9 = XK[o + 9], m10 = XK[o + 10], m11 = XK[o + 11];
    const m12 = XK[o + 12], m13 = XK[o + 13], m14 = XK[o + 14], m15 = XK[o + 15];
    const m16 = XK[o + 16], m17 = XK[o + 17], m18 = XK[o + 18], m19 = XK[o + 19];
    const m20 = XK[o + 20], m21 = XK[o + 21], m22 = XK[o + 22], m23 = XK[o + 23];
    const m24 = XK[o + 24], m25 = XK[o + 25], m26 = XK[o + 26], m27 = XK[o + 27];
    const m28 = XK[o + 28], m29 = XK[o + 29], m30 = XK[o + 30], m31 = XK[o + 31];
    const k12 = XK[12], k13 = XK[13], k14 = XK[14], k15 = XK[15];
    const k16 = XK[16], k17 = XK[17], k18 = XK[18], k19 = XK[19];
    const k20 = XK[20], k21 = XK[21], k22 = XK[22], k23 = XK[23];
    const k24 = XK[24], k25 = XK[25], k26 = XK[26], k27 = XK[27];
    for (; p < end; p += 4, lo++) {
      const rt0 = r1_t0_base ^ (isCtrLE ? TE0[lo ^ kb] : TE3[lo ^ kb]);
      let s0 = u0_base ^ TE0[rt0 & 255];
      let s1 = u1_base ^ TE3[rt0 >>> 24];
      let s2 = u2_base ^ TE2[rt0 >>> 16 & 255];
      let s3 = u3_base ^ TE1[rt0 >>> 8 & 255];
      let t0 = 0, t1 = 0, t2 = 0, t3 = 0;
      if (o > 12) {
        t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ k12;
        t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ k13;
        t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ k14;
        t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ k15;
        s0 = TE0[t0 & 255] ^ TE1[t1 >>> 8 & 255] ^ TE2[t2 >>> 16 & 255] ^ TE3[t3 >>> 24] ^ k16;
        s1 = TE0[t1 & 255] ^ TE1[t2 >>> 8 & 255] ^ TE2[t3 >>> 16 & 255] ^ TE3[t0 >>> 24] ^ k17;
        s2 = TE0[t2 & 255] ^ TE1[t3 >>> 8 & 255] ^ TE2[t0 >>> 16 & 255] ^ TE3[t1 >>> 24] ^ k18;
        s3 = TE0[t3 & 255] ^ TE1[t0 >>> 8 & 255] ^ TE2[t1 >>> 16 & 255] ^ TE3[t2 >>> 24] ^ k19;
        if (o > 20) {
          t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ k20;
          t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ k21;
          t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ k22;
          t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ k23;
          s0 = TE0[t0 & 255] ^ TE1[t1 >>> 8 & 255] ^ TE2[t2 >>> 16 & 255] ^ TE3[t3 >>> 24] ^ k24;
          s1 = TE0[t1 & 255] ^ TE1[t2 >>> 8 & 255] ^ TE2[t3 >>> 16 & 255] ^ TE3[t0 >>> 24] ^ k25;
          s2 = TE0[t2 & 255] ^ TE1[t3 >>> 8 & 255] ^ TE2[t0 >>> 16 & 255] ^ TE3[t1 >>> 24] ^ k26;
          s3 = TE0[t3 & 255] ^ TE1[t0 >>> 8 & 255] ^ TE2[t1 >>> 16 & 255] ^ TE3[t2 >>> 24] ^ k27;
        }
      }
      t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ m0;
      t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ m1;
      t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ m2;
      t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ m3;
      s0 = TE0[t0 & 255] ^ TE1[t1 >>> 8 & 255] ^ TE2[t2 >>> 16 & 255] ^ TE3[t3 >>> 24] ^ m4;
      s1 = TE0[t1 & 255] ^ TE1[t2 >>> 8 & 255] ^ TE2[t3 >>> 16 & 255] ^ TE3[t0 >>> 24] ^ m5;
      s2 = TE0[t2 & 255] ^ TE1[t3 >>> 8 & 255] ^ TE2[t0 >>> 16 & 255] ^ TE3[t1 >>> 24] ^ m6;
      s3 = TE0[t3 & 255] ^ TE1[t0 >>> 8 & 255] ^ TE2[t1 >>> 16 & 255] ^ TE3[t2 >>> 24] ^ m7;
      t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ m8;
      t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ m9;
      t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ m10;
      t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ m11;
      s0 = TE0[t0 & 255] ^ TE1[t1 >>> 8 & 255] ^ TE2[t2 >>> 16 & 255] ^ TE3[t3 >>> 24] ^ m12;
      s1 = TE0[t1 & 255] ^ TE1[t2 >>> 8 & 255] ^ TE2[t3 >>> 16 & 255] ^ TE3[t0 >>> 24] ^ m13;
      s2 = TE0[t2 & 255] ^ TE1[t3 >>> 8 & 255] ^ TE2[t0 >>> 16 & 255] ^ TE3[t1 >>> 24] ^ m14;
      s3 = TE0[t3 & 255] ^ TE1[t0 >>> 8 & 255] ^ TE2[t1 >>> 16 & 255] ^ TE3[t2 >>> 24] ^ m15;
      t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ m16;
      t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ m17;
      t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ m18;
      t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ m19;
      s0 = TE0[t0 & 255] ^ TE1[t1 >>> 8 & 255] ^ TE2[t2 >>> 16 & 255] ^ TE3[t3 >>> 24] ^ m20;
      s1 = TE0[t1 & 255] ^ TE1[t2 >>> 8 & 255] ^ TE2[t3 >>> 16 & 255] ^ TE3[t0 >>> 24] ^ m21;
      s2 = TE0[t2 & 255] ^ TE1[t3 >>> 8 & 255] ^ TE2[t0 >>> 16 & 255] ^ TE3[t1 >>> 24] ^ m22;
      s3 = TE0[t3 & 255] ^ TE1[t0 >>> 8 & 255] ^ TE2[t1 >>> 16 & 255] ^ TE3[t2 >>> 24] ^ m23;
      t0 = TE0[s0 & 255] ^ TE1[s1 >>> 8 & 255] ^ TE2[s2 >>> 16 & 255] ^ TE3[s3 >>> 24] ^ m24;
      t1 = TE0[s1 & 255] ^ TE1[s2 >>> 8 & 255] ^ TE2[s3 >>> 16 & 255] ^ TE3[s0 >>> 24] ^ m25;
      t2 = TE0[s2 & 255] ^ TE1[s3 >>> 8 & 255] ^ TE2[s0 >>> 16 & 255] ^ TE3[s1 >>> 24] ^ m26;
      t3 = TE0[s3 & 255] ^ TE1[s0 >>> 8 & 255] ^ TE2[s1 >>> 16 & 255] ^ TE3[s2 >>> 24] ^ m27;
      dst32[p] = src32[p] ^ (sbox[t0 & 255] | sbox[t1 >>> 8 & 255] << 8 | sbox[t2 >>> 16 & 255] << 16 | sbox[t3 >>> 24] << 24) ^ m28;
      dst32[p + 1] = src32[p + 1] ^ (sbox[t1 & 255] | sbox[t2 >>> 8 & 255] << 8 | sbox[t3 >>> 16 & 255] << 16 | sbox[t0 >>> 24] << 24) ^ m29;
      dst32[p + 2] = src32[p + 2] ^ (sbox[t2 & 255] | sbox[t3 >>> 8 & 255] << 8 | sbox[t0 >>> 16 & 255] << 16 | sbox[t1 >>> 24] << 24) ^ m30;
      dst32[p + 3] = src32[p + 3] ^ (sbox[t3 & 255] | sbox[t0 >>> 8 & 255] << 8 | sbox[t1 >>> 16 & 255] << 16 | sbox[t2 >>> 24] << 24) ^ m31;
    }
  }
  function ctrWordsXK(totalWords, isCtrLE, isCtr32, c0, c1, c2, c3, src32, dst32, n32) {
    let ctrNum = (isCtrLE ? c0 : byteSwap(c3)) >>> 0;
    if (n32 <= 8) {
      for (let p2 = 0; p2 < n32; p2 += 4) {
        if (isCtrLE)
          c0 = ctrNum;
        else
          c3 = byteSwap(ctrNum);
        aesEncBlockXK(c0, c1, c2, c3, totalWords);
        dst32[p2] = src32[p2] ^ BLK[0];
        dst32[p2 + 1] = src32[p2 + 1] ^ BLK[1];
        dst32[p2 + 2] = src32[p2 + 2] ^ BLK[2];
        dst32[p2 + 3] = src32[p2 + 3] ^ BLK[3];
        ctrNum = ctrNum + 1 >>> 0;
        if (!isCtr32 && !isCtrLE && ctrNum === 0) {
          const w2 = byteSwap(c2) + 1 >>> 0;
          c2 = byteSwap(w2);
          if (w2 === 0) {
            const w1 = byteSwap(c1) + 1 >>> 0;
            c1 = byteSwap(w1);
            if (w1 === 0)
              c0 = byteSwap(byteSwap(c0) + 1 >>> 0);
          }
        }
      }
      if (isCtrLE)
        c0 = ctrNum;
      else
        c3 = byteSwap(ctrNum);
      BLK[0] = c0;
      BLK[1] = c1;
      BLK[2] = c2;
      BLK[3] = c3;
      return;
    }
    const k0 = XK[0], k1 = XK[1], k2 = XK[2], k3 = XK[3];
    const k4 = XK[4], k5 = XK[5], k6 = XK[6], k7 = XK[7];
    const k8 = XK[8], k9 = XK[9], k10 = XK[10], k11 = XK[11];
    const o = totalWords - 32;
    const kb = isCtrLE ? k0 & 255 : k3 >>> 24;
    let r1_t0_base, r1_t1_part, r1_t2_part, r1_t3_part;
    if (isCtrLE) {
      const s1c = c1 ^ k1, s2c = c2 ^ k2, s3c = c3 ^ k3;
      r1_t0_base = TE1[s1c >>> 8 & 255] ^ TE2[s2c >>> 16 & 255] ^ TE3[s3c >>> 24] ^ k4;
      r1_t1_part = TE0[s1c & 255] ^ TE1[s2c >>> 8 & 255] ^ TE2[s3c >>> 16 & 255] ^ k5;
      r1_t2_part = TE0[s2c & 255] ^ TE1[s3c >>> 8 & 255] ^ TE3[s1c >>> 24] ^ k6;
      r1_t3_part = TE0[s3c & 255] ^ TE2[s1c >>> 16 & 255] ^ TE3[s2c >>> 24] ^ k7;
    } else {
      const s0c = c0 ^ k0, s1c = c1 ^ k1, s2c = c2 ^ k2;
      r1_t0_base = TE0[s0c & 255] ^ TE1[s1c >>> 8 & 255] ^ TE2[s2c >>> 16 & 255] ^ k4;
      r1_t1_part = TE0[s1c & 255] ^ TE1[s2c >>> 8 & 255] ^ TE3[s0c >>> 24] ^ k5;
      r1_t2_part = TE0[s2c & 255] ^ TE2[s0c >>> 16 & 255] ^ TE3[s1c >>> 24] ^ k6;
      r1_t3_part = TE1[s0c >>> 8 & 255] ^ TE2[s1c >>> 16 & 255] ^ TE3[s2c >>> 24] ^ k7;
    }
    let p = 0;
    while (p < n32) {
      const lo = ctrNum & 255;
      const remWords = 256 - lo << 2;
      const end = p + remWords < n32 ? p + remWords : n32;
      let t1i, t2i, t3i;
      if (isCtrLE) {
        const s0i = ctrNum ^ k0;
        t1i = r1_t1_part ^ TE3[s0i >>> 24];
        t2i = r1_t2_part ^ TE2[s0i >>> 16 & 255];
        t3i = r1_t3_part ^ TE1[s0i >>> 8 & 255];
      } else {
        const s3i = byteSwap(ctrNum) ^ k3;
        t1i = r1_t1_part ^ TE2[s3i >>> 16 & 255];
        t2i = r1_t2_part ^ TE1[s3i >>> 8 & 255];
        t3i = r1_t3_part ^ TE0[s3i & 255];
      }
      const u0_base = TE1[t1i >>> 8 & 255] ^ TE2[t2i >>> 16 & 255] ^ TE3[t3i >>> 24] ^ k8;
      const u1_base = TE0[t1i & 255] ^ TE1[t2i >>> 8 & 255] ^ TE2[t3i >>> 16 & 255] ^ k9;
      const u2_base = TE0[t2i & 255] ^ TE1[t3i >>> 8 & 255] ^ TE3[t1i >>> 24] ^ k10;
      const u3_base = TE0[t3i & 255] ^ TE2[t1i >>> 16 & 255] ^ TE3[t2i >>> 24] ^ k11;
      ctrChunkR12Univ(r1_t0_base, u0_base, u1_base, u2_base, u3_base, lo, kb, isCtrLE, src32, dst32, p, end, o);
      const blocksDone = end - p >>> 2;
      const nextCtr = ctrNum + blocksDone >>> 0;
      if (!isCtr32 && !isCtrLE && nextCtr < ctrNum) {
        const w2 = byteSwap(c2) + 1 >>> 0;
        c2 = byteSwap(w2);
        if (w2 === 0) {
          const w1 = byteSwap(c1) + 1 >>> 0;
          c1 = byteSwap(w1);
          if (w1 === 0)
            c0 = byteSwap(byteSwap(c0) + 1 >>> 0);
        }
        const s0c = c0 ^ k0, s1c = c1 ^ k1, s2c = c2 ^ k2;
        r1_t0_base = TE0[s0c & 255] ^ TE1[s1c >>> 8 & 255] ^ TE2[s2c >>> 16 & 255] ^ k4;
        r1_t1_part = TE0[s1c & 255] ^ TE1[s2c >>> 8 & 255] ^ TE3[s0c >>> 24] ^ k5;
        r1_t2_part = TE0[s2c & 255] ^ TE2[s0c >>> 16 & 255] ^ TE3[s1c >>> 24] ^ k6;
        r1_t3_part = TE1[s0c >>> 8 & 255] ^ TE2[s1c >>> 16 & 255] ^ TE3[s2c >>> 24] ^ k7;
      }
      ctrNum = nextCtr;
      p = end;
    }
    if (isCtrLE)
      c0 = ctrNum;
    else
      c3 = byteSwap(ctrNum);
    BLK[0] = c0;
    BLK[1] = c1;
    BLK[2] = c2;
    BLK[3] = c3;
  }
  function ctrCoreXK(totalWords, isCtrLE, isCtr32, c0, c1, c2, c3, src, dst) {
    const len = src.length;
    const full = len - len % BLOCK_SIZE2;
    if (full > 0) {
      if (isLE && ((src.byteOffset | dst.byteOffset) & 3) === 0) {
        let off = 0;
        while (off < full) {
          const chunk = full - off > MAX_ALIGNED_CHUNK ? MAX_ALIGNED_CHUNK : full - off;
          const n32 = chunk >>> 2;
          const s32 = new Int32Array(src.buffer, src.byteOffset + off, n32);
          const d32 = new Int32Array(dst.buffer, dst.byteOffset + off, n32);
          ctrWordsXK(totalWords, isCtrLE, isCtr32, c0, c1, c2, c3, s32, d32, n32);
          c0 = BLK[0];
          c1 = BLK[1];
          c2 = BLK[2];
          c3 = BLK[3];
          off += chunk;
        }
      } else {
        try {
          let off = 0;
          while (off < full) {
            const chunk = full - off > 4096 ? 4096 : full - off;
            const n32 = chunk >>> 2;
            for (let i = 0, p = off; i < n32; i++, p += 4)
              IO_CHUNK[i] = le32(src, p);
            ctrWordsXK(totalWords, isCtrLE, isCtr32, c0, c1, c2, c3, IO_CHUNK, IO_CHUNK, n32);
            c0 = BLK[0];
            c1 = BLK[1];
            c2 = BLK[2];
            c3 = BLK[3];
            for (let i = 0, p = off; i < n32; i++, p += 4)
              putLE32(dst, p, IO_CHUNK[i]);
            off += chunk;
          }
        } finally {
          IO_CHUNK.fill(0);
        }
      }
    }
    if (full < len) {
      aesEncBlockXK(c0, c1, c2, c3, totalWords);
      try {
        putLE32(CTR_TAIL, 0, BLK[0]);
        putLE32(CTR_TAIL, 4, BLK[1]);
        putLE32(CTR_TAIL, 8, BLK[2]);
        putLE32(CTR_TAIL, 12, BLK[3]);
        for (let i = full, pos = 0; i < len; i++, pos++)
          dst[i] = src[i] ^ CTR_TAIL[pos];
      } finally {
        CTR_TAIL.fill(0);
      }
    }
    BLK[0] = c0;
    BLK[1] = c1;
    BLK[2] = c2;
    BLK[3] = c3;
  }
  function feedAeadLengths(wipeLen, aadLen, dataLen, rev) {
    const aBits = aadLen * 8;
    const dBits = dataLen * 8;
    const ahi = Math.floor(aBits / 4294967296) | 0;
    const alo = aBits | 0;
    const dhi = Math.floor(dBits / 4294967296) | 0;
    const dlo = dBits | 0;
    if (rev)
      _ghashScratchWord(wipeLen, dhi, dlo, ahi, alo);
    else
      _ghashScratchWord(wipeLen, ahi, alo, dhi, dlo);
  }
  var BLOCK_SIZE2, POLY, sbox, rotr32_8, rotl32_8, genEncT, TE0, TE1, TE2, TE3, xPowers, XK, BLK, IO_CHUNK, CTR_TAIL, AEAD_TAG, le32, putLE32, subWord, MAX_ALIGNED_CHUNK, gcm;
  var init_aes = __esm({
    "node_modules/@noble/ciphers/aes.js"() {
      init_polyval();
      init_utils();
      BLOCK_SIZE2 = 16;
      POLY = 283;
      sbox = /* @__PURE__ */ (() => {
        const t = new Uint8Array(256);
        for (let i = 0, x = 1; i < 256; i++, x ^= mul2(x))
          t[i] = x;
        const box = new Uint8Array(256);
        box[0] = 99;
        for (let i = 0; i < 255; i++) {
          let x = t[255 - i];
          x |= x << 8;
          box[t[i]] = (x ^ x >> 4 ^ x >> 5 ^ x >> 6 ^ x >> 7 ^ 99) & 255;
        }
        clean(t);
        return box;
      })();
      rotr32_8 = (n) => n << 24 | n >>> 8;
      rotl32_8 = (n) => n << 8 | n >>> 24;
      genEncT = (shift) => {
        const t = new Int32Array(256);
        for (let i = 0; i < 256; i++) {
          const s = sbox[i];
          let v = mul(s, 3) << 24 | s << 16 | s << 8 | mul(s, 2);
          for (let k = 0; k < shift; k++)
            v = rotl32_8(v);
          t[i] = v;
        }
        return t;
      };
      TE0 = /* @__PURE__ */ genEncT(0);
      TE1 = /* @__PURE__ */ genEncT(1);
      TE2 = /* @__PURE__ */ genEncT(2);
      TE3 = /* @__PURE__ */ genEncT(3);
      xPowers = /* @__PURE__ */ (() => {
        const p = new Uint8Array(16);
        for (let i = 0, x = 1; i < 16; i++, x = mul2(x))
          p[i] = x;
        return p;
      })();
      XK = /* @__PURE__ */ new Int32Array(60);
      BLK = /* @__PURE__ */ new Int32Array(4);
      IO_CHUNK = /* @__PURE__ */ new Int32Array(1024);
      CTR_TAIL = /* @__PURE__ */ new Uint8Array(BLOCK_SIZE2);
      AEAD_TAG = /* @__PURE__ */ new Uint8Array(BLOCK_SIZE2);
      le32 = (b, i) => b[i] | b[i + 1] << 8 | b[i + 2] << 16 | b[i + 3] << 24;
      putLE32 = (o, i, v) => {
        o[i] = v;
        o[i + 1] = v >>> 8;
        o[i + 2] = v >>> 16;
        o[i + 3] = v >>> 24;
      };
      subWord = (w) => sbox[w & 255] | sbox[w >>> 8 & 255] << 8 | sbox[w >>> 16 & 255] << 16 | sbox[w >>> 24] << 24;
      MAX_ALIGNED_CHUNK = 1073741824;
      gcm = /* @__PURE__ */ wrapCipher({ blockSize: 16, nonceLength: 12, tagLength: 16, withAAD: true, varSizeNonce: true }, function aesgcm(key, nonce, AAD, ...extra) {
        _checkExtraAAD(extra, true);
        if (nonce.length < 8)
          throw new Error("aes/gcm: invalid nonce length");
        const tagLength = 16;
        const is96 = nonce.length === 12;
        function initGcm(tw, dataLen) {
          const aadLen = AAD ? AAD.length : 0;
          aesEncBlockXK(0, 0, 0, 0, tw);
          const macLen = is96 ? dataLen + aadLen : dataLen + aadLen + nonce.length;
          const wipeLen = _ghashScratchInit(byteSwap(BLK[0]), byteSwap(BLK[1]), byteSwap(BLK[2]), byteSwap(BLK[3]), macLen);
          let j0;
          let j1;
          let j2;
          let j3;
          if (is96) {
            j0 = le32(nonce, 0);
            j1 = le32(nonce, 4);
            j2 = le32(nonce, 8);
            j3 = 16777216;
          } else {
            _ghashScratchUpdate(wipeLen, nonce, false);
            const nb = nonce.length * 8;
            _ghashScratchWord(wipeLen, 0, 0, Math.floor(nb / 4294967296) | 0, nb | 0);
            const st = _ghashScratchState();
            j0 = byteSwap(st[0]);
            j1 = byteSwap(st[1]);
            j2 = byteSwap(st[2]);
            j3 = byteSwap(st[3]);
            _ghashScratchReset();
          }
          aesEncBlockXK(j0, j1, j2, j3, tw);
          const tm0 = byteSwap(BLK[0]);
          const tm1 = byteSwap(BLK[1]);
          const tm2 = byteSwap(BLK[2]);
          const tm3 = byteSwap(BLK[3]);
          const c3 = byteSwap(byteSwap(j3) + 1 >>> 0);
          return { wipeLen, aadLen, j0, j1, j2, c3, tm0, tm1, tm2, tm3 };
        }
        return {
          encrypt(plaintext) {
            const len = plaintext.length;
            let wipeLen = 0;
            try {
              const tw = expandKeyInto(key, XK);
              const out = new Uint8Array(len + tagLength);
              const g = initGcm(tw, len);
              wipeLen = g.wipeLen;
              const ct = out.subarray(0, len);
              ctrCoreXK(tw, false, true, g.j0, g.j1, g.j2, g.c3, plaintext, ct);
              if (AAD && g.aadLen)
                _ghashScratchUpdate(wipeLen, AAD, false);
              if (len)
                _ghashScratchUpdate(wipeLen, ct, false);
              feedAeadLengths(wipeLen, g.aadLen, len, false);
              _ghashScratchDigest(out, len, g.tm0, g.tm1, g.tm2, g.tm3, false);
              return out;
            } finally {
              XK.fill(0);
              BLK.fill(0);
              if (wipeLen)
                _ghashScratchWipe(wipeLen);
            }
          },
          decrypt(ciphertext) {
            const data = ciphertext.subarray(0, -tagLength);
            const passedTag = ciphertext.subarray(-tagLength);
            const len = data.length;
            let wipeLen = 0;
            try {
              const tw = expandKeyInto(key, XK);
              const g = initGcm(tw, len);
              wipeLen = g.wipeLen;
              if (AAD && g.aadLen)
                _ghashScratchUpdate(wipeLen, AAD, false);
              if (len)
                _ghashScratchUpdate(wipeLen, data, false);
              feedAeadLengths(wipeLen, g.aadLen, len, false);
              _ghashScratchDigest(AEAD_TAG, 0, g.tm0, g.tm1, g.tm2, g.tm3, false);
              if (!equalBytes(AEAD_TAG, passedTag))
                throw new Error("aes-gcm: invalid tag");
              const out = new Uint8Array(len);
              ctrCoreXK(tw, false, true, g.j0, g.j1, g.j2, g.c3, data, out);
              return out;
            } finally {
              XK.fill(0);
              BLK.fill(0);
              AEAD_TAG.fill(0);
              if (wipeLen)
                _ghashScratchWipe(wipeLen);
            }
          }
        };
      });
    }
  });

  // entry.js
  var require_entry = __commonJS({
    "entry.js"() {
      init_aes();
      globalThis.AbyssalGcm = gcm;
    }
  });
  require_entry();
})();
