//! QR codes for the room's link (the singer screen and the Phones window).

use qrcodegen::{QrCode, QrCodeEcc};

/// Light modules around the code, as the QR standard asks.
const QUIET: i32 = 4;

/// The link as a QR code image: one pixel per module (draw it scaled up,
/// with nearest-neighbour filtering), black on white, with the quiet zone.
pub fn image(text: &str) -> Option<egui::ColorImage> {
    // Medium error correction: still reads with a little glare on a TV.
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let n = qr.size() + QUIET * 2;
    let mut pixels = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let dark = qr.get_module(x - QUIET, y - QUIET);
            pixels.push(if dark {
                egui::Color32::BLACK
            } else {
                egui::Color32::WHITE
            });
        }
    }
    Some(egui::ColorImage::new([n as usize, n as usize], pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_link_makes_a_square_code_with_a_white_border() {
        let link = "https://relay.example.com/r/AAAAAAAAAAAAAAAAAAAAAA#k=BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
        let img = image(link).unwrap();
        let [w, h] = img.size;
        assert_eq!(w, h);
        // Version 6 or so for a link this long: 41 modules + the border.
        assert!((37..=57).contains(&w), "{w}");
        assert!(img.pixels[..w].iter().all(|&p| p == egui::Color32::WHITE));
        // The finder pattern's corner, just inside the border.
        assert_eq!(img.pixels[4 * w + 4], egui::Color32::BLACK);
    }
}
