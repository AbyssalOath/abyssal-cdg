//! Guests' photos, and regulars: guests the host kept when closing a room.
//!
//! A guest can add a photo from their phone. The phone crops and shrinks it
//! before sending (which also drops the photo's location data), but nothing
//! from a phone is trusted: [`clean`] decodes it with size limits and draws
//! it again as a fresh, small JPEG, so whatever else the file held is gone.
//! Photos are shown in the rotation and on the singer screen when the guest
//! is up, and the host can remove any of them (see `phones.rs`).
//!
//! Photos live in the Host data folder, in `host-photos/`: one file per
//! guest while the room is open (`guest-<id>.jpg`), deleted when the guest
//! is forgotten, and one per regular (`regular-<id>.jpg`). Regulars
//! themselves (name and when they were last here) are in
//! `host-regulars.json`. Nothing here leaves this computer.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Biggest photo a phone may send, in bytes (the phone aims below this;
/// with encryption it must fit the relay's 16 KB message limit).
pub const MAX_PHOTO_BYTES: usize = 8 * 1024;
/// The size photos are kept at, in pixels (square).
pub const PHOTO_PX: u32 = 160;
/// A sent photo bigger than this (either side) is turned down.
const MAX_SIDE: u32 = 1024;
/// ... and one smaller than this.
const MIN_SIDE: u32 = 32;
/// The folder (in the Host data folder) photos are kept in.
pub const PHOTOS_DIR: &str = "host-photos";
pub const REGULARS_FILENAME: &str = "host-regulars.json";
/// Most regulars kept; the ones not seen for longest go first.
pub const MAX_REGULARS: usize = 500;

static NEXT_STAMP: AtomicU64 = AtomicU64::new(1);

/// A checked photo, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Photo {
    pub jpeg: Arc<Vec<u8>>,
    /// Different for every photo this app has held, so a picture made for
    /// the screen can be kept until the photo changes.
    pub stamp: u64,
}

impl Photo {
    fn new(jpeg: Vec<u8>) -> Photo {
        Photo {
            jpeg: Arc::new(jpeg),
            stamp: NEXT_STAMP.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The picture, for a texture.
    pub fn image(&self) -> Option<egui::ColorImage> {
        let img = image::load_from_memory_with_format(&self.jpeg, image::ImageFormat::Jpeg)
            .ok()?
            .to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
    }
}

/// A photo as a phone sent it (base64 JPEG), checked and drawn again.
pub fn clean(b64: &str) -> Result<Photo, &'static str> {
    use base64::Engine;
    if b64.len() > MAX_PHOTO_BYTES.div_ceil(3) * 4 {
        return Err("too big");
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| "not base64")?;
    if bytes.len() > MAX_PHOTO_BYTES {
        return Err("too big");
    }
    redraw(&bytes).map(Photo::new)
}

/// Decodes a JPEG within limits and makes a fresh square one,
/// [`PHOTO_PX`] across.
fn redraw(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| "not a photo")?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    if side < MIN_SIDE {
        return Err("too small");
    }
    let square = img
        .crop_imm((w - side) / 2, (h - side) / 2, side, side)
        .resize_exact(PHOTO_PX, PHOTO_PX, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&square)
        .map_err(|_| "couldn't save")?;
    Ok(out)
}

/// Which photo file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Guest(u32),
    Regular(u64),
}

fn path(dir: &Path, key: Key) -> PathBuf {
    let name = match key {
        Key::Guest(id) => format!("guest-{id}.jpg"),
        Key::Regular(id) => format!("regular-{id}.jpg"),
    };
    dir.join(PHOTOS_DIR).join(name)
}

/// A saved photo (checked again: the file could have been changed).
pub fn load(dir: &Path, key: Key) -> Option<Photo> {
    let bytes = std::fs::read(path(dir, key)).ok()?;
    if bytes.len() > 4 * MAX_PHOTO_BYTES {
        return None;
    }
    redraw(&bytes).ok().map(Photo::new)
}

