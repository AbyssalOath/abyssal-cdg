//! The host's side of phone requests: the Phones window (open the room,
//! its QR code, guests waiting to be let in, guests), the top bar button,
//! and the Phones tab of Host settings (how phones connect: a relay,
//! including one-click setup on the host's own Cloudflare account, or
//! local-only mode on this computer's Wi-Fi).

use super::cloudflare;
use super::local::{self, LanAddress};
use super::night::Night;
use super::phones::{GuestId, GuestState, Known, Out, RoomLogic, SavedRoom, SHARED_RELAY};
use super::relay::{test_relay, LinkStatus};
use super::settings::{CloudflareRelay, PhonePrefs, RelayChoice};
use egui::{Color32, RichText};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the relay must be unreachable before the window offers local
/// mode (short blips aren't worth a new code).
const OFFLINE_BEFORE_OFFER: Duration = Duration::from_secs(20);

const GREEN: Color32 = Color32::from_rgb(90, 200, 120);
const AMBER: Color32 = Color32::from_rgb(230, 180, 60);
const RED: Color32 = Color32::from_rgb(230, 90, 90);

/// A status dot (painted: not every font has a "●").
fn dot(ui: &mut egui::Ui, color: Color32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
    r
}

/// A job running on its own thread (Test connection, Cloudflare setup).
#[derive(Default)]
struct Job {
    /// Progress line while running; the outcome when done.
    state: Arc<Mutex<JobState>>,
}

#[derive(Clone, Default)]
enum JobState {
    #[default]
    Idle,
    Running(String),
    Done(Result<String, String>),
    Deployed(Result<cloudflare::Deployed, String>),
}

impl Job {
    fn running(&self) -> bool {
        matches!(*self.state.lock().unwrap(), JobState::Running(_))
    }

    fn get(&self) -> JobState {
        self.state.lock().unwrap().clone()
    }

    fn start(
        &self,
        ctx: &egui::Context,
        first: &str,
        f: impl FnOnce(&dyn Fn(&str)) -> JobState + Send + 'static,
    ) {
        *self.state.lock().unwrap() = JobState::Running(first.into());
        let state = self.state.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let st = state.clone();
            let c = ctx.clone();
            let progress = move |p: &str| {
                *st.lock().unwrap() = JobState::Running(p.into());
                c.request_repaint();
            };
            let out = f(&progress);
            *state.lock().unwrap() = out;
            ctx.request_repaint();
        });
    }
}

#[derive(Default)]
pub struct PhonesWindow {
    pub open: bool,
    rename: Option<(GuestId, String)>,
    confirm_close: bool,
    test: Job,
    deploy: Job,
    token: String,
    domain: String,
    /// The password store couldn't keep the token (said under the setup).
    keyring_note: Option<String>,
    /// Updating the relay needs the token pasted again.
    need_token: bool,
    /// The settings window should switch to its Phones tab.
    pub want_settings: bool,
    /// Since when the relay hasn't been reachable.
    offline_since: Option<Instant>,
    /// This computer's addresses, looked at now and then (not every frame).
    lan: Option<(Instant, Vec<LanAddress>, Option<Ipv4Addr>)>,
    /// The KJ's remote (`remote_ui.rs`).
    remote: super::remote_ui::RemoteWindow,
}

/// What the top bar shows: a light and how many guests are waiting.
pub fn status_light(night: &Night) -> (Color32, String) {
    if !night.phones.is_open() {
        return (Color32::GRAY, "Phones are off".into());
    }
    let local = night.phones.is_local();
    if local && night.phones.lan_ip().is_none() {
        return (
            RED,
            "This computer isn't on a network: connect it to the Wi-Fi the phones use.".into(),
        );
    }
    match night.phones.status() {
        Some(LinkStatus::Online) if local => {
            (GREEN, "Phones on this computer's Wi-Fi can connect".into())
        }
        Some(LinkStatus::Online) => (GREEN, "Phones can connect".into()),
        Some(LinkStatus::Refused(e)) => (RED, e),
        Some(LinkStatus::Connecting {
            last_error: Some(e),
            ..
        }) if local => (AMBER, e),
        Some(LinkStatus::Connecting {
            last_error: Some(e),
            ..
        }) => (AMBER, format!("Reconnecting: {e}")),
        _ if local => (AMBER, "Starting…".into()),
        _ => (AMBER, "Connecting to the relay…".into()),
    }
}

/// What to check when no phone can open the page in local mode.
fn local_help(port: u16) -> String {
    let firewall = if cfg!(target_os = "windows") {
        "If Windows asked whether to allow Abyssal CDG Creator on networks, allow it on \
         private networks (Windows Security > Firewall & network protection > Allow an app \
         through firewall)."
            .to_string()
    } else if cfg!(target_os = "macos") {
        "If macOS asked whether to accept incoming connections, choose Allow (System \
         Settings > Network > Firewall > Options)."
            .to_string()
    } else {
        format!(
            "Linux firewalls often block it: on Fedora, for example, run \
             sudo firewall-cmd --add-port={port}/tcp (add --permanent to keep it)."
        )
    };
    format!(
        "If phones can't open the page:\n\
         - They must be on the same Wi-Fi as this computer, not mobile data.\n\
         - Some guest Wi-Fi networks keep devices apart (\"client isolation\"): use the main \
         Wi-Fi, or a phone's hotspot for everyone.\n\
         - This computer's firewall must let the app accept connections. {firewall}"
    )
}

/// Whether the settings differ from the open room (so the host is told
/// a change applies next time the room opens).
fn room_differs(room: &SavedRoom, prefs: &PhonePrefs) -> bool {
    match room.local_port {
        Some(port) => prefs.relay != RelayChoice::Local || prefs.local_port != port,
        None => prefs.relay_url().as_deref() != Some(room.relay.as_str()),
    }
}

/// How many guests need the host: waiting to be let in, or maybe someone
/// already here.
fn at_the_door(night: &Night) -> usize {
    let logic = &night.phones.logic;
    logic.guests.pending().count() + logic.questions(&night.show).len()
}

/// Guests at the door shown on the Host screen itself (the Phones window
/// has them all).
const DOOR_ROWS: usize = 3;

