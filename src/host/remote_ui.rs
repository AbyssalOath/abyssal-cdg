//! The KJ's remote on the laptop: its line in the Phones window, the
//! window with the remote code, and the question "A phone wants to control
//! the show. Allow it?" (`remote.rs` has the rest).

use super::night::Night;
use super::remote::Status;
use super::settings::PhonePrefs;
use eframe::egui::{self, Color32, RichText};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const GREEN: Color32 = Color32::from_rgb(90, 200, 120);
const AMBER: Color32 = Color32::from_rgb(230, 180, 60);

/// Whether the relay serves the remote page (relay rooms only).
#[derive(Clone, Default)]
enum Check {
    #[default]
    NotYet,
    Running,
    Done(Result<u64, String>),
}

#[derive(Default)]
pub struct RemoteWindow {
    open: bool,
    check: Arc<Mutex<Check>>,
    /// The code's link and picture.
    qr: Option<(String, egui::TextureHandle)>,
}

impl RemoteWindow {
    /// The remote's lines in the Phones window.
    pub fn section(&mut self, ui: &mut egui::Ui, night: &mut Night, prefs: &mut PhonePrefs) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("📲 Your remote").strong());
            match night.phones.remote_status() {
                Status::Connected { device } => {
                    ui.label(RichText::new(format!("{device}, connected")).color(GREEN));
                }
                Status::Away { device } => {
                    ui.label(RichText::new(format!("{device}, not connected right now")).weak());
                }
                Status::Asking { .. } => {
                    ui.label(RichText::new("a phone is asking").color(AMBER));
                }
                Status::Waiting { .. } | Status::None => {
                    ui.label(RichText::new("none").weak());
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("📲 Use my phone as a remote…")
                .on_hover_text("Shows a code only on this screen. Scan it with your own phone.")
                .clicked()
            {
                self.open = true;
                *self.check.lock().unwrap() = Check::NotYet;
            }
            let connected = matches!(
                night.phones.remote_status(),
                Status::Connected { .. } | Status::Away { .. }
            );
            if connected
                && ui
                    .button("Disconnect")
                    .on_hover_text("That phone can't control the show any more.")
                    .clicked()
            {
                night.phones.remote_disconnect();
            }
        });
        ui.checkbox(&mut prefs.remember_remote, "Remember my phone")
            .on_hover_text(
                "Off: you scan the remote code once a night (it stops working at a new night \
                 or when Abyssal closes). On: your phone stays the remote until you press \
                 Disconnect. A lost phone would still work as the remote, so press Disconnect \
                 then.",
            );
    }

    /// Every frame, whether or not the Phones window is open: the question
    /// must be seen.
    pub fn ui(&mut self, ctx: &egui::Context, night: &mut Night) {
        if let Status::Asking { device } = night.phones.remote_status() {
            self.ask(ctx, night, &device);
            return;
        }
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("📲 Use my phone as a remote")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(ctx.content_rect().center() - egui::vec2(180.0, 220.0))
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                self.contents(ui, night);
            });
        if !open {
            self.open = false;
            self.qr = None;
            night.phones.remote_stop();
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui, night: &mut Night) {
        if !night.phones.is_open() {
            ui.label("Open the phone room first (📱 Phones).");
            return;
        }
        // A relay from before 0.5.5 doesn't have the remote's page.
        if !night.phones.is_local() {
            let relay = night
                .phones
                .room
                .as_ref()
                .map(|r| r.relay.clone())
                .unwrap_or_default();
            let check = self.check.lock().unwrap().clone();
            match check {
                Check::NotYet => {
                    *self.check.lock().unwrap() = Check::Running;
                    let state = self.check.clone();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let r = super::relay::remote_version(&relay);
                        *state.lock().unwrap() = Check::Done(r);
                        ctx.request_repaint();
                    });
                    ui.spinner();
                    return;
                }
                Check::Running => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking the relay…");
                    });
                    return;
                }
                Check::Done(Ok(0)) => {
                    ui.label(
                        "Your relay needs updating first: Host settings → Phones → Update the \
                         relay. Then come back here.",
                    );
                    return;
                }
                Check::Done(Err(e)) => {
                    ui.label(RichText::new(e).color(AMBER));
                    if ui.button("Try again").clicked() {
                        *self.check.lock().unwrap() = Check::NotYet;
                    }
                    return;
                }
                Check::Done(Ok(_)) => {}
            }
        }
        let link = match night.phones.remote_link() {
            Some(l) => Some(l),
            None if !matches!(night.phones.remote_status(), Status::Waiting { .. }) => {
                if self.qr.is_some() {
                    // Used or run out: no new one without asking.
                    None
                } else {
                    night.phones.remote_start()
                }
            }
            None => None,
        };
        let Some(link) = link else {
            ui.label("The code ran out (it works for 5 minutes).");
            if ui.button("New code").clicked() {
                self.qr = None;
                night.phones.remote_start();
            }
            return;
        };
        if self.qr.as_ref().map(|(l, _)| l) != Some(&link) {
            self.qr = super::qr::image(&link).map(|img| {
                let tex =
                    ui.ctx()
                        .load_texture("host_remote_qr", img, egui::TextureOptions::NEAREST);
                (link.clone(), tex)
            });
        }
        ui.label("Scan this with your own phone.");
        if let Some((_, tex)) = &self.qr {
            ui.add(egui::Image::new((tex.id(), egui::vec2(240.0, 240.0))).corner_radius(4.0));
        }
        if let Status::Waiting { until } = night.phones.remote_status() {
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            ui.label(
                RichText::new(format!(
                    "Works once, for {}:{:02} more. This screen will ask you to allow the phone.",
                    left / 60,
                    left % 60
                ))
                .small(),
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        ui.label(
            RichText::new(
                "Don't let guests see this code. If this screen is shown on the TV too \
                 (mirrored), close this window.",
            )
            .small()
            .color(AMBER),
        );
    }

    fn ask(&mut self, ctx: &egui::Context, night: &mut Night, device: &str) {
        egui::Window::new("📲 A phone wants to control the show")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label(RichText::new(format!("{device} scanned the remote code.")).strong());
                ui.label(
                    "Allow it only if it's your phone (or someone's you trust): it will be able \
                     to control the show.",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("✔ Allow").strong().color(GREEN))
                        .clicked()
                    {
                        night.phones.remote_allow();
                        self.open = false;
                        self.qr = None;
                    }
                    if ui.button("✖ Don't allow").clicked() {
                        night.phones.remote_deny();
                        self.qr = None;
                    }
                });
            });
    }
}