/// Saves a photo, or deletes its file with `None`.
pub fn store(dir: &Path, key: Key, photo: Option<&Photo>) -> std::io::Result<()> {
    let p = path(dir, key);
    match photo {
        Some(ph) => {
            std::fs::create_dir_all(dir.join(PHOTOS_DIR))?;
            let tmp = p.with_extension("jpg.tmp");
            std::fs::write(&tmp, ph.jpeg.as_slice())?;
            std::fs::rename(&tmp, &p)
        }
        None => match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// Deletes every guest's photo file (the room's guests were forgotten),
/// including any left by a crash.
pub fn remove_guest_files(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir.join(PHOTOS_DIR)) else {
        return;
    };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with("guest-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// "Turn off and remove Host data": every photo and the regulars.
pub fn remove_all(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join(PHOTOS_DIR));
    let _ = std::fs::remove_file(dir.join(REGULARS_FILENAME));
    let _ = std::fs::remove_file(dir.join(format!("{REGULARS_FILENAME}.tmp")));
}

/// A guest the host kept when closing a room. When someone joins with this
/// name, the host sees it's a regular; letting them in gives them back
/// their photo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Regular {
    pub id: u64,
    pub name: String,
    /// When they were last kept (YYYY-MM-DD, this computer's date).
    #[serde(default)]
    pub last_seen: String,
    /// Songs they starred (song numbers), given back when they're let in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stars: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct RegularsFile {
    #[serde(default)]
    list: Vec<Regular>,
    #[serde(default)]
    next_id: u64,
}

/// The regulars and their photos.
#[derive(Debug, Default)]
pub struct Regulars {
    file: RegularsFile,
    pub photos: HashMap<u64, Photo>,
    /// Photo files to write or delete, and whether the list changed.
    dirty_photos: Vec<u64>,
    dirty_list: bool,
}

impl Regulars {
    pub fn load(dir: Option<&Path>) -> Regulars {
        let Some(dir) = dir else {
            return Regulars::default();
        };
        let file: RegularsFile = std::fs::read_to_string(dir.join(REGULARS_FILENAME))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let photos = file
            .list
            .iter()
            .filter_map(|r| load(dir, Key::Regular(r.id)).map(|p| (r.id, p)))
            .collect();
        Regulars {
            file,
            photos,
            dirty_photos: Vec::new(),
            dirty_list: false,
        }
    }

    pub fn list(&self) -> &[Regular] {
        &self.file.list
    }

    /// The regular with this name (capitals don't matter).
    pub fn named(&self, name: &str) -> Option<&Regular> {
        let lower = name.to_lowercase();
        self.file
            .list
            .iter()
            .find(|r| r.name.to_lowercase() == lower)
    }

    pub fn photo(&self, id: u64) -> Option<&Photo> {
        self.photos.get(&id)
    }

    /// Keeps a guest as a regular (or updates the regular with their name),
    /// returning the regular's ID. `photo`: their photo now; `None` keeps
    /// the regular's old one, unless `drop_photo` (the host removed it).
    pub fn keep(
        &mut self,
        name: &str,
        photo: Option<&Photo>,
        drop_photo: bool,
        today: &str,
    ) -> u64 {
        let id = match self.named(name).map(|r| r.id) {
            Some(id) => {
                let r = self
                    .file
                    .list
                    .iter_mut()
                    .find(|r| r.id == id)
                    .expect("found");
                r.name = name.to_string();
                r.last_seen = today.to_string();
                id
            }
            None => {
                self.file.next_id += 1;
                let id = self.file.next_id;
                self.file.list.push(Regular {
                    id,
                    name: name.to_string(),
                    last_seen: today.to_string(),
                    stars: Vec::new(),
                });
                id
            }
        };
        if let Some(p) = photo {
            self.photos.insert(id, p.clone());
            self.dirty_photos.push(id);
        } else if drop_photo && self.photos.remove(&id).is_some() {
            self.dirty_photos.push(id);
        }
        self.dirty_list = true;
        // Too many: the ones not seen for longest go.
        while self.file.list.len() > MAX_REGULARS {
            let oldest = self
                .file
                .list
                .iter()
                .min_by(|a, b| a.last_seen.cmp(&b.last_seen).then(a.id.cmp(&b.id)))
                .map(|r| r.id)
                .expect("not empty");
            self.forget(oldest);
        }
        id
    }

    /// A regular's starred songs (replacing what they had).
    pub fn set_stars(&mut self, id: u64, stars: &[u32]) {
        if let Some(r) = self.file.list.iter_mut().find(|r| r.id == id) {
            if r.stars != stars {
                r.stars = stars.to_vec();
                self.dirty_list = true;
            }
        }
    }

    pub fn stars(&self, id: u64) -> &[u32] {
        self.file
            .list
            .iter()
            .find(|r| r.id == id)
            .map_or(&[], |r| r.stars.as_slice())
    }

    /// Forgets a regular and their photo.
    pub fn forget(&mut self, id: u64) {
        self.file.list.retain(|r| r.id != id);
        self.photos.remove(&id);
        self.dirty_photos.push(id);
        self.dirty_list = true;
    }

    /// Writes what changed. Returns a problem to show the host, if any.
    pub fn save(&mut self, dir: Option<&Path>) -> Option<String> {
        let dir = dir?;
        let mut problem = None;
        for id in std::mem::take(&mut self.dirty_photos) {
            if let Err(e) = store(dir, Key::Regular(id), self.photos.get(&id)) {
                problem = Some(format!("Couldn't save a regular's photo ({e})."));
            }
        }
        if std::mem::take(&mut self.dirty_list) {
            let text = serde_json::to_string_pretty(&self.file).expect("serializes");
            let tmp = dir.join(format!("{REGULARS_FILENAME}.tmp"));
            let ok = std::fs::create_dir_all(dir).is_ok()
                && std::fs::write(&tmp, text).is_ok()
                && std::fs::rename(&tmp, dir.join(REGULARS_FILENAME)).is_ok();
            if !ok {
                problem = Some("Couldn't save the regulars list.".into());
            }
        }
        problem
    }
}

/// Today's date on this computer, as regulars record it.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use base64::Engine;

    /// A JPEG of `w` x `h` pixels, as a phone would send it.
    pub fn phone_photo(w: u32, h: u32) -> String {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90])
        });
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 60)
            .encode_image(&img)
            .unwrap();
        base64::engine::general_purpose::STANDARD.encode(out)
    }

    #[test]
    fn a_photo_is_cropped_square_and_drawn_again_small() {
        let p = clean(&phone_photo(300, 200)).unwrap();
        let img = image::load_from_memory(&p.jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (PHOTO_PX, PHOTO_PX));
        assert!(p.image().is_some());
        // A new photo gets a new stamp.
        assert_ne!(clean(&phone_photo(300, 200)).unwrap().stamp, p.stamp);
    }

    #[test]
    fn only_real_photos_of_a_sensible_size_are_taken() {
        let b64 = base64::engine::general_purpose::STANDARD;
        assert!(clean("not base64!").is_err());
        assert!(clean(&b64.encode(b"<script>not a jpeg</script>")).is_err());
        // A PNG isn't taken either (only JPEG is decoded).
        let mut png = Vec::new();
        image::RgbImage::new(64, 64)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(clean(&b64.encode(&png)).is_err());
        assert!(clean(&phone_photo(20, 20)).is_err(), "too small");
        assert!(clean(&phone_photo(2000, 40)).is_err(), "too wide");
        assert!(clean(&"A".repeat(MAX_PHOTO_BYTES * 2)).is_err(), "too big");
        // Metadata doesn't survive: the stored file is a plain new JPEG.
        let mut jpeg = b64.decode(phone_photo(64, 64)).unwrap();
        let secret = b"GPS 51.5N 0.1W";
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&[0xFF, 0xE1, 0, (secret.len() + 2) as u8]);
        with_exif.extend_from_slice(secret);
        with_exif.extend_from_slice(&jpeg.split_off(2));
        let p = clean(&b64.encode(&with_exif)).unwrap();
        assert!(!p.jpeg.windows(secret.len()).any(|w| w == secret));
    }

    #[test]
    fn photos_and_regulars_are_saved_and_forgotten() {
        let d = TempDir::new("photos");
        let p = clean(&phone_photo(100, 100)).unwrap();
        store(&d.0, Key::Guest(3), Some(&p)).unwrap();
        assert!(load(&d.0, Key::Guest(3)).is_some());
        remove_guest_files(&d.0);
        assert!(load(&d.0, Key::Guest(3)).is_none());
        store(&d.0, Key::Guest(3), None).unwrap(); // already gone: fine

        let mut r = Regulars::load(Some(&d.0));
        r.keep("Zoë", Some(&p), false, "2026-12-11");
        r.keep("Sam", None, false, "2026-12-11");
        assert!(r.save(Some(&d.0)).is_none());
        let sam = r.named("Sam").unwrap().id;
        r.set_stars(sam, &[7, 3]);
        r.save(Some(&d.0));
        let mut back = Regulars::load(Some(&d.0));
        assert_eq!(back.list().len(), 2);
        assert_eq!(back.stars(sam), &[7, 3]);
        let zoe = back.named("ZOË").unwrap().id;
        assert!(back.photo(zoe).is_some());
        // Kept again with no photo now: the old one stays, unless removed.
        back.keep("zoë", None, false, "2026-12-18");
        assert!(back.photo(zoe).is_some());
        assert_eq!(back.named("Zoë").unwrap().last_seen, "2026-12-18");
        back.keep("Zoë", None, true, "2026-12-18");
        assert!(back.photo(zoe).is_none());
        back.forget(back.named("Sam").unwrap().id);
        back.save(Some(&d.0));
        let again = Regulars::load(Some(&d.0));
        assert_eq!(again.list().len(), 1);
        assert!(!path(&d.0, Key::Regular(zoe)).exists());

        remove_all(&d.0);
        assert!(Regulars::load(Some(&d.0)).list().is_empty());
        assert!(!d.0.join(PHOTOS_DIR).exists());
    }

    #[test]
    fn the_oldest_regulars_go_when_there_are_too_many() {
        let mut r = Regulars::default();
        r.keep("First", None, false, "2026-01-01");
        for i in 0..MAX_REGULARS {
            r.keep(&format!("Guest {i}"), None, false, "2026-06-01");
        }
        assert_eq!(r.list().len(), MAX_REGULARS);
        assert!(r.named("First").is_none());
    }
}
