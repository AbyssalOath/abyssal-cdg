//! End-to-end encryption between the desktop and guests' phones.
//!
//! Every message is sealed with AES-256-GCM under the room key, which only
//! the desktop and the phones have: it travels in the QR link after `#`,
//! and browsers never send that part to a server. The relay only ever
//! handles the sealed text.
//!
//! A sealed message is `base64url(nonce || ciphertext+tag)`, with a fresh
//! random 96-bit nonce each time. The associated data binds it to the room
//! and its direction (`"<room>|h"` from the desktop, `"<room>|g"` from a
//! phone), so the relay can't replay a desktop message back to the desktop
//! as if a phone had sent it, or move a message into another room.
//!
//! The phone page does the same with Web Crypto (`relay/src/phone/phone.js`);
//! the browser test in `relay/test/` checks the two against each other.
//!
//! What this doesn't protect against is written down in SECURITY.md: every
//! guest has the same key (so guests aren't hidden from each other by
//! cryptography, only by the relay routing each message to one phone), and
//! whoever runs the relay serves the phone page's code.
//!
//! Local-only mode ([`Codec::Plain`]) has no encryption: this app serves the
//! phone page itself over plain `http://` on the Wi-Fi, and browsers only
//! allow Web Crypto on `https` pages. There, messages are only base64url
//! encoded (so the rest of the code handles them the same way), and the
//! long random room ID in the link is what keeps strangers out.

use aes_gcm::aead::{Aead, Generate, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use sha2::{Digest, Sha256};

/// Which way a message is going (part of what it's sealed to).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Desktop to phone.
    FromHost,
    /// Phone to desktop.
    FromGuest,
}

/// Random bytes from the operating system, as base64url.
pub fn random_b64(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the operating system's random number source failed");
    B64.encode(buf)
}

/// A new room secret (only the desktop knows it; it proves to the relay
/// that this desktop hosts the room).
pub fn new_secret() -> String {
    random_b64(32)
}

/// A new room key (256 bits), as it appears in the QR link.
pub fn new_key() -> String {
    random_b64(32)
}

/// The room ID for a secret: the first 22 characters of
/// base64url(SHA-256(secret)). The relay checks a host's secret the same
/// way, so it needs nothing stored.
pub fn room_id(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    B64.encode(digest)[..22].to_string()
}

/// SHA-256 of a guest token, as base64url (tokens are stored hashed).
pub fn token_hash(token: &str) -> String {
    B64.encode(Sha256::digest(token.as_bytes()))
}

#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    NotBase64,
    TooShort,
    /// Wrong key, wrong room or direction, or altered on the way.
    Rejected,
}

/// A room's key, ready to seal and open messages.
#[derive(Clone)]
pub struct RoomCrypto {
    cipher: Aes256Gcm,
    room: String,
}

impl std::fmt::Debug for RoomCrypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomCrypto")
            .field("room", &self.room)
            .finish()
    }
}

impl RoomCrypto {
    /// `key` as it appears in the QR link (43 base64url characters).
    pub fn new(room: &str, key: &str) -> Option<RoomCrypto> {
        let raw = B64.decode(key).ok()?;
        let key = Key::<Aes256Gcm>::try_from(raw.as_slice()).ok()?;
        Some(RoomCrypto {
            cipher: Aes256Gcm::new(&key),
            room: room.to_string(),
        })
    }

    fn aad(&self, dir: Dir) -> Vec<u8> {
        let d = match dir {
            Dir::FromHost => 'h',
            Dir::FromGuest => 'g',
        };
        format!("{}|{d}", self.room).into_bytes()
    }

    pub fn seal(&self, dir: Dir, plain: &[u8]) -> String {
        let nonce = Nonce::generate();
        let aad = self.aad(dir);
        let sealed = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plain,
                    aad: &aad,
                },
            )
            .expect("AES-GCM encryption can't fail for messages this size");
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        B64.encode(out)
    }

    pub fn open(&self, dir: Dir, sealed: &str) -> Result<Vec<u8>, OpenError> {
        let raw = B64.decode(sealed).map_err(|_| OpenError::NotBase64)?;
        if raw.len() < 12 + 16 {
            return Err(OpenError::TooShort);
        }
        let (nonce, body) = raw.split_at(12);
        let nonce = Nonce::try_from(nonce).map_err(|_| OpenError::TooShort)?;
        let aad = self.aad(dir);
        self.cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: body,
                    aad: &aad,
                },
            )
            .map_err(|_| OpenError::Rejected)
    }
}

