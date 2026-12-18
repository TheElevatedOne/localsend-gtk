//! The Receive tab: this device's name and addresses, the server state and
//! Quick Save.

use super::widgets::{self, label_with};
use super::{App, Page, ServerState};
use crate::config::QuickSave;
use gtk::prelude::*;
use std::rc::Weak;

pub struct ReceivePage {
    pub root: gtk::Box,
    alias: gtk::Label,
    addresses: gtk::Label,
    status: gtk::Label,
    retry: gtk::Button,
    quick_save: Vec<(QuickSave, gtk::ToggleButton)>,
}

impl ReceivePage {
    pub fn new(app: &Weak<App>) -> Self {
        let root = widgets::vbox(0);
        root.add_css_class("page");

        let top = widgets::hbox(6);
        top.append(&widgets::spacer());
        let history = widgets::icon_button("document-open-recent-symbolic", "History");
        history.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.show_page(Page::History);
                }
            }
        });
        top.append(&history);
        root.append(&top);

        let center = widgets::vbox(10);
        center.set_valign(gtk::Align::Center);
        center.set_halign(gtk::Align::Center);
        center.set_vexpand(true);

        let logo = gtk::Image::from_paintable(Some(&super::logo_texture()));
        logo.set_pixel_size(180);
        logo.set_margin_bottom(12);
        center.append(&logo);

        let alias = label_with("", &["alias"]);
        alias.set_xalign(0.5);
        alias.set_justify(gtk::Justification::Center);
        alias.set_selectable(true);
        center.append(&alias);

        let addresses = label_with("", &["dim-label"]);
        addresses.set_xalign(0.5);
        addresses.set_justify(gtk::Justification::Center);
        addresses.set_selectable(true);
        center.append(&addresses);

        let status_row = widgets::hbox(8);
        status_row.set_halign(gtk::Align::Center);
        let status = label_with("", &["caption"]);
        status.set_xalign(0.5);
        status_row.append(&status);
        let retry = gtk::Button::with_label("Restart");
        retry.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.start_network();
                }
            }
        });
        status_row.append(&retry);
        center.append(&status_row);

        let quick_label = label_with("Quick Save", &["section-title"]);
        quick_label.set_xalign(0.5);
        quick_label.set_margin_top(24);
        center.append(&quick_label);
        let quick_row = widgets::hbox(0);
        quick_row.add_css_class("linked");
        quick_row.set_halign(gtk::Align::Center);
        let mut quick_save: Vec<(QuickSave, gtk::ToggleButton)> = Vec::new();
        for (mode, text) in [
            (QuickSave::Off, "Off"),
            (QuickSave::Favorites, "Favorites"),
            (QuickSave::On, "On"),
        ] {
            let button = gtk::ToggleButton::with_label(text);
            button.set_size_request(96, -1);
            if let Some((_, first)) = quick_save.first() {
                button.set_group(Some(first));
            }
            button.connect_toggled({
                let app = app.clone();
                move |button| {
                    if !button.is_active() {
                        return;
                    }
                    let Some(app) = app.upgrade() else {
                        return;
                    };
                    if app.settings.borrow().quick_save == mode {
                        return;
                    }
                    app.update_settings(|settings| settings.quick_save = mode);
                    app.settings_page.refresh(&app);
                    match mode {
                        QuickSave::On => widgets::message(
                            app.window.upcast_ref(),
                            "Quick Save",
                            "File requests are now accepted automatically. Be aware that everyone on the local network can send you files.",
                        ),
                        QuickSave::Favorites => widgets::message(
                            app.window.upcast_ref(),
                            "Quick Save for \"Favorites\"",
                            "File requests are now accepted automatically from devices in your favorites list.",
                        ),
                        QuickSave::Off => {}
                    }
                }
            });
            quick_row.append(&button);
            quick_save.push((mode, button));
        }
        center.append(&quick_row);

        let link = widgets::text_button("insert-link-symbolic", "Receive via link");
        link.set_halign(gtk::Align::Center);
        link.set_margin_top(18);
        link.set_tooltip_text(Some("Let browsers upload files to this device"));
        link.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    if app.web.borrow().is_on() {
                        app.show_page(Page::Web);
                    } else {
                        app.start_web_receive();
                    }
                }
            }
        });
        center.append(&link);

        root.append(&center);
        Self {
            root,
            alias,
            addresses,
            status,
            retry,
            quick_save,
        }
    }

    pub fn refresh(&self, app: &App) {
        let settings = app.settings.borrow();
        self.alias.set_text(&settings.alias);
        for (mode, button) in &self.quick_save {
            if *mode == settings.quick_save && !button.is_active() {
                button.set_active(true);
            }
        }
        drop(settings);

        let server = app.server.borrow().clone();
        let (addresses, status, retry) = match server {
            ServerState::Running {
                port,
                https,
                addresses,
            } => {
                let mut ips: Vec<String> = addresses
                    .iter()
                    .filter(|address| address.is_ipv4())
                    .map(|address| address.ip().to_string())
                    .collect();
                if ips.is_empty() {
                    ips = addresses
                        .iter()
                        .map(|address| address.ip().to_string())
                        .collect();
                }
                // Only the first network's: "Manual sending → Hashtag" on
                // another device resolves it in that network.
                let mut text = String::new();
                if let Some(hashtag) = ips.first().and_then(|ip| crate::util::hashtag(ip)) {
                    text.push_str(&hashtag);
                    text.push('\n');
                }
                text.push_str(&match ips.is_empty() {
                    true => "No network".to_string(),
                    false => ips.join("\n"),
                });
                let protocol = if https {
                    "HTTPS"
                } else {
                    "HTTP, encryption off"
                };
                (text, format!("Port {port} · {protocol}"), false)
            }
            ServerState::Starting => (String::new(), "Starting server…".to_string(), false),
            ServerState::Failed(error) => (String::new(), format!("Server error: {error}"), true),
            ServerState::Stopped if app.offline => (
                "192.168.1.42".to_string(),
                "Port 53317 · HTTPS".to_string(),
                false,
            ),
            ServerState::Stopped => (
                String::new(),
                "Server stopped. You cannot receive files.".to_string(),
                true,
            ),
        };
        self.addresses.set_text(&addresses);
        self.addresses.set_visible(!addresses.is_empty());
        self.status.set_text(&status);
        self.retry.set_visible(retry);
        if retry {
            self.status.add_css_class("error-text");
        } else {
            self.status.remove_css_class("error-text");
        }
    }
}
