//! The Settings tab: a list of categories, each on a page of its own, and
//! the network interfaces page.

use super::widgets::{self, label, label_with, row, section, switch_row};
use super::{App, Page, ServerState};
use crate::autostart;
use crate::config::{DeviceKind, QuickSave, Settings};
use crate::i18n::{self, tr, tr_args};
use crate::util;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use localsend::multicast::{DEFAULT_MULTICAST_GROUP, DEFAULT_PORT};
use std::cell::RefCell;
use std::net::IpAddr;
use std::rc::Weak;

/// The whitelist or the blacklist of the network interfaces page.
struct PatternList {
    check: gtk::CheckButton,
    rows: gtk::Box,
    add: gtk::Button,
    entries: RefCell<Vec<gtk::Entry>>,
    field: fn(&mut Settings) -> &mut Vec<String>,
}

pub struct SettingsPage {
    pub root: gtk::Box,
    pub general: gtk::Box,
    pub receive: gtk::Box,
    pub send: gtk::Box,
    pub network: gtk::Box,
    pub other: gtk::Box,
    pub interfaces: gtk::Box,

    advanced: gtk::Switch,
    /// Shown only with the advanced settings.
    advanced_rows: Vec<gtk::Widget>,
    restart_notices: Vec<gtk::Box>,
    server_summary: gtk::Label,
    receive_summary: gtk::Label,

    language: gtk::DropDown,
    window_size: gtk::Switch,
    tray_icon: gtk::Switch,
    minimize: gtk::Switch,
    autostart: gtk::Switch,
    hidden: gtk::Switch,
    quick_save: gtk::DropDown,
    pin: gtk::Switch,
    pin_label: gtk::Label,
    destination: gtk::Label,
    history: gtk::Switch,
    auto_finish: gtk::Switch,
    verify: gtk::Switch,
    link_auto_accept: gtk::Switch,
    receive_link_auto_accept: gtk::Switch,
    checksums: gtk::Switch,
    server_status: gtk::Label,
    server_start: gtk::Button,
    server_stop: gtk::Button,
    alias: gtk::Entry,
    device_type: gtk::DropDown,
    device_model: gtk::Entry,
    port: gtk::SpinButton,
    port_warning: gtk::Label,
    filter: gtk::Label,
    timeout: gtk::SpinButton,
    https: gtk::Switch,
    multicast: gtk::Entry,
    multicast_warning: gtk::Label,

    preview: gtk::Box,
    whitelist: PatternList,
    blacklist: PatternList,
}

/// Runs `commit` with the entry's text on Enter and when the focus leaves it.
fn on_commit(entry: &gtk::Entry, commit: impl Fn(String) + 'static) {
    let commit = std::rc::Rc::new(commit);
    entry.connect_activate({
        let commit = commit.clone();
        move |entry| commit(entry.text().to_string())
    });
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave({
        let entry = entry.downgrade();
        move |_| {
            if let Some(entry) = entry.upgrade() {
                commit(entry.text().to_string());
            }
        }
    });
    entry.add_controller(focus);
}

fn on_switch(switch: &gtk::Switch, app: &Weak<App>, apply: impl Fn(&App, bool) + 'static) {
    switch.connect_active_notify({
        let app = app.clone();
        move |switch| {
            if let Some(app) = app.upgrade() {
                apply(&app, switch.is_active());
            }
        }
    });
}

fn on_click(button: &gtk::Button, app: &Weak<App>, run: impl Fn(&std::rc::Rc<App>) + 'static) {
    button.connect_clicked({
        let app = app.clone();
        move |_| {
            if let Some(app) = app.upgrade() {
                run(&app);
            }
        }
    });
}

/// Updates one setting when it changed.
fn set<T: PartialEq>(app: &App, value: T, field: impl Fn(&mut Settings) -> &mut T) {
    if *field(&mut app.settings.borrow_mut()) == value {
        return;
    }
    app.update_settings(|settings| *field(settings) = value);
    let ui = app.ui();
    ui.settings_page.refresh(app);
    ui.receive_page.refresh(app);
}

/// A restart notice like the one of the upstream app's network section.
fn restart_notice(app: &Weak<App>) -> gtk::Box {
    let notice = widgets::hbox(8);
    notice.add_css_class("notice");
    let text = label(&tr("settingsTab.network.needRestart"));
    text.set_hexpand(true);
    notice.append(&text);
    let restart = gtk::Button::with_label(&tr("general.restart"));
    on_click(&restart, app, |app| app.start_network());
    notice.append(&restart);
    notice
}

