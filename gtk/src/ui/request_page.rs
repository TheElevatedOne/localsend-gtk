//! An incoming request (Accept / Decline) with its options (which files,
//! under which names, where to), or a received message.

use super::widgets::{self, label, label_with};
use super::{App, Page};
use crate::i18n::{tr, tr_args, tr_plural};
use crate::util;
use gtk::gio;
use gtk::prelude::*;
use std::rc::{Rc, Weak};

pub struct RequestPage {
    pub root: gtk::Box,
    pub options: gtk::Box,
    app: Weak<App>,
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
    options_button: gtk::Button,
    verify: gtk::Button,
    close: gtk::Button,
    copy: gtk::Button,
    destination: gtk::Label,
    option_files: gtk::ListBox,
}

fn on_click(button: &gtk::Button, app: &Weak<App>, run: impl Fn(&Rc<App>) + 'static) {
    button.connect_clicked({
        let app = app.clone();
        move |_| {
            if let Some(app) = app.upgrade() {
                run(&app);
            }
        }
    });
}

/// Why a file name cannot be used, if it cannot.
fn name_error(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return Some(tr("sanitization.empty"));
    }
    let invalid = name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    });
    (invalid || name == "." || name == "..").then(|| tr("sanitization.invalid"))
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
        let open_link = widgets::text_button("web-browser-symbolic", &tr("general.open"));
        open_link.set_halign(gtk::Align::Center);
        message_box.append(&open_link);
        message_box.set_vexpand(true);
        root.append(&message_box);

        let files = gtk::ListBox::new();
        files.add_css_class("panel");
        files.set_selection_mode(gtk::SelectionMode::None);
        let files_scroll = widgets::scrolled(&files);
        root.append(&files_scroll);

        let extra = widgets::hbox(8);
        extra.set_halign(gtk::Align::Center);
        let options_button =
            widgets::text_button("emblem-system-symbolic", &tr("receiveOptionsPage.title"));
        let verify = widgets::text_button("security-high-symbolic", &tr("verifyPage.title"));
        extra.append(&options_button);
        extra.append(&verify);
        root.append(&extra);

        let buttons = widgets::hbox(8);
        buttons.set_halign(gtk::Align::Center);
        buttons.set_margin_top(6);
        let decline = widgets::text_button("window-close-symbolic", &tr("general.decline"));
        decline.add_css_class("destructive-action");
        let accept = widgets::text_button("object-select-symbolic", &tr("general.accept"));
        accept.add_css_class("suggested-action");
        let copy = widgets::text_button("edit-copy-symbolic", &tr("general.copy"));
        let close = widgets::text_button("window-close-symbolic", &tr("general.close"));
        for button in [&decline, &accept, &copy, &close] {
            button.set_size_request(140, -1);
            buttons.append(button);
        }
        root.append(&buttons);

        on_click(&decline, app, |app| app.answer_pending(false));
        on_click(&accept, app, |app| app.answer_pending(true));
        on_click(&options_button, app, |app| {
            app.ui().request_page.refresh_options(app);
            app.show_page(Page::Options);
        });
        on_click(&verify, app, |app| {
            let fingerprint = app
                .pending
                .borrow()
                .as_ref()
                .map(|pending| pending.sender.fingerprint.clone());
            if let Some(fingerprint) = fingerprint.filter(|fingerprint| !fingerprint.is_empty()) {
                app.show_verify(&fingerprint);
            }
        });
        on_click(&copy, app, |app| {
            let text = app
                .message
                .borrow()
                .as_ref()
                .map(|message| message.text.clone());
            if let Some(text) = text {
                app.copy(&text);
            }
        });
        on_click(&close, app, |app| {
            app.message.borrow_mut().take();
            app.ui().request_page.refresh(app);
            app.go_back();
        });
        on_click(&open_link, app, |app| {
            let text = app
                .message
                .borrow()
                .as_ref()
                .map(|message| message.text.trim().to_string());
            if let Some(uri) = text.filter(|text| is_link(text)) {
                app.open_uri(&uri);
            }
        });

        // ----- Options -------------------------------------------------------
        let options = widgets::vbox(8);
        options.add_css_class("page");
        let (header, back, _) = widgets::page_header(&tr("receiveOptionsPage.title"));
        on_click(&back, app, |app| {
            app.ui().request_page.refresh(app);
            app.show_page(Page::Request);
        });
        options.append(&header);
        let content = widgets::vbox(6);
        options.append(&widgets::scrolled(&content));

        let destination_row = widgets::hbox(8);
        let destination_title =
            label_with(&tr("receiveOptionsPage.destination"), &["section-title"]);
        destination_title.set_hexpand(true);
        destination_row.append(&destination_title);
        let choose = widgets::icon_button("folder-open-symbolic", &tr("general.edit"));
        on_click(&choose, app, |app| {
            let Some(current) = app
                .pending
                .borrow()
                .as_ref()
                .map(|pending| pending.destination_dir(app))
            else {
                return;
            };
            let dialog = gtk::FileDialog::builder()
                .title(tr("receiveOptionsPage.destination"))
                .modal(true)
                .build();
            dialog.set_initial_folder(Some(&gio::File::for_path(current)));
            let weak = app.weak();
            dialog.select_folder(Some(&app.window), gio::Cancellable::NONE, move |result| {
                if let (Some(app), Ok(folder)) = (weak.upgrade(), result)
                    && let Some(path) = folder.path()
                {
                    if let Some(pending) = app.pending.borrow_mut().as_mut() {
                        pending.destination = Some(path);
                    }
                    app.ui().request_page.refresh_options(&app);
                }
            });
        });
        destination_row.append(&choose);
        content.append(&destination_row);
        let destination = label_with("", &["dim-label"]);
        destination.set_selectable(true);
        content.append(&destination);

        let files_row = widgets::hbox(8);
        files_row.set_margin_top(12);
        let files_title = label_with(&tr("general.files"), &["section-title"]);
        files_title.set_hexpand(true);
        files_row.append(&files_title);
        let reset = widgets::icon_button("edit-undo-symbolic", &tr("general.reset"));
        on_click(&reset, app, |app| {
            if let Some(pending) = app.pending.borrow_mut().as_mut() {
                pending.reset_names();
            }
            app.ui().request_page.refresh_options(app);
        });
        files_row.append(&reset);
        let quick = widgets::icon_button("view-more-symbolic", &tr("dialogs.quickActions.title"));
        on_click(&quick, app, quick_actions);
        files_row.append(&quick);
        content.append(&files_row);
        let option_files = gtk::ListBox::new();
        option_files.add_css_class("panel");
        option_files.set_selection_mode(gtk::SelectionMode::None);
        content.append(&option_files);

        Self {
            root,
            options,
            app: app.clone(),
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
            options_button,
            verify,
            close,
            copy,
            destination,
            option_files,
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
        self.options_button.set_visible(pending.is_some());
        self.verify.set_visible(
            pending
                .as_ref()
                .is_some_and(|pending| !pending.sender.fingerprint.is_empty()),
        );
        self.copy.set_visible(is_message);
        self.close
            .set_visible(is_message || (pending.is_none() && message.is_none()));

        if let Some(message) = &*message
            && is_message
        {
            let link = is_link(message.text.trim());
            self.subtitle.set_text(&if link {
                tr("receivePage.subTitleLink")
            } else {
                tr("receivePage.subTitleMessage")
            });
            // A label lays out its whole text at once: megabytes of it would
            // freeze the window. "Copy" still copies everything.
            const SHOWN_CHARS: usize = 20_000;
            match message.text.char_indices().nth(SHOWN_CHARS) {
                Some((end, _)) => self.message.set_text(&format!("{}…", &message.text[..end])),
                None => self.message.set_text(&message.text),
            }
            self.open_link.set_visible(link);
        }
        if let Some(pending) = &*pending {
            let chosen: Vec<_> = pending
                .files
                .iter()
                .filter_map(|file| pending.names.get(&file.id).map(|name| (file, name)))
                .collect();
            let total: u64 = chosen.iter().map(|(file, _)| file.size).sum();
            self.subtitle.set_text(&format!(
                "{} ({})",
                tr_plural("receivePage.subTitle", pending.files.len()),
                util::format_bytes(total)
            ));
            for (file, name) in chosen {
                let row = widgets::hbox(8);
                row.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
                let name = label(&util::single_line(name));
                name.set_hexpand(true);
                name.set_wrap(false);
                name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                row.append(&name);
                row.append(&label_with(&util::format_bytes(file.size), &["dim-label"]));
                self.files.append(&row);
            }
            // Enter accepts.
            self.accept.grab_focus();
        }
        if pending.is_none() && message.is_none() {
            self.subtitle.set_text(&tr("gtk.request.none"));
        }
    }

    /// The options page: the destination and one row per offered file.
    pub fn refresh_options(&self, app: &App) {
        widgets::clear_list(&self.option_files);
        let pending = app.pending.borrow();
        let Some(pending) = &*pending else {
            self.destination.set_text("");
            return;
        };
        self.destination
            .set_text(&pending.destination_dir(app).display().to_string());
        for file in &pending.files {
            let chosen = pending.names.get(&file.id);
            let row = widgets::hbox(8);
            let check = gtk::CheckButton::new();
            check.set_active(chosen.is_some());
            check.update_property(&[gtk::accessible::Property::Label(&file.file_name)]);
            row.append(&check);
            let text = widgets::vbox(2);
            text.set_hexpand(true);
            let name = label(&util::single_line(chosen.unwrap_or(&file.file_name)));
            name.set_wrap(false);
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            text.append(&name);
            let (status, class) = match chosen {
                None => (tr("general.skipped"), "dim-label"),
                Some(name) if *name == file.file_name => (tr("general.unchanged"), "dim-label"),
                Some(_) => (tr("general.renamed"), "error-text"),
            };
            text.append(&label_with(
                &format!("{status} · {}", util::format_bytes(file.size)),
                &[class, "caption"],
            ));
            row.append(&text);
            let rename = widgets::icon_button("document-edit-symbolic", &tr("general.edit"));
            rename.add_css_class("flat");
            rename.set_sensitive(chosen.is_some());
            row.append(&rename);
            self.option_files.append(&row);

            let id = file.id.clone();
            check.connect_toggled({
                let app = self.app.clone();
                let id = id.clone();
                let original = file.file_name.clone();
                move |check| {
                    let Some(app) = app.upgrade() else {
                        return;
                    };
                    if let Some(pending) = app.pending.borrow_mut().as_mut() {
                        match check.is_active() {
                            true => pending.names.insert(id.clone(), original.clone()),
                            false => pending.names.remove(&id),
                        };
                    }
                    app.ui().request_page.refresh_options(&app);
                }
            });
            on_click(&rename, &self.app, {
                let original = file.file_name.clone();
                move |app| rename_file(app, &id, &original)
            });
        }
    }
}