/// How a room's messages are wrapped.
#[derive(Clone, Debug)]
pub enum Codec {
    /// Through a relay: sealed with the room key.
    Sealed(Box<RoomCrypto>),
    /// Local-only mode: base64url only (see the module docs). Never used
    /// for a room that goes through a relay.
    Plain,
}

impl Codec {
    pub fn seal(&self, dir: Dir, plain: &[u8]) -> String {
        match self {
            Codec::Sealed(c) => c.seal(dir, plain),
            Codec::Plain => B64.encode(plain),
        }
    }

    pub fn open(&self, dir: Dir, sealed: &str) -> Result<Vec<u8>, OpenError> {
        match self {
            Codec::Sealed(c) => c.open(dir, sealed),
            Codec::Plain => B64.decode(sealed).map_err(|_| OpenError::NotBase64),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_room_refuses_plain_messages() {
        let key = new_key();
        let sealed = Codec::Sealed(Box::new(
            RoomCrypto::new("room-one-xxxxxxxxxxxxx", &key).unwrap(),
        ));
        let plain = Codec::Plain.seal(Dir::FromGuest, br#"{"t":"hello"}"#);
        assert_eq!(
            Codec::Plain.open(Dir::FromGuest, &plain).unwrap(),
            br#"{"t":"hello"}"#
        );
        // A phone that skipped encryption can't talk to a relay room.
        assert!(sealed.open(Dir::FromGuest, &plain).is_err());
    }

    #[test]
    fn sealed_messages_open_only_with_the_same_key_room_and_direction() {
        let key = new_key();
        let a = RoomCrypto::new("room-one-xxxxxxxxxxxxx", &key).unwrap();
        let sealed = a.seal(Dir::FromHost, b"hello phones");
        assert_eq!(a.open(Dir::FromHost, &sealed).unwrap(), b"hello phones");
        // Reflected back the other way: refused.
        assert_eq!(a.open(Dir::FromGuest, &sealed), Err(OpenError::Rejected));
        // Another room with the same key: refused.
        let b = RoomCrypto::new("room-two-xxxxxxxxxxxxx", &key).unwrap();
        assert_eq!(b.open(Dir::FromHost, &sealed), Err(OpenError::Rejected));
        // Another key: refused.
        let c = RoomCrypto::new("room-one-xxxxxxxxxxxxx", &new_key()).unwrap();
        assert_eq!(c.open(Dir::FromHost, &sealed), Err(OpenError::Rejected));
        // Altered: refused.
        let mut raw = B64.decode(&sealed).unwrap();
        raw[20] ^= 1;
        assert_eq!(
            a.open(Dir::FromHost, &B64.encode(raw)),
            Err(OpenError::Rejected)
        );
        assert_eq!(a.open(Dir::FromHost, "abc"), Err(OpenError::TooShort));
        assert_eq!(a.open(Dir::FromHost, "!!"), Err(OpenError::NotBase64));
    }

    #[test]
    fn every_seal_uses_a_new_nonce() {
        let a = RoomCrypto::new("r", &new_key()).unwrap();
        assert_ne!(a.seal(Dir::FromHost, b"x"), a.seal(Dir::FromHost, b"x"));
    }

    #[test]
    fn keys_secrets_and_room_ids_have_the_expected_shape() {
        let k = new_key();
        assert_eq!(k.len(), 43);
        assert!(RoomCrypto::new("r", &k).is_some());
        assert!(RoomCrypto::new("r", "too-short").is_none());
        let s = new_secret();
        let id = room_id(&s);
        assert_eq!(id.len(), 22);
        assert!(id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(id, room_id(&s));
        assert_ne!(id, room_id(&new_secret()));
        // A known answer, so the relay's JavaScript can be checked against it.
        assert_eq!(
            room_id("abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG"),
            "fR4ifSAEy-7Mu6g7FHZulP"
        );
    }
}