/// The non-loopback network interfaces with their addresses.
fn interfaces() -> Vec<(String, Vec<IpAddr>)> {
    let mut result: Vec<(String, Vec<IpAddr>)> = Vec::new();
    for interface in if_addrs::get_if_addrs().unwrap_or_default() {
        if interface.is_loopback() {
            continue;
        }
        match result.iter_mut().find(|(name, _)| *name == interface.name) {
            Some((_, addresses)) => addresses.push(interface.ip()),
            None => result.push((interface.name.clone(), vec![interface.ip()])),
        }
    }
    result
}

impl PatternList {
    fn new(
        app: &Weak<App>,
        title: &str,
        field: fn(&mut Settings) -> &mut Vec<String>,
    ) -> (gtk::Box, Self) {
        let outer = widgets::vbox(6);
        let check = gtk::CheckButton::with_label(title);
        check.add_css_class("section-title");
        outer.append(&check);
        let rows = widgets::vbox(6);
        outer.append(&rows);
        let add = widgets::text_button("list-add-symbolic", &tr("general.add"));
        add.set_halign(gtk::Align::Start);
        outer.append(&add);

        check.connect_toggled({
            let app = app.clone();
            move |check| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let enabled = !field(&mut app.settings.borrow_mut()).is_empty();
                if check.is_active() == enabled {
                    return;
                }
                let list = match check.is_active() {
                    true => vec![String::new()],
                    false => Vec::new(),
                };
                set(&app, list, field);
            }
        });
        on_click(&add, app, move |app| {
            let mut list = field(&mut app.settings.borrow_mut()).clone();
            list.push(String::new());
            set(app, list, field);
        });
        (
            outer,
            Self {
                check,
                rows,
                add,
                entries: RefCell::new(Vec::new()),
                field,
            },
        )
    }

    fn refresh(&self, app: &App) {
        let field = self.field;
        let list = field(&mut app.settings.borrow_mut()).clone();
        if self.check.is_active() == list.is_empty() {
            self.check.set_active(!list.is_empty());
        }
        self.add.set_visible(!list.is_empty());
        if self.entries.borrow().len() == list.len() {
            for (entry, pattern) in self.entries.borrow().iter().zip(&list) {
                if !entry.has_focus() && entry.text() != pattern.as_str() {
                    entry.set_text(pattern);
                }
            }
            return;
        }
        widgets::clear(&self.rows);
        let mut entries = Vec::new();
        for (index, pattern) in list.iter().enumerate() {
            let line = widgets::hbox(6);
            let entry = gtk::Entry::new();
            entry.set_text(pattern);
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some(&format!("{}: 192.168.1.*", tr("general.example"))));
            on_commit(&entry, {
                let app = app.weak();
                move |text| {
                    let Some(app) = app.upgrade() else {
                        return;
                    };
                    let mut list = field(&mut app.settings.borrow_mut()).clone();
                    if let Some(slot) = list.get_mut(index) {
                        *slot = text.trim().to_string();
                        set(&app, list, field);
                    }
                }
            });
            line.append(&entry);
            let delete = widgets::icon_button("user-trash-symbolic", &tr("general.delete"));
            on_click(&delete, &app.weak(), move |app| {
                let mut list = field(&mut app.settings.borrow_mut()).clone();
                if index < list.len() {
                    list.remove(index);
                    // The rows are rebuilt outside this button's own handler.
                    let weak = app.weak();
                    glib::idle_add_local_once(move || {
                        if let Some(app) = weak.upgrade() {
                            set(&app, list, field);
                        }
                    });
                }
            });
            line.append(&delete);
            self.rows.append(&line);
            entries.push(entry);
        }
        *self.entries.borrow_mut() = entries;
    }
}