/// Asks for the name a file is saved under.
fn rename_file(app: &Rc<App>, id: &str, original: &str) {
    let current = app
        .pending
        .borrow()
        .as_ref()
        .and_then(|pending| pending.names.get(id).cloned());
    let Some(current) = current else {
        return;
    };
    let (window, content) =
        widgets::dialog(app.window.upcast_ref(), &tr("dialogs.fileNameInput.title"));
    content.append(&label_with(
        &tr_args(
            "dialogs.fileNameInput.original",
            &[("original", util::base_name(original))],
        ),
        &["dim-label"],
    ));
    let entry = gtk::Entry::new();
    entry.set_text(util::base_name(&current));
    entry.set_activates_default(true);
    content.append(&entry);
    let error = label_with("", &["error-text", "caption"]);
    content.append(&error);
    let cancel = gtk::Button::with_label(&tr("general.cancel"));
    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    let confirm = gtk::Button::with_label(&tr("general.confirm"));
    confirm.add_css_class("suggested-action");
    let submit = {
        let app = app.weak();
        let window = window.downgrade();
        let entry = entry.clone();
        let id = id.to_string();
        let original = original.to_string();
        move || {
            let mut name = entry.text().trim().to_string();
            if let Some(reason) = name_error(&name) {
                error.set_text(&reason);
                return;
            }
            // Leaving the extension out keeps the original one.
            let original_base = util::base_name(&original);
            if !name.contains('.')
                && let Some(at) = original_base.rfind('.').filter(|at| *at > 0)
            {
                name.push_str(&original_base[at..]);
            }
            // The folder the sender put the file in stays.
            let folder = &original[..original.len() - original_base.len()];
            if let Some(app) = app.upgrade() {
                if let Some(pending) = app.pending.borrow_mut().as_mut()
                    && let Some(slot) = pending.names.get_mut(&id)
                {
                    *slot = format!("{folder}{name}");
                }
                app.ui().request_page.refresh_options(&app);
            }
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    };
    confirm.connect_clicked({
        let submit = submit.clone();
        move |_| submit()
    });
    entry.connect_activate(move |_| submit());
    widgets::dialog_buttons(&content, &[&cancel, &confirm]);
    window.present();
    entry.grab_focus();
}

/// "Quick Actions": names all chosen files by a counter or at random.
fn quick_actions(app: &Rc<App>) {
    let (window, content) =
        widgets::dialog(app.window.upcast_ref(), &tr("dialogs.quickActions.title"));
    let modes = widgets::hbox(0);
    modes.add_css_class("linked");
    let counter = gtk::ToggleButton::with_label(&tr("dialogs.quickActions.counter"));
    let random = gtk::ToggleButton::with_label(&tr("dialogs.quickActions.random"));
    random.set_group(Some(&counter));
    counter.set_active(true);
    modes.append(&counter);
    modes.append(&random);
    content.append(&modes);

    let counter_box = widgets::vbox(8);
    let prefix = gtk::Entry::new();
    prefix.set_placeholder_text(Some(&tr("dialogs.quickActions.prefix")));
    prefix.update_property(&[gtk::accessible::Property::Label(&tr(
        "dialogs.quickActions.prefix",
    ))]);
    counter_box.append(&prefix);
    let pad = gtk::CheckButton::with_label(&tr("dialogs.quickActions.padZero"));
    counter_box.append(&pad);
    let sort = gtk::CheckButton::with_label(&tr("dialogs.quickActions.sortBeforeCount"));
    counter_box.append(&sort);
    content.append(&counter_box);
    let example = label_with("", &["dim-label"]);
    content.append(&example);
    let sample = uuid::Uuid::new_v4().to_string();
    let update = {
        let (counter, counter_box, prefix, pad, example) = (
            counter.clone(),
            counter_box.clone(),
            prefix.clone(),
            pad.clone(),
            example.clone(),
        );
        move || {
            counter_box.set_visible(counter.is_active());
            let name = match (counter.is_active(), pad.is_active()) {
                (true, true) => format!("{}04.jpg", prefix.text()),
                (true, false) => format!("{}4.jpg", prefix.text()),
                (false, _) => format!("{sample}.jpg"),
            };
            example.set_text(&format!("{}: {name}", tr("general.example")));
        }
    };
    update();
    counter.connect_toggled({
        let update = update.clone();
        move |_| update()
    });
    pad.connect_toggled({
        let update = update.clone();
        move |_| update()
    });
    prefix.connect_changed(move |_| update());

    let cancel = gtk::Button::with_label(&tr("general.cancel"));
    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    let confirm = gtk::Button::with_label(&tr("general.confirm"));
    confirm.add_css_class("suggested-action");
    confirm.connect_clicked({
        let app = app.weak();
        let window = window.downgrade();
        move |_| {
            let prefix = prefix.text().to_string();
            if counter.is_active() && !prefix.is_empty() && name_error(&prefix).is_some() {
                example.set_text(&tr("sanitization.invalid"));
                return;
            }
            if let Some(app) = app.upgrade() {
                if let Some(pending) = app.pending.borrow_mut().as_mut() {
                    match counter.is_active() {
                        true => pending.name_by_counter(&prefix, pad.is_active(), sort.is_active()),
                        false => pending.name_at_random(),
                    }
                }
                app.ui().request_page.refresh_options(&app);
            }
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    widgets::dialog_buttons(&content, &[&cancel, &confirm]);
    window.present();
}

fn is_link(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}