/// On the Host screen, so they can't be missed: guests waiting to be let
/// in, and guests who may be someone already here.
pub fn door_banner(ui: &mut egui::Ui, night: &mut Night) {
    let n = at_the_door(night);
    if n == 0 || !night.phones.is_open() {
        return;
    }
    egui::Panel::top("host_door").show(ui, |ui| {
        ui.add_space(4.0);
        let mut outs = Vec::new();
        door_rows(ui, night, DOOR_ROWS, &mut outs);
        night.phones.send_all(outs);
        if n > DOOR_ROWS {
            ui.label(format!("…and {} more in 📱 Phones.", n - DOOR_ROWS));
        }
        ui.add_space(4.0);
    });
}

/// "Ann, Bo, Cy and 14 more": who a [`RoomLogic::clear_answers`] button is
/// about.
fn names_short(logic: &RoomLogic, who: &[(GuestId, Known)]) -> String {
    let mut names: Vec<&str> = who
        .iter()
        .take(3)
        .filter_map(|(g, _)| logic.guests.get(*g))
        .map(|g| g.asked.as_deref().unwrap_or(&g.name))
        .collect();
    let more = match who.len().saturating_sub(3) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    if more.is_empty() && names.len() > 1 {
        let last = names.pop().expect("two or more");
        return format!("{} and {last}", names.join(", "));
    }
    names.join(", ") + &more
}

fn door_rows(ui: &mut egui::Ui, night: &mut Night, max: usize, outs: &mut Vec<Out>) {
    let waiting: Vec<(GuestId, String, String)> = night
        .phones
        .logic
        .guests
        .pending()
        .map(|g| {
            let n = &g.name;
            let what = match g.state {
                GuestState::Pending {
                    returning: Some(_), ..
                } => format!("{n} is back on a phone that forgot them. Is it really them?"),
                GuestState::Pending {
                    claims: Some(_), ..
                } => format!("You added a singer called {n}. Is this their phone?"),
                _ if g.regular.is_some() => {
                    format!("{n} is waiting, with a regular's name. Is it really them?")
                }
                _ => format!("{n} is waiting for you to let them in."),
            };
            (g.id, g.name.clone(), what)
        })
        .collect();
    if waiting.len() >= 2 && ui.button("✔ Let everyone in").clicked() {
        for (gid, ..) in &waiting {
            match night.phones.logic.approve(*gid, &mut night.show) {
                Ok(o) => outs.extend(o),
                Err(e) => night.message = Some((e.to_string(), true)),
            }
        }
        return;
    }
    let left = max.saturating_sub(waiting.len());
    // Everyone scanned a new code (e.g. after switching to local mode).
    let sure = night.phones.logic.clear_answers(&night.show);
    if sure.len() >= 2
        && ui
            .button(format!("✔ Same people: {}", names_short(&night.phones.logic, &sure)))
            .on_hover_text("For when everyone has just scanned a new code. Each gets their own place in line and songs back.")
            .clicked()
    {
        for (gid, who) in sure {
            match night.phones.logic.same_person(gid, who, &mut night.show) {
                Ok(o) => outs.extend(o),
                Err(e) => night.message = Some((e.to_string(), true)),
            }
        }
        return;
    }
    for (gid, name, what) in waiting.into_iter().take(max) {
        ui.push_id(("waiting", gid), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(what).strong().color(AMBER))
                    .on_hover_text("Check it's really them: anyone can type a name. Letting them in gives this phone that person's place in line, songs, photo and favorites, if there are any.");
                if ui.button("✔ Let in").clicked() {
                    match night.phones.logic.approve(gid, &mut night.show) {
                        Ok(o) => outs.extend(o),
                        Err(e) => night.message = Some((e.to_string(), true)),
                    }
                }
                if ui
                    .button("✖ Turn away")
                    .on_hover_text(format!("{name}'s phone can't join this room again."))
                    .clicked()
                {
                    outs.extend(night.phones.logic.decline(gid));
                }
            });
        });
    }
    for q in night
        .phones
        .logic
        .questions(&night.show)
        .into_iter()
        .take(left)
    {
        ui.push_id(("who", q.guest), |ui| {
            ui.horizontal_wrapped(|ui| {
                let one = q.known.len() == 1;
                ui.strong(match &q.known[0] {
                    (Known::Regular, ..) => format!("{} joined. Is this your regular?", q.name),
                    (Known::Past, n, _) if one => format!(
                        "{} says they've sung here before. Same person as {n} from earlier nights?",
                        q.name
                    ),
                    (_, n, _) if one => format!("{} joined. Same person as {n}?", q.name),
                    _ => format!("{} joined. Same person as one of these?", q.name),
                });
                for (who, n, online) in &q.known {
                    let label = if !one && *who == Known::Past {
                        format!("✔ {n} from earlier nights")
                    } else if one {
                        "✔ Same person".to_string()
                    } else {
                        format!("✔ {n}")
                    };
                    let mut tip = match who {
                        Known::Regular => {
                            format!("Gives them the photo and favorites kept for {n}.")
                        }
                        Known::Past => {
                            format!("Their phone lists the songs {n} sang here, with the keys.")
                        }
                        _ => format!(
                            "Gives this phone {n}'s place in line, songs, photo and favorites."
                        ),
                    };
                    tip.push_str(" Check it's really them: anyone can type a name.");
                    if *online {
                        tip.push_str(&format!(" {n}'s own phone was connected a moment ago."));
                    }
                    if ui.button(label).on_hover_text(tip).clicked() {
                        match night
                            .phones
                            .logic
                            .same_person(q.guest, *who, &mut night.show)
                        {
                            Ok(o) => outs.extend(o),
                            Err(e) => night.message = Some((e.to_string(), true)),
                        }
                    }
                }
                if ui
                    .button("✖ Someone else")
                    .on_hover_text(if super::names::is_new_phone(&q.name) {
                        "Their phone asks them for another name.".to_string()
                    } else {
                        format!("They stay as {}.", q.name)
                    })
                    .clicked()
                {
                    night.phones.logic.someone_else(q.guest);
                }
            });
        });
    }
}

