//! About LocalSend.

use super::App;
use super::widgets::{self, label_with};
use gtk::prelude::*;
use std::rc::Weak;

pub struct AboutPage {
    pub root: gtk::Box,
}

impl AboutPage {
    pub fn new(app: &Weak<App>) -> Self {
        let root = widgets::vbox(8);
        root.add_css_class("page");
        let (header, back, _) = widgets::page_header("About LocalSend");
        back.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.go_back();
                }
            }
        });
        root.append(&header);

        let center = widgets::vbox(10);
        center.set_halign(gtk::Align::Center);
        center.set_valign(gtk::Align::Center);
        center.set_vexpand(true);
        center.set_size_request(460, -1);
        let logo = gtk::Image::from_paintable(Some(&super::logo_texture()));
        logo.set_pixel_size(128);
        center.append(&logo);
        let name = label_with("LocalSend", &["title-1"]);
        name.set_xalign(0.5);
        center.append(&name);
        let version = label_with(
            &format!("Version {}", env!("CARGO_PKG_VERSION")),
            &["dim-label"],
        );
        version.set_xalign(0.5);
        center.append(&version);
        for paragraph in [
            "LocalSend is a free, open-source app that allows you to securely share files and messages with nearby devices over your local network without needing an internet connection.",
            "This app is available on Android, iOS, macOS, Windows and Linux. You can find all download options on the official homepage.",
        ] {
            let text = widgets::label(paragraph);
            text.set_xalign(0.5);
            text.set_justify(gtk::Justification::Center);
            center.append(&text);
        }
        let links = widgets::hbox(8);
        links.set_halign(gtk::Align::Center);
        links.set_margin_top(12);
        for (icon, text, uri) in [
            ("web-browser-symbolic", "Homepage", "https://localsend.org"),
            (
                "text-x-script-symbolic",
                "Source code",
                "https://github.com/localsend/localsend",
            ),
            (
                "text-x-generic-symbolic",
                "License (Apache-2.0)",
                "https://github.com/localsend/localsend/blob/main/LICENSE",
            ),
        ] {
            let button = widgets::text_button(icon, text);
            button.connect_clicked({
                let app = app.clone();
                move |_| {
                    if let Some(app) = app.upgrade() {
                        app.open_uri(uri);
                    }
                }
            });
            links.append(&button);
        }
        center.append(&links);
        root.append(&center);
        Self { root }
    }
}