impl SettingsPage {
    pub fn new(app: &Weak<App>, settings: &Settings) -> Self {
        let mut advanced_rows: Vec<gtk::Widget> = Vec::new();
        let mut restart_notices = Vec::new();

        // ----- the categories ----------------------------------------------
        let content = widgets::vbox(6);
        content.add_css_class("page");
        content.append(&label_with(&tr("settingsTab.title"), &["title-3"]));
        let notice = restart_notice(app);
        content.append(&notice);
        restart_notices.push(notice);
        let categories = widgets::vbox(0);
        categories.add_css_class("panel");
        let category = |icon: &str, title: &str, page: Page| {
            let (button, value) = widgets::nav_row(icon, title);
            on_click(&button, app, move |app| app.show_page(page));
            categories.append(&button);
            (button, value)
        };
        category(
            "preferences-system-symbolic",
            &tr("settingsTab.general.title"),
            Page::SettingsGeneral,
        );
        let (_, receive_summary) = category(
            "folder-download-symbolic",
            &tr("settingsTab.receive.title"),
            Page::SettingsReceive,
        );
        let (send_category, _) = category(
            "document-send-symbolic",
            &tr("settingsTab.send.title"),
            Page::SettingsSend,
        );
        advanced_rows.push(send_category.upcast());
        let (_, server_summary) = category(
            "network-wired-symbolic",
            &tr("settingsTab.network.title"),
            Page::SettingsNetwork,
        );
        category(
            "help-about-symbolic",
            &tr("settingsTab.other.title"),
            Page::SettingsOther,
        );
        content.append(&categories);
        let options = widgets::vbox(0);
        options.add_css_class("panel");
        options.set_margin_top(12);
        let (advanced_row, advanced) =
            switch_row(&tr("settingsTab.advancedSettings"), None, settings.advanced);
        options.append(&advanced_row);
        content.append(&options);
        on_switch(&advanced, app, |app, active| {
            set(app, active, |s| &mut s.advanced)
        });
        let root = widgets::vbox(0);
        root.append(&widgets::scrolled(&content));

        // ----- General -----------------------------------------------------
        let (general, _, content) = widgets::sub_page(app, &tr("settingsTab.general.title"));
        let (outer, panel) = section(&tr("settingsTab.general.title"));
        content.append(&outer);

        let mut names = vec![tr("settingsTab.general.languageOptions.system")];
        names.extend(i18n::LOCALES.iter().map(|(_, name)| name.to_string()));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let language = gtk::DropDown::from_strings(&names);
        panel.append(&row(&tr("settingsTab.general.language"), None, &language));
        language.connect_selected_notify({
            let app = app.clone();
            move |dropdown| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let code = (dropdown.selected() as usize)
                    .checked_sub(1)
                    .and_then(|index| i18n::LOCALES.get(index))
                    .map(|(code, _)| code.to_string());
                if app.settings.borrow().locale == code {
                    return;
                }
                app.update_settings(|settings| settings.locale = code);
                // The pages are replaced, this dropdown included: not from
                // within its own signal.
                let weak = app.weak();
                glib::idle_add_local_once(move || {
                    if let Some(app) = weak.upgrade() {
                        app.rebuild_pages();
                    }
                });
            }
        });

        let (window_row, window_size) = switch_row(
            &tr("settingsTab.general.saveWindowPlacement"),
            None,
            settings.save_window_size,
        );
        panel.append(&window_row);
        advanced_rows.push(window_row.upcast());
        on_switch(&window_size, app, |app, active| {
            set(app, active, |s| &mut s.save_window_size)
        });

        let (tray_row, tray_icon) = switch_row(
            &tr("gtk.settings.showTrayIcon"),
            None,
            settings.show_tray_icon,
        );
        panel.append(&tray_row);
        let (minimize_row, minimize) = switch_row(
            &tr("settingsTab.general.minimizeToTray"),
            None,
            settings.minimize_to_tray,
        );
        panel.append(&minimize_row);
        let autostart_state = autostart::state();
        let (autostart_row, autostart) = switch_row(
            &tr("settingsTab.general.launchAtStartup"),
            None,
            autostart_state.is_some(),
        );
        panel.append(&autostart_row);
        let (hidden_row, hidden) = switch_row(
            &tr("settingsTab.general.launchMinimized"),
            None,
            autostart_state == Some(true),
        );
        panel.append(&hidden_row);

        on_switch(&tray_icon, app, |app, active| {
            set(app, active, |s| &mut s.show_tray_icon);
            app.update_tray();
        });
        on_switch(&minimize, app, |app, active| {
            set(app, active, |s| &mut s.minimize_to_tray)
        });
        let autostart_failed = |app: &App, err: anyhow::Error| {
            app.toast(&format!(
                "{}: {err:#}",
                tr("settingsTab.general.launchAtStartup")
            ));
        };
        on_switch(&autostart, app, move |app, active| {
            if (autostart::state().is_some()) == active {
                return;
            }
            let ui = app.ui();
            let hidden = ui.settings_page.hidden.is_active();
            let result = if active {
                autostart::enable(hidden)
            } else {
                autostart::disable()
            };
            if let Err(err) = result {
                autostart_failed(app, err);
            }
            ui.settings_page.refresh(app);
        });
        on_switch(&hidden, app, move |app, active| {
            if autostart::state().is_some_and(|hidden| hidden != active)
                && let Err(err) = autostart::enable(active)
            {
                autostart_failed(app, err);
            }
        });

