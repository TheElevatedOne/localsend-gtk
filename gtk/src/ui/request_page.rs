//! An incoming request (Accept / Decline), or a received message.

use super::App;
use super::widgets::{self, label, label_with};
use crate::util;
use gtk::prelude::*;
use std::rc::Weak;

pub struct RequestPage {
    pub root: gtk::Box,
    icon: gtk::Image,
    alias: gtk::Label,
    badges: gtk::Box,
    subtitle: gtk::Label,
    message: gtk::Label,
    message_box: gtk::Box,
    open_link: gtk::Button,
    files: gtk::ListBox,
    files_scroll: gtk::ScrolledWindow,
    decline: gtk::Button,
    accept: gtk::Button,
    close: gtk::Button,
    copy: gtk::Button,
}

impl RequestPage {
    pub fn new(app: &Weak<App>) -> Self {
        let root = widgets::vbox(10);
        root.add_css_class("page");

        let head = widgets::vbox(8);
        head.set_halign(gtk::Align::Center);
        head.set_margin_top(12);
        let icon = gtk::Image::from_icon_name("computer-symbolic");
        icon.set_pixel_size(64);
        head.append(&icon);
        let alias = label_with("", &["alias"]);
        alias.set_xalign(0.5);
        alias.set_justify(gtk::Justification::Center);
        head.append(&alias);
        let badges = widgets::hbox(6);
        badges.set_halign(gtk::Align::Center);
        head.append(&badges);
        let subtitle = label_with("", &["title-3"]);
        subtitle.set_xalign(0.5);
        subtitle.set_margin_top(12);
        head.append(&subtitle);
        root.append(&head);

        let message_box = widgets::vbox(8);
        let message = label("");
        message.set_selectable(true);
        message.set_valign(gtk::Align::Start);
        message.add_css_class("message");
        let message_scroll = widgets::scrolled(&message);
        message_box.append(&message_scroll);
        let open_link = widgets::text_button("web-browser-symbolic", "Open link");
        open_link.set_halign(gtk::Align::Center);
        message_box.append(&open_link);
        message_box.set_vexpand(true);
        root.append(&message_box);

        let files = gtk::ListBox::new();
        files.add_css_class("panel");
        files.set_selection_mode(gtk::SelectionMode::None);
        let files_scroll = widgets::scrolled(&files);
        root.append(&files_scroll);

        let buttons = widgets::hbox(8);
        buttons.set_halign(gtk::Align::Center);
        buttons.set_margin_top(6);
        let decline = widgets::text_button("window-close-symbolic", "Decline");
        decline.add_css_class("destructive-action");
        let accept = widgets::text_button("object-select-symbolic", "Accept");
        accept.add_css_class("suggested-action");
        let copy = widgets::text_button("edit-copy-symbolic", "Copy");
        let close = widgets::text_button("window-close-symbolic", "Close");
        for button in [&decline, &accept, &copy, &close] {
            button.set_size_request(140, -1);
            buttons.append(button);
        }
        root.append(&buttons);

        decline.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.answer_pending(false);
                }
            }
        });
        accept.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.answer_pending(true);
                }
            }
        });
        copy.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let text = app
                        .message
                        .borrow()
                        .as_ref()
                        .map(|message| message.text.clone());
                    if let Some(text) = text {
                        app.copy(&text);
                    }
                }
            }
        });
        close.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.message.borrow_mut().take();
                    app.request_page.refresh(&app);
                    app.go_back();
                }
            }
        });
        open_link.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let text = app
                        .message
                        .borrow()
                        .as_ref()
                        .map(|message| message.text.trim().to_string());
                    if let Some(uri) = text.filter(|text| is_link(text)) {
                        app.open_uri(&uri);
                    }
                }
            }
        });

        Self {
            root,
            icon,
            alias,
            badges,
            subtitle,
            message,
            message_box,
            open_link,
            files,
            files_scroll,
            decline,
            accept,
            close,
            copy,
        }
    }

    pub fn refresh(&self, app: &App) {
        widgets::clear(&self.badges);
        widgets::clear_list(&self.files);
        let pending = app.pending.borrow();
        let message = app.message.borrow();
        let (alias, info, host) = match (&*pending, &*message) {
            (Some(pending), _) => (
                pending.alias.clone(),
                Some(pending.info.clone()),
                pending.sender.host.clone(),
            ),
            (None, Some(message)) => (
                message.alias.clone(),
                Some(message.info.clone()),
                message.host.clone(),
            ),
            (None, None) => (String::new(), None, String::new()),
        };
        self.alias.set_text(&alias);
        self.icon.set_icon_name(Some(widgets::device_icon(
            info.as_ref().and_then(|info| info.device_type.as_ref()),
        )));
        if let Some(tag) = util::hashtag(&host) {
            self.badges.append(&label_with(&tag, &["badge"]));
        } else if !host.is_empty() {
            self.badges.append(&label_with(&host, &["badge"]));
        }
        if let Some(model) = info.as_ref().and_then(|info| info.device_model.as_ref()) {
            self.badges
                .append(&label_with(&util::single_line(model), &["badge"]));
        }

        let is_message = pending.is_none() && message.is_some();
        self.message_box.set_visible(is_message);
        self.files_scroll.set_visible(pending.is_some());
        self.decline.set_visible(pending.is_some());
        self.accept.set_visible(pending.is_some());
        self.copy.set_visible(is_message);
        self.close
            .set_visible(is_message || (pending.is_none() && message.is_none()));

        if let Some(message) = &*message
            && is_message
        {
            let link = is_link(message.text.trim());
            self.subtitle.set_text(if link {
                "sent you a link:"
            } else {
                "sent you a message:"
            });
            // A label lays out its whole text at once: megabytes of it would
            // freeze the window. "Copy" still copies everything.
            const SHOWN_CHARS: usize = 20_000;
            match message.text.char_indices().nth(SHOWN_CHARS) {
                Some((end, _)) => self
                    .message
                    .set_text(&format!("{}…", &message.text[..end])),
                None => self.message.set_text(&message.text),
            }
            self.open_link.set_visible(link);
        }
        if let Some(pending) = &*pending {
            let count = pending.files.len();
            let total: u64 = pending.files.iter().map(|file| file.size).sum();
            self.subtitle.set_text(&match count {
                1 => format!("wants to send you a file ({})", util::format_bytes(total)),
                n => format!(
                    "wants to send you {n} files ({})",
                    util::format_bytes(total)
                ),
            });
            for file in &pending.files {
                let row = widgets::hbox(8);
                row.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
                let name = label(&util::single_line(&file.file_name));
                name.set_hexpand(true);
                name.set_wrap(false);
                name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                row.append(&name);
                row.append(&label_with(&util::format_bytes(file.size), &["dim-label"]));
                self.files.append(&row);
            }
        }
        if pending.is_none() && message.is_none() {
            self.subtitle.set_text("No request.");
        }
    }
}

fn is_link(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}
