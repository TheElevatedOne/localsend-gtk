//! "Share via link" and "Receive via link": the links (and a QR code) for
//! browsers, and the requests of the browsers.

use super::widgets::{self, label, label_with, row, section, switch_row};
use super::{App, ServerState, WebRequestState, WebState};
use crate::i18n::{tr, tr_args, tr_plural};
use gtk::glib;
use gtk::prelude::*;
use qrcode::{Color, EcLevel, QrCode};
use std::rc::Weak;

pub struct WebPage {
    pub root: gtk::Box,
    title: gtk::Label,
    status: gtk::Label,
    links: gtk::ListBox,
    qr: gtk::Picture,
    qr_frame: gtk::Box,
    hint: gtk::Label,
    share_options: gtk::Box,
    auto_accept: gtk::Switch,
    pin: gtk::Switch,
    pin_label: gtk::Label,
    requests_section: gtk::Box,
    requests: gtk::ListBox,
    no_requests: gtk::Label,
    shown_links: std::cell::RefCell<Vec<String>>,
}

fn status_label(text: &str) -> gtk::Label {
    let label = label_with(text, &["dim-label"]);
    label.set_wrap(false);
    label
}

fn random_pin() -> String {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let number = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
    format!("{number:06}")
}

impl WebPage {
    pub fn new(app: &Weak<App>) -> Self {
        let content = widgets::vbox(8);
        content.add_css_class("page");
        let (header, back, title) = widgets::page_header(&tr("webSharePage.title"));
        back.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.go_back();
                }
            }
        });
        let stop = widgets::text_button("media-playback-stop-symbolic", &tr("general.stop"));
        stop.add_css_class("destructive-action");
        stop.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.stop_web();
                }
            }
        });
        header.append(&stop);
        content.append(&header);

        let status = label_with("", &["dim-label"]);
        content.append(&status);

        let links = gtk::ListBox::new();
        links.add_css_class("panel");
        links.set_selection_mode(gtk::SelectionMode::None);
        content.append(&links);

        let qr = gtk::Picture::new();
        qr.set_can_shrink(false);
        let qr_frame = widgets::vbox(0);
        qr_frame.add_css_class("qr");
        qr_frame.set_halign(gtk::Align::Center);
        qr_frame.set_margin_top(12);
        qr_frame.append(&qr);
        content.append(&qr_frame);

        let hint = label_with("", &["dim-label", "caption"]);
        hint.set_xalign(0.5);
        hint.set_justify(gtk::Justification::Center);
        content.append(&hint);

        let (share_options, panel) = section(&tr("general.settings"));
        let (auto_row, auto_accept) = switch_row(&tr("webSharePage.autoAccept"), None, false);
        panel.append(&auto_row);
        let pin_box = widgets::hbox(8);
        let pin_label = label_with("", &["dim-label"]);
        pin_label.set_wrap(false);
        pin_box.append(&pin_label);
        let pin = gtk::Switch::new();
        pin.update_property(&[gtk::accessible::Property::Label(&tr(
            "webSharePage.requirePin",
        ))]);
        pin_box.append(&pin);
        panel.append(&row(&tr("webSharePage.requirePin"), None, &pin_box));
        content.append(&share_options);
        auto_accept.connect_active_notify({
            let app = app.clone();
            move |switch| {
                if let Some(app) = app.upgrade()
                    && app.settings.borrow().share_via_link_auto_accept != switch.is_active()
                {
                    app.update_settings(|settings| {
                        settings.share_via_link_auto_accept = switch.is_active()
                    });
                    app.ui().settings_page.refresh(&app);
                }
            }
        });
        pin.connect_active_notify({
            let app = app.clone();
            move |switch| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let current = match &*app.web.borrow() {
                    WebState::Share { pin, .. } => pin.is_some(),
                    _ => return,
                };
                if current != switch.is_active() {
                    app.set_web_pin(switch.is_active().then(random_pin));
                    app.ui().web_page.refresh(&app);
                }
            }
        });

        let (requests_section, panel) = section(&tr("webSharePage.requests"));
        // The list draws the panel itself; the wrapper only holds it.
        panel.remove_css_class("panel");
        let requests = gtk::ListBox::new();
        requests.add_css_class("panel");
        requests.set_selection_mode(gtk::SelectionMode::None);
        panel.append(&requests);
        let no_requests = label_with(&tr("webSharePage.noRequests"), &["dim-label"]);
        no_requests.set_margin_top(8);
        no_requests.set_margin_bottom(8);
        no_requests.set_margin_start(12);
        panel.append(&no_requests);
        content.append(&requests_section);

        let root = widgets::vbox(0);
        root.append(&widgets::scrolled(&content));
        Self {
            root,
            title,
            status,
            links,
            qr,
            qr_frame,
            hint,
            share_options,
            auto_accept,
            pin,
            pin_label,
            requests_section,
            requests,
            no_requests,
            shown_links: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// Forgets the shown links, so the next refresh redraws them.
    pub fn rebuild(&self, app: &App) {
        self.shown_links.borrow_mut().clear();
        self.refresh(app);
    }

    pub fn refresh(&self, app: &App) {
        let web = app.web.borrow();
        let share = matches!(&*web, WebState::Share { .. });
        self.title.set_text(&if share {
            tr("webSharePage.title")
        } else {
            tr("webReceivePage.title")
        });
        self.share_options.set_visible(share);
        self.requests_section.set_visible(share);

        let server = app.server.borrow().clone();
        let links: Vec<String> = match (&*web, &server) {
            (WebState::Off, _) => Vec::new(),
            (
                _,
                ServerState::Running {
                    port,
                    https,
                    addresses,
                },
            ) => {
                let scheme = if *https { "https" } else { "http" };
                let mut sorted = addresses.clone();
                sorted.sort_by_key(|address| !address.is_ipv4());
                sorted
                    .iter()
                    .map(|address| match address.ip() {
                        std::net::IpAddr::V4(ip) => format!("{scheme}://{ip}:{port}"),
                        std::net::IpAddr::V6(ip) => format!("{scheme}://[{ip}]:{port}"),
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let status = match (&*web, &server) {
            (WebState::Off, _) => tr("general.offline"),
            (_, ServerState::Starting) => tr("webSharePage.loading"),
            (_, ServerState::Failed(error)) => format!("{} {error}", tr("webSharePage.error")),
            (_, ServerState::Stopped) => tr("general.offline"),
            (_, ServerState::Running { .. }) if links.is_empty() => tr("gtk.web.noNetwork"),
            (_, ServerState::Running { .. }) => tr_plural("webSharePage.openLink", links.len()),
        };
        self.status.set_text(&status);

        if *self.shown_links.borrow() != links {
            widgets::clear_list(&self.links);
            for link in &links {
                let line = widgets::hbox(8);
                let text = label(link);
                text.add_css_class("monospace");
                text.set_selectable(true);
                text.set_hexpand(true);
                line.append(&text);
                let copy = widgets::icon_button("edit-copy-symbolic", &tr("general.copy"));
                copy.add_css_class("flat");
                copy.connect_clicked({
                    let app = app.weak();
                    let link = link.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            app.copy(&link);
                        }
                    }
                });
                line.append(&copy);
                let zoom = widgets::icon_button("zoom-in-symbolic", &tr("dialogs.zoom.title"));
                zoom.add_css_class("flat");
                zoom.connect_clicked({
                    let app = app.weak();
                    let link = link.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            zoom_dialog(&app, &link);
                        }
                    }
                });
                line.append(&zoom);
                let open = widgets::icon_button("web-browser-symbolic", &tr("general.open"));
                open.add_css_class("flat");
                open.connect_clicked({
                    let app = app.weak();
                    let link = link.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            app.open_uri(&link);
                        }
                    }
                });
                line.append(&open);
                self.links.append(&line);
            }
            match links.first().and_then(|link| qr_texture(link)) {
                Some(texture) => self.qr.set_paintable(Some(&texture)),
                None => self.qr.set_paintable(gtk::gdk::Paintable::NONE),
            }
            *self.shown_links.borrow_mut() = links.clone();
        }
        self.links.set_visible(!links.is_empty());
        self.qr_frame.set_visible(!links.is_empty());

        let https = matches!(server, ServerState::Running { https: true, .. });
        let mut hint = String::new();
        if https {
            hint.push_str(&format!(
                "{}: {}. {}",
                tr("webSharePage.encryption"),
                tr("general.on"),
                tr("webSharePage.encryptionHint")
            ));
        }
        if let WebState::Share { pin: Some(pin), .. } = &*web {
            if !hint.is_empty() {
                hint.push('\n');
            }
            hint.push_str(&tr_args("webSharePage.pinHint", &[("pin", pin)]));
        }
        self.hint.set_text(&hint);
        self.hint.set_visible(!hint.is_empty());

        if self.auto_accept.is_active() != app.settings.borrow().share_via_link_auto_accept {
            self.auto_accept
                .set_active(app.settings.borrow().share_via_link_auto_accept);
        }

        widgets::clear_list(&self.requests);
        if let WebState::Share { pin, requests, .. } = &*web {
            if self.pin.is_active() != pin.is_some() {
                self.pin.set_active(pin.is_some());
            }
            self.pin_label.set_text(
                &pin.as_ref()
                    .map(|pin| format!("PIN: {pin}"))
                    .unwrap_or_default(),
            );
            self.no_requests.set_visible(requests.is_empty());
            self.requests.set_visible(!requests.is_empty());
            for request in requests.iter().rev() {
                let line = widgets::hbox(8);
                let text = widgets::vbox(2);
                text.set_hexpand(true);
                text.append(&label(&request.ip));
                if let Some(agent) = &request.user_agent {
                    let agent = label_with(agent, &["dim-label", "caption"]);
                    agent.set_wrap(false);
                    agent.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    text.append(&agent);
                }
                line.append(&text);
                match &request.state {
                    WebRequestState::Pending(_) => {
                        let decline =
                            widgets::text_button("window-close-symbolic", &tr("general.decline"));
                        let accept =
                            widgets::text_button("object-select-symbolic", &tr("general.accept"));
                        accept.add_css_class("suggested-action");
                        for (button, answer) in [(&decline, false), (&accept, true)] {
                            button.connect_clicked({
                                let app = app.weak();
                                let session_id = request.session_id.clone();
                                move |_| {
                                    let Some(app) = app.upgrade() else {
                                        return;
                                    };
                                    // Answering refreshes this list; leave the handler first.
                                    let session_id = session_id.clone();
                                    glib::idle_add_local_once(move || {
                                        app.answer_web_request(&session_id, answer)
                                    });
                                }
                            });
                            line.append(button);
                        }
                    }
                    WebRequestState::Accepted => {
                        line.append(&status_label(&tr("general.accepted")))
                    }
                    WebRequestState::Declined => line.append(&status_label(&tr("web.rejected"))),
                }
                self.requests.append(&line);
            }
        }
    }
}