impl PhonesWindow {
    /// The top bar's "📱 Phones" button.
    pub fn button(&mut self, ui: &mut egui::Ui, night: &Night) {
        let waiting = night.phones.logic.guests.pending().count();
        let (color, why) = status_light(night);
        let mut text = RichText::new(if waiting > 0 {
            format!("📱 Phones ({waiting} waiting)")
        } else {
            "📱 Phones".to_string()
        });
        if waiting > 0 {
            text = text.color(AMBER);
        }
        let r = ui.button(text);
        // The light, drawn on the button's corner.
        if night.phones.is_open() {
            ui.painter()
                .circle_filled(r.rect.right_top() + egui::vec2(-5.0, 5.0), 3.5, color);
        }
        if r.on_hover_text(format!("Song requests from guests' phones. {why}"))
            .clicked()
        {
            self.open = !self.open;
        }
    }

    /// The Phones window. Returns true if `prefs` changed.
    pub fn ui(&mut self, ctx: &egui::Context, night: &mut Night, prefs: &mut PhonePrefs) -> bool {
        self.remote.ui(ctx, night);
        if !self.open {
            return false;
        }
        let before = prefs.clone();
        let mut open = true;
        egui::Window::new("📱 Phones")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([440.0, 560.0])
            .default_pos(ctx.content_rect().right_top() + egui::vec2(-470.0, 80.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.contents(ui, night, prefs));
            });
        if !open {
            self.open = false;
        }
        self.close_dialog(ctx, night);
        self.rename_dialog(ctx, night);
        night.phone_prefs = prefs.clone();
        *prefs != before
    }

    fn contents(&mut self, ui: &mut egui::Ui, night: &mut Night, prefs: &mut PhonePrefs) {
        if !night.phones.is_open() {
            ui.label(
                "Guests scan a QR code and request songs from their own phones. You approve or \
                 remove anyone, and the rotation stays yours.",
            );
            ui.add_space(6.0);
            if prefs.relay == RelayChoice::Local {
                if ui
                    .button(RichText::new("📱 Open the room").strong())
                    .clicked()
                {
                    night.phones.open_local(prefs.local_port);
                }
                ui.label(
                    RichText::new(
                        "Local-only mode: phones on the same Wi-Fi as this computer can join, with \
                         no internet needed. Messages are encrypted, but the page isn't https \
                         (Host settings > Phones explains). To let phones join from any network, choose a relay \
                         there instead.",
                    )
                    .small()
                    .weak(),
                );
                if ui.button("⚙ Phone settings…").clicked() {
                    self.want_settings = true;
                }
                return;
            }
            if prefs.relay == RelayChoice::Cloudflare
                && prefs
                    .cloudflare
                    .as_ref()
                    .is_some_and(|cf| cf.deployed_by != env!("CARGO_PKG_VERSION"))
            {
                ui.label(
                    RichText::new(
                        "Your relay was set up by another version of Abyssal: update it so phones \
                         get this version's page.",
                    )
                    .color(AMBER),
                );
                if ui.button("⚙ Update the relay…").clicked() {
                    self.want_settings = true;
                }
            }
            match prefs.relay_url() {
                Some(url) => {
                    if ui
                        .button(RichText::new("📱 Open the room").strong())
                        .clicked()
                    {
                        night.phones.open(&url);
                    }
                    ui.label(
                        RichText::new(format!("Messages go through the relay at {url}, encrypted so the relay can't read them."))
                            .small()
                            .weak(),
                    );
                }
                None => {
                    ui.label(RichText::new("Choose a relay first: it passes messages between the phones and this app.").color(AMBER));
                    if ui.button("⚙ Set up phones…").clicked() {
                        self.want_settings = true;
                    }
                }
            }
            return;
        }

        // Status.
        let (color, why) = status_light(night);
        ui.horizontal(|ui| {
            dot(ui, color);
            ui.label(why);
        });
        if let Some(n) = night.phones.note.take() {
            night.message = Some((n, true));
        }
        if night.phones.is_local() {
            self.offline_since = None;
            match night.phones.phone_reached() {
                Some(ip) => {
                    ui.label(
                        RichText::new(format!("✔ A phone has opened the page ({ip})."))
                            .small()
                            .color(GREEN),
                    );
                }
                None => {
                    ui.collapsing("No phone has opened the page yet", |ui| {
                        ui.label(RichText::new(local_help(prefs.local_port)).small());
                    });
                }
            }
            if night.phones.old_code_seen() {
                ui.label(
                    RichText::new(
                        "⚠ A phone scanned an old QR code. Since 0.5.5 Wi-Fi only codes \
                         are different: print the new one and put it out instead.",
                    )
                    .small()
                    .color(AMBER),
                );
            }
            if night.phones.relay_room_waiting() {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("🌐 Back to the relay").clicked() {
                        night.phones.back_to_relay();
                    }
                    ui.label(
                        RichText::new(
                            "When the internet is back: the code on the tables works again. Phones \
                             on this code are disconnected; guests scan that one and you let them in.",
                        )
                        .small()
                        .weak(),
                    );
                });
            }
        } else {
            let online = matches!(night.phones.status(), Some(LinkStatus::Online));
            if online {
                self.offline_since = None;
            } else if self.offline_since.is_none() {
                self.offline_since = Some(Instant::now());
            }
            if self
                .offline_since
                .is_some_and(|t| t.elapsed() >= OFFLINE_BEFORE_OFFER)
            {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(
                        RichText::new("Can't reach the relay. Is the internet down?").color(AMBER),
                    );
                    ui.label(
                        RichText::new(
                            "Phones on this computer's Wi-Fi can still request songs in local \
                             mode: guests join the Wi-Fi and scan a new code. Their songs stay, and \
                             you let each one back in. When the internet is back, switch back and \
                             the code on the tables works again.",
                        )
                        .small(),
                    );
                    if ui.button("📶 Switch to local mode").clicked() {
                        night.phones.switch_to_local(prefs.local_port);
                        self.offline_since = None;
                    }
                });
            }
        }
        ui.add_space(4.0);
        self.remote.section(ui, night, prefs);
        ui.add_space(4.0);

        // The code.
        let link = night.phones.guest_link().unwrap_or_default();
        let room_code = night.qr_texture(ui.ctx()).map(|t| t.id());
        let wifi_code = night.wifi_qr_texture(ui.ctx()).map(|t| t.id());
        if let Some(wifi) = wifi_code {
            ui.horizontal(|ui| {
                let size = egui::vec2(150.0, 150.0);
                ui.vertical(|ui| {
                    ui.add(egui::Image::new((wifi, size)).corner_radius(4.0));
                    ui.label(RichText::new("1. Join the Wi-Fi").small());
                });
                if let Some(code) = room_code {
                    ui.vertical(|ui| {
                        ui.add(egui::Image::new((code, size)).corner_radius(4.0));
                        ui.label(RichText::new("2. Sign up").small());
                    });
                }
            });
        }
        if night.phones.is_local() && !link.is_empty() {
            ui.label(RichText::new(&link).small().monospace());
        }
        ui.horizontal(|ui| {
            if let (Some(code), None) = (room_code, wifi_code) {
                let size = egui::vec2(180.0, 180.0);
                ui.add(egui::Image::new((code, size)).corner_radius(4.0));
            }
            ui.vertical(|ui| {
                ui.label("Guests scan this to join.");
                if ui.button("📋 Copy the link").clicked() {
                    ui.ctx().copy_text(link.clone());
                }
                ui.checkbox(&mut prefs.qr_on_screen, "Show it on the singer screen")
                    .on_hover_text("Between songs, in a corner of the TV.");
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Anyone with the code can join. Close the room for a new one.")
                        .small()
                        .weak(),
                );
            });
        });
        ui.add_space(6.0);
        ui.checkbox(&mut prefs.accepting, "Taking song requests")
            .on_hover_text(
                "Untick to pause requests (e.g. at last call). Guests can still look at songs.",
            );
        ui.checkbox(
            &mut prefs.approve_new,
            "New guests wait for me to let them in",
        )
        .on_hover_text(
            "Unticked: everyone gets straight in. Someone whose name is already \
             taken gets a number (Ann 2), and you're asked if they're the same person.",
        );
        ui.separator();

        // Waiting to be let in, and who's who.
        let mut outs: Vec<Out> = Vec::new();
        if at_the_door(night) > 0 {
            door_rows(ui, night, usize::MAX, &mut outs);
            ui.separator();
        }

        // Guests.
        let guests: Vec<(GuestId, String, Option<u32>, bool, bool)> = night
            .phones
            .logic
            .guests
            .list
            .iter()
            .filter(|g| g.state == GuestState::In)
            .map(|g| {
                (
                    g.id,
                    g.name.clone(),
                    g.singer,
                    night.phones.logic.online(g.id),
                    g.photo_blocked,
                )
            })
            .collect();
        ui.strong(format!("Guests ({})", guests.len()));
        if guests.is_empty() {
            ui.label(RichText::new("Nobody has joined yet.").weak());
        }
        for (gid, name, singer, online, blocked) in guests {
            let photo = night.phones.logic.photos.get(&gid).cloned();
            let tex = photo
                .as_ref()
                .and_then(|p| night.photo_texture(ui.ctx(), p));
            ui.horizontal(|ui| {
                dot(ui, if online { GREEN } else { Color32::GRAY })
                    .on_hover_text(if online { "Connected now" } else { "Not connected right now (their songs are kept)" });
                match &tex {
                    Some(t) => {
                        ui.add(egui::Image::new((t.id(), egui::vec2(24.0, 24.0))).corner_radius(12.0))
                            .on_hover_ui(|ui| {
                                ui.add(egui::Image::new((t.id(), egui::vec2(160.0, 160.0))).corner_radius(8.0));
                            });
                    }
                    // Names line up whether or not there's a photo.
                    None => {
                        ui.add_space(24.0 + ui.spacing().item_spacing.x);
                    }
                }
                let away = singer.and_then(|s| night.show.singer(s)).is_some_and(|s| s.away);
                let mut label = RichText::new(&name);
                if away {
                    label = label.weak();
                }
                let r = ui.add(egui::Label::new(label).sense(egui::Sense::click()));
                let mut menu = |ui: &mut egui::Ui| {
                    if ui.button("✏ Rename…").clicked() {
                        self.rename = Some((gid, name.clone()));
                        ui.close();
                    }
                    if let Some(sid) = singer {
                        let label = if away { "✔ Back" } else { "☕ Away (skip for now)" };
                        if ui.button(label).clicked() {
                            let _ = night.show.set_away(sid, !away);
                            ui.close();
                        }
                    }
                    ui.menu_button("🔗 This is really…", |ui| {
                        ui.label(RichText::new("Link this phone to a singer you added by hand. Their songs merge.").small().weak());
                        let choices: Vec<(u32, String)> = night
                            .show
                            .singers()
                            .iter()
                            .filter(|s| Some(s.id) != singer && night.phones.logic.guests.for_singer(s.id).is_none())
                            .map(|s| (s.id, s.name.clone()))
                            .collect();
                        if choices.is_empty() {
                            ui.label("No other singers without a phone.");
                        }
                        for (sid, sname) in choices {
                            if ui.button(&sname).clicked() {
                                match night.phones.logic.link(gid, sid, &mut night.show) {
                                    Ok(o) => outs.extend(o),
                                    Err(e) => night.message = Some((e.to_string(), true)),
                                }
                                ui.close();
                            }
                        }
                    });
                    if tex.is_some() {
                        if ui
                            .button("🖼 Remove their photo")
                            .on_hover_text("Takes it off the rotation and the singer screen. They can't add another unless you allow it again.")
                            .clicked()
                        {
                            night.phones.logic.remove_photo(gid);
                            ui.close();
                        }
                    } else if blocked && ui.button("🖼 Let them add a photo again").clicked() {
                        night.phones.logic.allow_photo(gid);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button("🚫 Remove from the room")
                        .on_hover_text("Disconnects their phone for good. Their singer and songs stay in the rotation.")
                        .clicked()
                    {
                        outs.extend(night.phones.logic.kick(gid));
                        ui.close();
                    }
                };
                r.context_menu(&mut menu);
                ui.menu_button("…", &mut menu);
                if away {
                    ui.label(RichText::new("away").small().weak());
                }
            });
        }
        night.phones.send_all(outs);
        self.regulars_ui(ui, night);
        ui.separator();
        if ui
            .button("Close the room…")
            .on_hover_text("Disconnects every phone; the QR code stops working.")
            .clicked()
        {
            self.confirm_close = true;
        }
    }

    fn close_dialog(&mut self, ctx: &egui::Context, night: &mut Night) {
        if !self.confirm_close {
            return;
        }
        egui::Window::new("Close the room?")
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    "Every phone is disconnected and this QR code stops working. Singers \
                     and their songs stay in the rotation. Opening the room again makes a \
                     new code.",
                );
                ui.add_space(4.0);
                ui.label(
                    "Keep tonight's guests as regulars? Next time, when someone joins with a \
                     regular's name, you're asked if it's them, and they get their photo and \
                     favorites back. Regulars and their photos stay on this computer.",
                );
                ui.horizontal(|ui| {
                    if ui
                        .button("Keep guests as regulars")
                        .on_hover_text("Their names and photos are kept (on this computer only). Forget any of them later under Regulars.")
                        .clicked()
                    {
                        night.phones.close_keeping_regulars();
                        self.confirm_close = false;
                    }
                    if ui
                        .button("Forget guests and their photos")
                        .on_hover_text("Regulars from earlier nights are kept.")
                        .clicked()
                    {
                        night.phones.close();
                        self.confirm_close = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_close = false;
                    }
                });
            });
    }

    /// Guests kept from earlier rooms, to look through and forget.
    fn regulars_ui(&mut self, ui: &mut egui::Ui, night: &mut Night) {
        let regulars: Vec<(u64, String, String, usize)> = night
            .phones
            .logic
            .regulars
            .list()
            .iter()
            .map(|r| (r.id, r.name.clone(), r.last_seen.clone(), r.stars.len()))
            .collect();
        if regulars.is_empty() {
            return;
        }
        ui.separator();
        egui::CollapsingHeader::new(format!("Regulars ({})", regulars.len()))
            .id_salt("phones_regulars")
            .show(ui, |ui| {
                ui.label(
                    RichText::new(
                        "Guests you kept when closing a room. Kept on this computer only.",
                    )
                    .small()
                    .weak(),
                );
                let mut forget = Vec::new();
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .id_salt("phones_regulars_scroll")
                    .show(ui, |ui| {
                        for (id, name, seen, stars) in &regulars {
                            let photo = night.phones.logic.regulars.photo(*id).cloned();
                            let tex = photo.and_then(|p| night.photo_texture(ui.ctx(), &p));
                            ui.horizontal(|ui| {
                                match &tex {
                                    Some(t) => {
                                        ui.add(
                                            egui::Image::new((t.id(), egui::vec2(24.0, 24.0)))
                                                .corner_radius(12.0),
                                        );
                                    }
                                    None => {
                                        ui.add_space(28.0);
                                    }
                                }
                                ui.label(name);
                                if !seen.is_empty() {
                                    ui.label(
                                        RichText::new(format!("last here {seen}")).small().weak(),
                                    );
                                }
                                if *stars > 0 {
                                    ui.label(
                                        RichText::new(format!("{stars} favorites")).small().weak(),
                                    )
                                    .on_hover_text(
                                        "Songs they added to their favorites on their phone",
                                    );
                                }
                                if ui
                                    .small_button("Forget")
                                    .on_hover_text("Forget this regular and their photo.")
                                    .clicked()
                                {
                                    forget.push(*id);
                                }
                            });
                        }
                    });
                if ui.button("Forget all regulars").clicked() {
                    forget.extend(regulars.iter().map(|r| r.0));
                }
                for id in forget {
                    night.phones.logic.regulars.forget(id);
                }
            });
    }

    fn rename_dialog(&mut self, ctx: &egui::Context, night: &mut Night) {
        let Some((gid, name)) = &mut self.rename else {
            return;
        };
        let gid = *gid;
        let mut done = false;
        let mut save = false;
        egui::Window::new("Rename guest")
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let r = ui.text_edit_singleline(name);
                if !r.has_focus() && !r.lost_focus() && ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                save = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    save |= ui.button("Rename").clicked();
                    done |= ui.button("Cancel").clicked();
                });
            });
        if save {
            let name = name.clone();
            match night.phones.logic.rename(gid, &name, &mut night.show) {
                Ok(o) => {
                    night.phones.send_all(o);
                    done = true;
                }
                Err(e) => night.message = Some((e.to_string(), true)),
            }
        }
        if done {
            self.rename = None;
        }
    }

    // ---- the Phones tab of Host settings -------------------------------------

    /// Returns true if `prefs` changed.
    /// `open_room`: the room that's open now, if any (a change of mode or
    /// relay applies the next time it opens).
    pub fn settings_ui(
        &mut self,
        ui: &mut egui::Ui,
        prefs: &mut PhonePrefs,
        open_room: Option<&SavedRoom>,
    ) -> bool {
        let before = prefs.clone();
        ui.label(
            "Phones and this app usually talk through a relay on the internet: guests can be on \
             any network, and nothing needs setting up on your router. Everything is encrypted \
             on the phones and in this app, so the relay passes along messages it can't read, \
             and it stores nothing. With no internet, this app can serve phones on its own Wi-Fi \
             instead.",
        );
        ui.add_space(8.0);
        ui.strong("How phones connect");
        ui.add_enabled_ui(SHARED_RELAY.is_some(), |ui| {
            ui.radio_value(
                &mut prefs.relay,
                RelayChoice::Shared,
                "Abyssal's shared relay",
            )
            .on_disabled_hover_text(
                "Not online yet: use your own Cloudflare account or relay for now.",
            );
        });
        if SHARED_RELAY.is_none() {
            ui.label(RichText::new("    Not online yet.").small().weak());
        }
        ui.radio_value(
            &mut prefs.relay,
            RelayChoice::Cloudflare,
            "Set one up on my Cloudflare account (free)",
        );
        if prefs.relay == RelayChoice::Cloudflare {
            ui.indent("cf", |ui| self.cloudflare_ui(ui, prefs));
        }
        ui.radio_value(&mut prefs.relay, RelayChoice::OwnUrl, "My own relay");
        if prefs.relay == RelayChoice::OwnUrl {
            ui.indent("own", |ui| {
                ui.label(
                    RichText::new(
                        "A relay you run (the code is in the relay folder of Abyssal's source).",
                    )
                    .small()
                    .weak(),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut prefs.own_url)
                            .hint_text("https://relay.example.com")
                            .desired_width(260.0),
                    );
                    self.test_button(ui, &prefs.own_url);
                });
                self.test_result(ui);
            });
        }
        ui.radio_value(
            &mut prefs.relay,
            RelayChoice::Local,
            "Only this computer's Wi-Fi (no internet)",
        );
        if prefs.relay == RelayChoice::Local {
            ui.indent("local", |ui| self.local_ui(ui, prefs));
        }
        if open_room.is_some_and(|r| room_differs(r, prefs)) {
            ui.label(
                RichText::new("The open room keeps its settings. These apply when you next open one (a new QR code).")
                    .color(AMBER),
            );
        }

        ui.add_space(8.0);
        ui.strong("Wi-Fi code (optional)");
        ui.label(
            RichText::new(
                "Shown next to the room's code (and on the singer screen with it), so guests join \
                 your Wi-Fi with one scan. Kept in this app's settings file.",
            )
            .small()
            .weak(),
        );
        egui::Grid::new("wifi").num_columns(2).show(ui, |ui| {
            ui.label("Wi-Fi name");
            ui.add(egui::TextEdit::singleline(&mut prefs.wifi_name).desired_width(200.0));
            ui.end_row();
            ui.label("Password");
            ui.add(
                egui::TextEdit::singleline(&mut prefs.wifi_password)
                    .password(true)
                    .hint_text("none for an open network")
                    .desired_width(200.0),
            );
            ui.end_row();
        });

        ui.add_space(8.0);
        ui.strong("Guests' photos");
        ui.checkbox(&mut prefs.photos, "Guests can add a photo")
            .on_hover_text(
                "From their phone's camera or photos. It's shown next to their name in the \
                 rotation and on the singer screen when they're up. Remove any photo from the \
                 guest's … menu in 📱 Phones. Photos stay on this computer and are deleted with \
                 the guest, unless you keep them as regulars when closing the room.",
            );

        ui.add_space(8.0);
        ui.strong("Line-up on phones");
        ui.checkbox(
            &mut prefs.lineup_songs,
            "Show what everyone is singing, not only who",
        )
        .on_hover_text(
            "Each guest's Line-up tab lists who's up, in order, with about how long until \
             each turn. Ticked, it also shows each turn's song. Guests always see their own \
             songs at the top of that tab.",
        );
        ui.checkbox(&mut prefs.popular, "Show guests what's popular tonight")
            .on_hover_text(
                "A \"Popular tonight\" list at the top of the phones' Songs tab: the songs \
                 sung most tonight. Songs still waiting in line count too when the line-up \
                 shows what everyone is singing.",
            );

        ui.checkbox(
            &mut prefs.popular_here,
            "Show guests what's popular here, over all nights",
        )
        .on_hover_text(
            "A \"Popular here\" list on the phones' Songs tab: the 20 songs sung most, counted \
             from tonight and your past nights' recaps. It doesn't say who sang them.",
        );

        ui.add_space(8.0);
        ui.strong("Names");
        ui.checkbox(&mut prefs.renames, "Guests can change their name")
            .on_hover_text(
                "On their phone's Me tab. A name somebody here already has is refused, and a \
                 name you gave someone stays. Someone who joins with a name that's taken is \
                 always asked for another one first.",
            );

        ui.add_space(8.0);
        ui.strong("Duets");
        ui.checkbox(
            &mut prefs.duets,
            "Guests can ask each other to sing a song together",
        )
        .on_hover_text(
            "A \"Sing with someone\" button on each song, with a list of the guests in the room. \
             The other guest's phone asks them, Yes or No. The song is in line either way. You \
             can always set a duet yourself: right-click a queued song, Sing with…",
        );

        ui.add_space(8.0);
        ui.strong("Cheers");
        ui.checkbox(
            &mut prefs.reactions,
            "Guests can cheer for the singer from their phones",
        )
        .on_hover_text(
            "Five buttons on the phones' Line-up tab (clap, fire, love, haha, party). Each tap \
             floats up the edge of the singer screen, beside the lyrics and clear of the QR \
             codes.",
        );
        ui.add_enabled(
            prefs.reactions,
            egui::Checkbox::new(
                &mut prefs.crowd_card,
                "Show the crowd's cheers on the singer screen after each song",
            ),
        )
        .on_hover_text(
            "For 8 seconds after a song: who sang, and how many of each cheer they got. Guests \
             can keep cheering meanwhile. The next singer comes up after it.",
        );

        ui.add_space(8.0);
        ui.strong("Songs you don't have");
        ui.checkbox(
            &mut prefs.asks,
            "Guests can ask for a song that isn't in the library",
        )
        .on_hover_text(
            "The phone page gets \"Can't find your song? Ask for it\". Requests land in \
             📝 Requests on the Host screen, a list to work through after the night.",
        );
        ui.add_enabled_ui(prefs.asks, |ui| {
            ui.label(
                RichText::new(
                    "Have your own song request page? Enter its address: phones open it instead, \
                     and its QR code can go on the singer screen (even with no phone room open).",
                )
                .small()
                .weak(),
            );
            ui.add(
                egui::TextEdit::singleline(&mut prefs.ask_link)
                    .hint_text("https://example.com/requests")
                    .desired_width(300.0),
            );
            if !prefs.ask_link.trim().is_empty()
                && crate::host::protocol::web_link(&prefs.ask_link).is_none()
            {
                ui.label(
                    RichText::new("That isn't a web address (it should start with https://).")
                        .color(AMBER),
                );
            }
            ui.add_enabled_ui(prefs.ask_link().is_some(), |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut prefs.ask_link_on_screen,
                        "Show its QR code on the singer screen, captioned",
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut prefs.ask_link_caption)
                            .hint_text(crate::host::settings::DEFAULT_ASK_CAPTION)
                            .desired_width(140.0),
                    );
                });
            });
        });

        ui.add_space(8.0);
        ui.strong("Tips");
        ui.label(
            RichText::new(
                "Have a tip page (a payment app's link, or your own page)? Enter its address: \
                 guests get a button for it on their phones, and its QR code can go on the \
                 singer screen. No money goes through the app. Each venue has its own, so \
                 leave it empty where tips aren't welcome.",
            )
            .small()
            .weak(),
        );
        ui.add(
            egui::TextEdit::singleline(&mut prefs.tip_link)
                .hint_text("https://example.com/your-name")
                .desired_width(300.0),
        );
        if !prefs.tip_link.trim().is_empty() && prefs.tip_link().is_none() {
            ui.label(
                RichText::new("That isn't a web address (it should start with https://).")
                    .color(AMBER),
            );
        }
        ui.add_enabled_ui(prefs.tip_link().is_some(), |ui| {
            ui.horizontal(|ui| {
                ui.label("Its words");
                ui.add(
                    egui::TextEdit::singleline(&mut prefs.tip_caption)
                        .hint_text(crate::host::settings::DEFAULT_TIP_CAPTION)
                        .char_limit(crate::host::settings::MAX_TIP_CAPTION_CHARS)
                        .desired_width(160.0),
                );
            });
            ui.checkbox(
                &mut prefs.tip_on_screen,
                "Show its QR code on the singer screen",
            );
            ui.checkbox(
                &mut prefs.tip_on_phones,
                "A button for it on guests' phones",
            );
        });

        ui.add_space(8.0);
        ui.strong("QR codes on the singer screen");
        let q = &mut prefs.qr;
        egui::Grid::new("qr_look").num_columns(2).show(ui, |ui| {
            ui.label("Size");
            ui.add(
                egui::Slider::new(&mut q.size_pct, crate::host::settings::QR_SIZE_RANGE)
                    .suffix("% of the screen's height"),
            );
            ui.end_row();
            ui.label("Brightness");
            ui.add(
                egui::Slider::new(
                    &mut q.brightness_pct,
                    crate::host::settings::QR_BRIGHTNESS_RANGE,
                )
                .suffix("%"),
            )
            .on_hover_text(
                "Dims the white card, so it isn't glaring in a dark room. Check a phone still \
                 reads it from where guests sit.",
            );
            ui.end_row();
            ui.label("Color");
            ui.horizontal_wrapped(|ui| {
                use crate::host::settings::QrColor;
                for c in QrColor::ALL {
                    let [r, g, b] = c.rgb();
                    let fill = egui::Color32::from_rgb(r, g, b);
                    let on = q.color == c;
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                    ui.painter().rect_filled(rect.shrink(3.0), 4.0, fill);
                    ui.painter().rect_stroke(
                        rect.shrink(if on { 1.0 } else { 3.0 }),
                        5.0,
                        egui::Stroke::new(
                            if on { 2.5 } else { 1.0 },
                            if on {
                                ui.visuals().selection.stroke.color
                            } else {
                                egui::Color32::DARK_GRAY
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    if resp.on_hover_text(c.name()).clicked() {
                        q.color = c;
                    }
                }
            });
            ui.end_row();
            ui.label("Corner");
            ui.horizontal_wrapped(|ui| {
                use crate::host::settings::QrCorner;
                for (c, label) in [
                    (QrCorner::BottomRight, "Bottom right"),
                    (QrCorner::BottomLeft, "Bottom left"),
                    (QrCorner::TopRight, "Top right"),
                    (QrCorner::TopLeft, "Top left"),
                    (QrCorner::Moving, "Moving"),
                ] {
                    let r = ui.radio_value(&mut q.corner, c, label);
                    if c == QrCorner::Moving {
                        r.on_hover_text(
                            "Moves to the next corner every minute, so it never covers the same \
                             spot for long. Other codes move round with it.",
                        );
                    }
                }
            });
            ui.end_row();
        });
        ui.checkbox(&mut q.during_songs, "Keep them on screen during songs")
            .on_hover_text(
                "So guests can join while someone sings. Make them smaller or dimmer, or pick a \
                 corner, so they don't cover the lyrics. Unticked, they only show between songs.",
            );
        ui.label(
            RichText::new(
                "The corner is for the room's code; the Wi-Fi and request-page codes take the \
                 next corners round.",
            )
            .small()
            .weak(),
        );
        *prefs != before
    }

    fn local_ui(&mut self, ui: &mut egui::Ui, prefs: &mut PhonePrefs) {
        ui.label(
            RichText::new(
                "For parties with no internet. This app serves the phone page itself, and guests \
                 join the same Wi-Fi as this computer. Messages are encrypted, so someone watching \
                 the Wi-Fi sees only scrambled text. The page itself isn't https (a home network \
                 has no certificate), so someone who tampers with the Wi-Fi's traffic could change \
                 it. Fine for a home or private Wi-Fi; on a big open one, prefer a relay.",
            )
            .small()
            .weak(),
        );
        if self
            .lan
            .as_ref()
            .is_none_or(|(t, _, _)| t.elapsed() >= Duration::from_secs(3))
        {
            self.lan = Some((
                Instant::now(),
                local::lan_addresses(),
                local::default_route_ip(),
            ));
        }
        let (_, list, route) = self.lan.as_ref().expect("just set");
        let auto = local::pick_address("", list, *route);
        let chosen = prefs.local_address.trim().to_string();
        let shown = if chosen.is_empty() {
            match auto {
                Some(ip) => format!("Automatic ({ip})"),
                None => "Automatic (no network right now)".into(),
            }
        } else if list.iter().any(|a| a.ip.to_string() == chosen) {
            chosen.clone()
        } else {
            format!("{chosen} (not on this computer now: automatic is used)")
        };
        ui.horizontal(|ui| {
            ui.label("Address phones use");
            egui::ComboBox::from_id_salt("lan_addr")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut prefs.local_address, String::new(), "Automatic");
                    for a in list {
                        ui.selectable_value(
                            &mut prefs.local_address,
                            a.ip.to_string(),
                            format!("{} ({})", a.ip, a.interface),
                        );
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Port");
            ui.add(egui::DragValue::new(&mut prefs.local_port).range(1024..=65535));
        });
        let used = local::pick_address(&chosen, list, *route);
        if let Some(ip) = used.filter(|ip| !local::is_private_address(*ip)) {
            ui.colored_label(
                egui::Color32::from_rgb(230, 160, 60),
                format!(
                    "⚠ {ip} is a public internet address, so people outside your Wi-Fi could \
                     reach the page too (they'd still need the room's code). If this computer \
                     has a home network address, pick that instead."
                ),
            );
        }
        ui.label(
            RichText::new(
                "If your router lets you, give this computer a fixed address, so a printed code \
                 keeps working from one party to the next.",
            )
            .small()
            .weak(),
        );
    }

    fn test_button(&mut self, ui: &mut egui::Ui, url: &str) {
        let url = url.trim().to_string();
        if ui
            .add_enabled(
                !self.test.running() && !url.is_empty(),
                egui::Button::new("Test connection"),
            )
            .clicked()
        {
            self.test.start(ui.ctx(), "Testing…", move |_| {
                JobState::Done(test_relay(&url))
            });
        }
    }

    fn test_result(&self, ui: &mut egui::Ui) {
        match self.test.get() {
            JobState::Running(p) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(p);
                });
            }
            JobState::Done(Ok(m)) => {
                ui.label(RichText::new(format!("✔ {m}")).color(GREEN));
            }
            JobState::Done(Err(e)) => {
                ui.label(RichText::new(format!("⚠ {e}")).color(RED));
            }
            _ => {}
        }
    }

    fn cloudflare_ui(&mut self, ui: &mut egui::Ui, prefs: &mut PhonePrefs) {
        if let JobState::Deployed(res) = self.deploy.get() {
            match res {
                Ok(d) => {
                    prefs.cloudflare = Some(CloudflareRelay {
                        account_id: d.account_id,
                        account_name: d.account_name,
                        script: cloudflare::SCRIPT.into(),
                        url: d.url,
                        custom_domain: d.custom_domain,
                        deployed_by: env!("CARGO_PKG_VERSION").into(),
                    });
                    *self.deploy.state.lock().unwrap() =
                        JobState::Done(Ok("The relay is ready.".into()));
                }
                Err(e) => *self.deploy.state.lock().unwrap() = JobState::Done(Err(e)),
            }
        }
        if let Some(cf) = prefs.cloudflare.clone() {
            ui.horizontal(|ui| {
                dot(ui, GREEN);
                ui.label(format!("Relay at {} ({})", cf.url, cf.account_name));
            });
            let outdated = cf.deployed_by != env!("CARGO_PKG_VERSION");
            ui.horizontal(|ui| {
                let url = cf.url.clone();
                self.test_button(ui, &url);
                let label = if outdated { "Update the relay" } else { "Set it up again" };
                if ui
                    .add_enabled(!self.deploy.running(), egui::Button::new(label))
                    .on_hover_text("Uploads the relay from this version of Abyssal.")
                    .clicked()
                {
                    match cloudflare::load_token() {
                        Some(t) => self.start_deploy(ui.ctx(), t, cf.custom_domain.clone()),
                        None => self.need_token = true,
                    }
                }
                if ui.button("Forget").on_hover_text("Forget this relay and delete the token from this computer. (The relay stays on your Cloudflare account until you delete it there.)").clicked() {
                    cloudflare::forget_token();
                    prefs.cloudflare = None;
                    if prefs.relay == RelayChoice::Cloudflare {
                        prefs.relay = RelayChoice::OwnUrl;
                    }
                }
            });
            if outdated {
                ui.label(RichText::new("This relay was set up by another version of Abyssal: update it so phones get the matching page.").small().color(AMBER));
            }
            if self.need_token {
                ui.label("Paste your Cloudflare API token again (it isn't in this computer's password store):");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.token)
                            .password(true)
                            .desired_width(240.0),
                    );
                    let ready = !self.token.trim().is_empty() && !self.deploy.running();
                    if ui.add_enabled(ready, egui::Button::new("Update")).clicked() {
                        let token = self.token.trim().to_string();
                        self.keyring_note = cloudflare::save_token(&token).err().map(|e| {
                            format!("{e} The relay works anyway; to update it later, paste the token again.")
                        });
                        self.token.clear();
                        self.need_token = false;
                        self.start_deploy(ui.ctx(), token, cf.custom_domain.clone());
                    }
                });
            }
            self.test_result(ui);
        } else {
            ui.label(
                "1. Sign in at dash.cloudflare.com (a free account is fine).\n\
                 2. My Profile > API Tokens > Create Token > \"Edit Cloudflare Workers\" template.\n\
                 3. Paste the token here.",
            );
            if ui.link("Open Cloudflare's API Tokens page").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(
                    "https://dash.cloudflare.com/profile/api-tokens",
                ));
            }
            ui.horizontal(|ui| {
                ui.label("API token");
                ui.add(
                    egui::TextEdit::singleline(&mut self.token)
                        .password(true)
                        .desired_width(240.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Custom domain");
                ui.add(
                    egui::TextEdit::singleline(&mut self.domain)
                        .hint_text("optional, e.g. karaoke.example.com")
                        .desired_width(240.0),
                );
            });
            ui.label(RichText::new("Leave it empty to use a free workers.dev address. A custom domain must be on the same Cloudflare account.").small().weak());
            let ready = !self.token.trim().is_empty() && !self.deploy.running();
            if ui
                .add_enabled(ready, egui::Button::new("Set up the relay"))
                .clicked()
            {
                let token = self.token.trim().to_string();
                let domain = Some(self.domain.trim().to_string()).filter(|d| !d.is_empty());
                // Without a password store (some Linux setups) the relay is
                // still set up; updating it later asks for the token again.
                self.keyring_note = cloudflare::save_token(&token).err().map(|e| {
                    format!(
                        "{e} The relay works anyway; to update it later, paste the token again."
                    )
                });
                self.token.clear();
                self.start_deploy(ui.ctx(), token, domain);
            }
            ui.label(RichText::new("The token is kept in this computer's password store, so Abyssal can update the relay later. It's never sent anywhere but Cloudflare.").small().weak());
        }
        if let Some(n) = &self.keyring_note {
            ui.label(RichText::new(n).small().color(AMBER));
        }
        match self.deploy.get() {
            JobState::Running(p) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(p);
                });
            }
            JobState::Done(Ok(m)) => {
                ui.label(RichText::new(format!("✔ {m}")).color(GREEN));
            }
            JobState::Done(Err(e)) => {
                ui.label(RichText::new(format!("⚠ {e}")).color(RED));
            }
            _ => {}
        }
    }

    fn start_deploy(&self, ctx: &egui::Context, token: String, domain: Option<String>) {
        self.deploy.start(ctx, "Starting…", move |progress| {
            JobState::Deployed(cloudflare::deploy(
                cloudflare::API,
                &token,
                domain.as_deref(),
                progress,
            ))
        });
    }
}