        // ----- Receive -----------------------------------------------------
        let (receive, _, content) = widgets::sub_page(app, &tr("settingsTab.receive.title"));
        let (outer, panel) = section(&tr("settingsTab.receive.title"));
        content.append(&outer);
        let quick_save = gtk::DropDown::from_strings(&[
            &tr("receiveTab.quickSave.off"),
            &tr("receiveTab.quickSave.favorites"),
            &tr("receiveTab.quickSave.on"),
        ]);
        panel.append(&row(
            &tr("settingsTab.receive.quickSave"),
            None,
            &quick_save,
        ));
        quick_save.connect_selected_notify({
            let app = app.clone();
            move |dropdown| {
                if let Some(app) = app.upgrade() {
                    let mode = match dropdown.selected() {
                        1 => QuickSave::Favorites,
                        2 => QuickSave::On,
                        _ => QuickSave::Off,
                    };
                    app.set_quick_save(mode);
                }
            }
        });

        let pin_box = widgets::hbox(8);
        let pin_label = label_with("", &["dim-label"]);
        pin_label.set_wrap(false);
        pin_box.append(&pin_label);
        let pin = gtk::Switch::new();
        pin.update_property(&[gtk::accessible::Property::Label(&tr(
            "settingsTab.receive.requirePin",
        ))]);
        pin_box.append(&pin);
        panel.append(&row(&tr("settingsTab.receive.requirePin"), None, &pin_box));
        pin.connect_active_notify({
            let app = app.clone();
            move |switch| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let has_pin = app.settings.borrow().pin().is_some();
                if switch.is_active() == has_pin {
                    return;
                }
                if !switch.is_active() {
                    set(&app, String::new(), |s| &mut s.receive_pin);
                    app.apply_receive_settings();
                    return;
                }
                let weak = app.weak();
                let entry = widgets::prompt(
                    app.window.upcast_ref(),
                    &tr("dialogs.pin.title"),
                    None,
                    "",
                    move |pin| {
                        if let Some(app) = weak.upgrade() {
                            set(&app, pin.trim().to_string(), |s| &mut s.receive_pin);
                            app.apply_receive_settings();
                        }
                    },
                );
                // Closing without a PIN leaves the switch off.
                if let Some(window) = entry.root().and_downcast::<gtk::Window>() {
                    let weak = app.weak();
                    window.connect_destroy(move |_| {
                        if let Some(app) = weak.upgrade() {
                            app.ui().settings_page.refresh(&app);
                        }
                    });
                }
            }
        });

        let destination_box = widgets::hbox(6);
        let destination = label_with("", &["dim-label"]);
        destination.set_wrap(false);
        destination.set_ellipsize(gtk::pango::EllipsizeMode::Start);
        destination.set_max_width_chars(36);
        destination_box.append(&destination);
        let choose = widgets::icon_button(
            "folder-open-symbolic",
            &tr("settingsTab.receive.destination"),
        );
        on_click(&choose, app, |app| {
            let dialog = gtk::FileDialog::builder()
                .title(tr("settingsTab.receive.destination"))
                .modal(true)
                .build();
            dialog.set_initial_folder(Some(&gio::File::for_path(
                app.settings.borrow().destination_dir(),
            )));
            let weak = app.weak();
            dialog.select_folder(Some(&app.window), gio::Cancellable::NONE, move |result| {
                if let (Some(app), Ok(folder)) = (weak.upgrade(), result)
                    && let Some(path) = folder.path()
                {
                    set(&app, Some(path), |s| &mut s.destination);
                }
            });
        });
        destination_box.append(&choose);
        let reset = widgets::icon_button("edit-undo-symbolic", &tr("gtk.settings.useDownloads"));
        on_click(&reset, app, |app| set(app, None, |s| &mut s.destination));
        destination_box.append(&reset);
        panel.append(&row(
            &tr("settingsTab.receive.destination"),
            None,
            &destination_box,
        ));

        let (finish_row, auto_finish) = switch_row(
            &tr("settingsTab.receive.autoFinish"),
            None,
            settings.auto_finish,
        );
        panel.append(&finish_row);
        let (history_row, history) = switch_row(
            &tr("settingsTab.receive.saveToHistory"),
            None,
            settings.save_to_history,
        );
        panel.append(&history_row);
        let (verify_row, verify) = switch_row(
            &tr("settingsTab.receive.verifyChecksums"),
            None,
            settings.verify_checksums,
        );
        panel.append(&verify_row);
        advanced_rows.push(verify_row.upcast());
        let (receive_link_row, receive_link_auto_accept) = switch_row(
            &tr("gtk.settings.receiveViaLinkAutoAccept"),
            None,
            settings.receive_via_link_auto_accept,
        );
        panel.append(&receive_link_row);
        advanced_rows.push(receive_link_row.upcast());
        on_switch(&history, app, |app, active| {
            set(app, active, |s| &mut s.save_to_history)
        });
        on_switch(&auto_finish, app, |app, active| {
            set(app, active, |s| &mut s.auto_finish)
        });
        on_switch(&verify, app, |app, active| {
            set(app, active, |s| &mut s.verify_checksums);
            app.apply_receive_settings();
        });
        on_switch(&receive_link_auto_accept, app, |app, active| {
            set(app, active, |s| &mut s.receive_via_link_auto_accept)
        });

        // ----- Send --------------------------------------------------------
        let (send, _, content) = widgets::sub_page(app, &tr("settingsTab.send.title"));
        let (outer, panel) = section(&tr("settingsTab.send.title"));
        content.append(&outer);
        let (link_row, link_auto_accept) = switch_row(
            &tr("settingsTab.send.shareViaLinkAutoAccept"),
            None,
            settings.share_via_link_auto_accept,
        );
        panel.append(&link_row);
        let (checksum_row, checksums) = switch_row(
            &tr("settingsTab.send.createChecksums"),
            None,
            settings.create_checksums,
        );
        panel.append(&checksum_row);
        on_switch(&link_auto_accept, app, |app, active| {
            set(app, active, |s| &mut s.share_via_link_auto_accept)
        });
        on_switch(&checksums, app, |app, active| {
            set(app, active, |s| &mut s.create_checksums)
        });

        // ----- Network -----------------------------------------------------
        let (network, _, content) = widgets::sub_page(app, &tr("settingsTab.network.title"));
        let notice = restart_notice(app);
        content.append(&notice);
        restart_notices.push(notice);
        let (outer, panel) = section(&tr("settingsTab.network.title"));
        content.append(&outer);

        let server_box = widgets::hbox(6);
        let server_status = label_with("", &["dim-label"]);
        server_box.append(&server_status);
        let server_start =
            widgets::icon_button("media-playback-start-symbolic", &tr("general.start"));
        on_click(&server_start, app, |app| app.start_network());
        server_box.append(&server_start);
        let server_stop = widgets::icon_button("media-playback-stop-symbolic", &tr("general.stop"));
        on_click(&server_stop, app, |app| app.stop_network());
        server_box.append(&server_stop);
        panel.append(&row(&tr("settingsTab.network.server"), None, &server_box));

        let alias_box = widgets::hbox(6);
        let alias = gtk::Entry::new();
        alias.update_property(&[gtk::accessible::Property::Label(&tr(
            "settingsTab.network.alias",
        ))]);
        alias.set_width_chars(22);
        alias_box.append(&alias);
        let random = widgets::icon_button(
            "media-playlist-shuffle-symbolic",
            &tr("settingsTab.network.generateRandomAlias"),
        );
        on_click(&random, app, |app| {
            set(app, util::random_alias(), |s| &mut s.alias)
        });
        alias_box.append(&random);
        let system = widgets::icon_button(
            "computer-symbolic",
            &tr("settingsTab.network.useSystemName"),
        );
        on_click(&system, app, |app| {
            set(app, util::host_name(), |s| &mut s.alias)
        });
        alias_box.append(&system);
        panel.append(&row(&tr("settingsTab.network.alias"), None, &alias_box));
        on_commit(&alias, {
            let app = app.clone();
            move |text| {
                let text = text.trim().to_string();
                if let Some(app) = app.upgrade()
                    && !text.is_empty()
                {
                    set(&app, text, |s| &mut s.alias);
                }
            }
        });

        let labels: Vec<&str> = DeviceKind::ALL.iter().map(|kind| kind.label()).collect();
        let device_type = gtk::DropDown::from_strings(&labels);
        let type_row = row(&tr("settingsTab.network.deviceType"), None, &device_type);
        panel.append(&type_row);
        advanced_rows.push(type_row.upcast());
        device_type.connect_selected_notify({
            let app = app.clone();
            move |dropdown| {
                if let (Some(app), Some(kind)) = (
                    app.upgrade(),
                    DeviceKind::ALL.get(dropdown.selected() as usize),
                ) {
                    set(&app, *kind, |s| &mut s.device_type);
                }
            }
        });
        let device_model = gtk::Entry::new();
        device_model.set_width_chars(22);
        let model_row = row(&tr("settingsTab.network.deviceModel"), None, &device_model);
        panel.append(&model_row);
        advanced_rows.push(model_row.upcast());
        on_commit(&device_model, {
            let app = app.clone();
            move |text| {
                if let Some(app) = app.upgrade() {
                    set(&app, text.trim().to_string(), |s| &mut s.device_model);
                }
            }
        });

        let port = gtk::SpinButton::with_range(1.0, 65535.0, 1.0);
        let port_row = row(&tr("settingsTab.network.port"), None, &port);
        panel.append(&port_row);
        advanced_rows.push(port_row.upcast());
        port.connect_value_changed({
            let app = app.clone();
            move |spin| {
                if let Some(app) = app.upgrade() {
                    set(&app, spin.value() as u16, |s| &mut s.port);
                }
            }
        });

        let filter_box = widgets::hbox(8);
        let filter = label_with("", &["dim-label"]);
        filter_box.append(&filter);
        let edit = widgets::icon_button("document-edit-symbolic", &tr("general.edit"));
        on_click(&edit, app, |app| app.show_page(Page::Interfaces));
        filter_box.append(&edit);
        let filter_row = row(&tr("settingsTab.network.network"), None, &filter_box);
        panel.append(&filter_row);
        advanced_rows.push(filter_row.upcast());

        let timeout = gtk::SpinButton::with_range(100.0, 10_000.0, 100.0);
        let timeout_row = row(
            &tr("settingsTab.network.discoveryTimeout"),
            Some(&tr("gtk.settings.milliseconds")),
            &timeout,
        );
        panel.append(&timeout_row);
        advanced_rows.push(timeout_row.upcast());
        timeout.connect_value_changed({
            let app = app.clone();
            move |spin| {
                if let Some(app) = app.upgrade() {
                    set(&app, spin.value() as u64, |s| &mut s.discovery_timeout_ms);
                }
            }
        });

        let (https_row, https) =
            switch_row(&tr("settingsTab.network.encryption"), None, settings.https);
        panel.append(&https_row);
        advanced_rows.push(https_row.upcast());
        on_switch(&https, app, |app, active| {
            if app.settings.borrow().https == active {
                return;
            }
            set(app, active, |s| &mut s.https);
            if !active {
                widgets::message(
                    app.window.upcast_ref(),
                    &tr("dialogs.encryptionDisabledNotice.title"),
                    &tr("dialogs.encryptionDisabledNotice.content"),
                );
            }
        });

        let multicast = gtk::Entry::new();
        multicast.set_width_chars(22);
        let multicast_row = row(&tr("settingsTab.network.multicastGroup"), None, &multicast);
        panel.append(&multicast_row);
        advanced_rows.push(multicast_row.upcast());
        on_commit(&multicast, {
            let app = app.clone();
            move |text| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let text = text.trim().to_string();
                if text
                    .parse::<std::net::Ipv4Addr>()
                    .is_ok_and(|ip| ip.is_multicast())
                {
                    set(&app, text, |s| &mut s.multicast_group);
                } else {
                    app.toast(&tr("gtk.settings.invalidMulticast"));
                    app.ui().settings_page.refresh(&app);
                }
            }
        });

        let port_warning = label_with(
            &tr_args(
                "settingsTab.network.portWarning",
                &[("defaultPort", &DEFAULT_PORT.to_string())],
            ),
            &["error-text", "caption"],
        );
        content.append(&port_warning);
        let multicast_warning = label_with(
            &tr_args(
                "settingsTab.network.multicastGroupWarning",
                &[("defaultMulticast", &DEFAULT_MULTICAST_GROUP.to_string())],
            ),
            &["error-text", "caption"],
        );
        content.append(&multicast_warning);

        // ----- Other -------------------------------------------------------
        let (other, _, content) = widgets::sub_page(app, &tr("settingsTab.other.title"));
        let (outer, panel) = section(&tr("settingsTab.other.title"));
        content.append(&outer);
        let open_button = |icon: &str| widgets::text_button(icon, &tr("general.open"));
        let about = open_button("help-about-symbolic");
        on_click(&about, app, |app| app.show_page(Page::About));
        panel.append(&row(&tr("aboutPage.title"), None, &about));
        let donate =
            widgets::text_button("emblem-favorite-symbolic", &tr("settingsTab.other.donate"));
        on_click(&donate, app, |app| {
            app.open_uri("https://github.com/sponsors/Tienisto")
        });
        panel.append(&row(&tr("settingsTab.other.support"), None, &donate));
        let privacy = open_button("web-browser-symbolic");
        on_click(&privacy, app, |app| {
            app.open_uri("https://localsend.org/privacy")
        });
        panel.append(&row(&tr("settingsTab.other.privacyPolicy"), None, &privacy));
        let changelog = open_button("text-x-generic-symbolic");
        on_click(&changelog, app, |app| app.show_page(Page::Changelog));
        panel.append(&row(&tr("changelogPage.title"), None, &changelog));
        let folder = open_button("folder-symbolic");
        on_click(&folder, app, |app| {
            let uri = gio::File::for_path(&app.dir).uri();
            app.open_uri(&uri);
        });
        let folder_row = row(&tr("gtk.settings.settingsFolder"), None, &folder);
        panel.append(&folder_row);
        advanced_rows.push(folder_row.upcast());
        let debug = open_button("utilities-terminal-symbolic");
        on_click(&debug, app, |app| app.show_page(Page::Debug));
        let debug_row = row(&tr("gtk.settings.debugging"), None, &debug);
        panel.append(&debug_row);
        advanced_rows.push(debug_row.upcast());

        // ----- Network interfaces ------------------------------------------
        let (interfaces, _, content) = widgets::sub_page(app, &tr("networkInterfacesPage.title"));
        let notice = restart_notice(app);
        content.append(&notice);
        restart_notices.push(notice);
        content.append(&label(&tr("networkInterfacesPage.info")));
        content.append(&label_with(
            &tr("networkInterfacesPage.preview"),
            &["section-title"],
        ));
        let preview = widgets::hbox(8);
        let preview_scroll = gtk::ScrolledWindow::new();
        preview_scroll.set_vscrollbar_policy(gtk::PolicyType::Never);
        preview_scroll.set_child(Some(&preview));
        content.append(&preview_scroll);
        let (whitelist_box, whitelist) =
            PatternList::new(app, &tr("networkInterfacesPage.whitelist"), |s| {
                &mut s.network_whitelist
            });
        whitelist_box.set_margin_top(12);
        content.append(&whitelist_box);
        let (blacklist_box, blacklist) =
            PatternList::new(app, &tr("networkInterfacesPage.blacklist"), |s| {
                &mut s.network_blacklist
            });
        blacklist_box.set_margin_top(12);
        content.append(&blacklist_box);

        Self {
            root,
            general,
            receive,
            send,
            network,
            other,
            interfaces,
            advanced,
            advanced_rows,
            restart_notices,
            server_summary,
            receive_summary,
            language,
            window_size,
            tray_icon,
            minimize,
            autostart,
            hidden,
            quick_save,
            pin,
            pin_label,
            destination,
            history,
            auto_finish,
            verify,
            link_auto_accept,
            receive_link_auto_accept,
            checksums,
            server_status,
            server_start,
            server_stop,
            alias,
            device_type,
            device_model,
            port,
            port_warning,
            filter,
            timeout,
            https,
            multicast,
            multicast_warning,
            preview,
            whitelist,
            blacklist,
        }
    }

    pub fn refresh(&self, app: &App) {
        let settings = app.settings.borrow().clone();
        let set_switch = |switch: &gtk::Switch, value: bool| {
            if switch.is_active() != value {
                switch.set_active(value);
            }
        };
        let set_entry = |entry: &gtk::Entry, value: &str| {
            if !entry.has_focus() && entry.text() != value {
                entry.set_text(value);
            }
        };
        set_switch(&self.advanced, settings.advanced);
        for row in &self.advanced_rows {
            row.set_visible(settings.advanced);
        }
        let language = settings
            .locale
            .as_deref()
            .and_then(|code| i18n::LOCALES.iter().position(|(known, _)| *known == code))
            .map_or(0, |index| index as u32 + 1);
        if self.language.selected() != language {
            self.language.set_selected(language);
        }
        set_switch(&self.window_size, settings.save_window_size);
        set_switch(&self.tray_icon, settings.show_tray_icon);
        set_switch(&self.minimize, settings.minimize_to_tray);
        self.minimize.set_sensitive(settings.show_tray_icon);
        let autostart = autostart::state();
        set_switch(&self.autostart, autostart.is_some());
        if let Some(hidden) = autostart {
            set_switch(&self.hidden, hidden);
        }
        self.hidden.set_sensitive(autostart.is_some());

        let quick = match settings.quick_save {
            QuickSave::Off => 0,
            QuickSave::Favorites => 1,
            QuickSave::On => 2,
        };
        if self.quick_save.selected() != quick {
            self.quick_save.set_selected(quick);
        }
        let pin = settings.pin();
        set_switch(&self.pin, pin.is_some());
        self.pin_label
            .set_text(&pin.map(|pin| format!("PIN: {pin}")).unwrap_or_default());
        let destination = match &settings.destination {
            Some(path) => path.display().to_string(),
            None => format!(
                "{} {}",
                settings.destination_dir().display(),
                tr("settingsTab.receive.downloads")
            ),
        };
        self.destination.set_text(&destination);
        self.receive_summary.set_text(&destination);
        set_switch(&self.history, settings.save_to_history);
        set_switch(&self.auto_finish, settings.auto_finish);
        set_switch(&self.verify, settings.verify_checksums);
        set_switch(&self.link_auto_accept, settings.share_via_link_auto_accept);
        set_switch(
            &self.receive_link_auto_accept,
            settings.receive_via_link_auto_accept,
        );
        set_switch(&self.checksums, settings.create_checksums);

        for notice in &self.restart_notices {
            notice.set_visible(app.needs_restart() && !app.offline);
        }
        let (status, running) = match &*app.server.borrow() {
            ServerState::Running { port, .. } => (
                format!(
                    "{} · {} {port}",
                    tr("general.online"),
                    tr("receiveTab.infoBox.port")
                ),
                true,
            ),
            ServerState::Starting => (tr("webSharePage.loading"), true),
            ServerState::Failed(error) => (format!("{}: {error}", tr("general.error")), false),
            ServerState::Stopped => (tr("general.offline"), false),
        };
        self.server_status.set_text(&status);
        self.server_summary
            .set_text(&format!("{} · {status}", settings.alias));
        self.server_start.set_icon_name(if running {
            "view-refresh-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        self.server_start.set_tooltip_text(Some(&if running {
            tr("general.restart")
        } else {
            tr("general.start")
        }));
        self.server_stop.set_sensitive(running);

        set_entry(&self.alias, &settings.alias);
        let kind = DeviceKind::ALL
            .iter()
            .position(|kind| *kind == settings.device_type)
            .unwrap_or(1) as u32;
        if self.device_type.selected() != kind {
            self.device_type.set_selected(kind);
        }
        set_entry(&self.device_model, &settings.device_model);
        if self.port.value() as u16 != settings.port {
            self.port.set_value(f64::from(settings.port));
        }
        self.port_warning.set_visible(settings.port != DEFAULT_PORT);
        let filter = settings.interface_filter();
        let filtered = filter.whitelist.is_some() || filter.blacklist.is_some();
        self.filter.set_text(&match filtered {
            true => tr("settingsTab.network.networkOptions.filtered"),
            false => tr("settingsTab.network.networkOptions.all"),
        });
        if self.timeout.value() as u64 != settings.discovery_timeout_ms {
            self.timeout.set_value(settings.discovery_timeout_ms as f64);
        }
        set_switch(&self.https, settings.https);
        set_entry(&self.multicast, &settings.multicast_group);
        self.multicast_warning
            .set_visible(settings.multicast_group != DEFAULT_MULTICAST_GROUP.to_string());

        // The network interfaces page.
        widgets::clear(&self.preview);
        for (index, (name, addresses)) in interfaces().iter().enumerate() {
            let ignored = filter.is_ignored(addresses);
            let card = widgets::vbox(2);
            card.add_css_class("card");
            let mut lines = vec![format!("[#{}] {name}", index + 1)];
            lines.extend(addresses.iter().map(|address| address.to_string()));
            for line in lines {
                let text = label(&line);
                text.set_wrap(false);
                if ignored {
                    text.add_css_class("dim-label");
                    text.add_css_class("struck");
                }
                card.append(&text);
            }
            self.preview.append(&card);
        }
        self.whitelist.refresh(app);
        self.blacklist.refresh(app);
    }
}