/// The QR code of `text`, black on white, 6 px per module.
/// The link (and the PIN) in large type, to read from across the room.
fn zoom_dialog(app: &App, link: &str) {
    let (window, content) = widgets::dialog(app.window.upcast_ref(), &tr("dialogs.zoom.title"));
    window.set_default_width(720);
    let text = label_with(link, &["zoom"]);
    text.set_xalign(0.5);
    text.set_justify(gtk::Justification::Center);
    text.set_wrap_mode(gtk::pango::WrapMode::Char);
    text.set_selectable(true);
    content.append(&text);
    if let WebState::Share { pin, requests, .. } = &*app.web.borrow() {
        if let Some(pin) = pin {
            let pin = label_with(&format!("🔑 {pin}"), &["zoom"]);
            pin.set_xalign(0.5);
            content.append(&pin);
        }
        let pending = requests
            .iter()
            .filter(|request| matches!(request.state, WebRequestState::Pending(_)))
            .count();
        if pending > 0 {
            let pending = label_with(
                &tr_args(
                    "webSharePage.pendingRequests",
                    &[("n", &pending.to_string())],
                ),
                &["error-text"],
            );
            pending.set_xalign(0.5);
            content.append(&pending);
        }
    }
    let close = gtk::Button::with_label(&tr("general.close"));
    close.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    widgets::dialog_buttons(&content, &[&close]);
    window.present();
}

fn qr_texture(text: &str) -> Option<gtk::gdk::MemoryTexture> {
    let code = QrCode::with_error_correction_level(text, EcLevel::L).ok()?;
    let modules = code.width();
    let colors = code.to_colors();
    const SCALE: usize = 6;
    let size = modules * SCALE;
    let mut pixels = vec![255u8; size * size * 3];
    for (index, color) in colors.iter().enumerate() {
        if *color != Color::Dark {
            continue;
        }
        let (mx, my) = (index % modules, index / modules);
        for y in my * SCALE..(my + 1) * SCALE {
            let row = y * size * 3;
            pixels[row + mx * SCALE * 3..row + (mx + 1) * SCALE * 3].fill(0);
        }
    }
    let bytes = glib::Bytes::from_owned(pixels);
    Some(gtk::gdk::MemoryTexture::new(
        size as i32,
        size as i32,
        gtk::gdk::MemoryFormat::R8g8b8,
        &bytes,
        size * 3,
    ))
}
