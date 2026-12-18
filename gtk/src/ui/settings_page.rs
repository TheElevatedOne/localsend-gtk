//! The Settings tab.

use super::widgets::{self, label_with, row, section, switch_row};
use super::{App, Page, ServerState};
use crate::autostart;
use crate::config::{DeviceKind, QuickSave, Settings};
use crate::util;
use gtk::gio;
use gtk::prelude::*;
use std::rc::Weak;

pub struct SettingsPage {
    pub root: gtk::Box,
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
    restart_notice: gtk::Box,
    server_status: gtk::Label,
    server_start: gtk::Button,
    server_stop: gtk::Button,
    alias: gtk::Entry,
    device_type: gtk::DropDown,
    device_model: gtk::Entry,
    port: gtk::SpinButton,
    whitelist: gtk::Entry,
    blacklist: gtk::Entry,
    timeout: gtk::SpinButton,
    https: gtk::Switch,
    multicast: gtk::Entry,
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

/// Updates one setting when it changed.
fn set<T: PartialEq>(app: &App, value: T, field: impl Fn(&mut Settings) -> &mut T) {
    if *field(&mut app.settings.borrow_mut()) == value {
        return;
    }
    app.update_settings(|settings| *field(settings) = value);
    app.settings_page.refresh(app);
    app.receive_page.refresh(app);
}

fn patterns(text: &str) -> Vec<String> {
    text.split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

impl SettingsPage {
    pub fn new(app: &Weak<App>, settings: &Settings) -> Self {
        let content = widgets::vbox(6);
        content.add_css_class("page");
        content.append(&label_with("Settings", &["title-3"]));

        // General
        let (general, panel) = section("General");
        let (tray_row, tray_icon) = switch_row("Show tray icon", None, settings.show_tray_icon);
        panel.append(&tray_row);
        let (minimize_row, minimize) = switch_row(
            "Minimize to the tray when closing",
            None,
            settings.minimize_to_tray,
        );
        panel.append(&minimize_row);
        let autostart_state = autostart::state();
        let (autostart_row, autostart) =
            switch_row("Autostart after login", None, autostart_state.is_some());
        panel.append(&autostart_row);
        let (hidden_row, hidden) = switch_row(
            "Autostart: Start hidden",
            Some("Start in the tray"),
            autostart_state == Some(true),
        );
        panel.append(&hidden_row);
        content.append(&general);

        on_switch(&tray_icon, app, |app, active| {
            set(app, active, |s| &mut s.show_tray_icon);
            app.update_tray();
        });
        on_switch(&minimize, app, |app, active| {
            set(app, active, |s| &mut s.minimize_to_tray)
        });
        on_switch(&autostart, app, |app, active| {
            if (autostart::state().is_some()) == active {
                return;
            }
            let hidden = app.settings_page.hidden.is_active();
            let result = if active {
                autostart::enable(hidden)
            } else {
                autostart::disable()
            };
            if let Err(err) = result {
                app.toast(&format!("Autostart: {err:#}"));
            }
            app.settings_page.refresh(app);
        });
        on_switch(&hidden, app, |app, active| {
            if autostart::state().is_some_and(|hidden| hidden != active)
                && let Err(err) = autostart::enable(active)
            {
                app.toast(&format!("Autostart: {err:#}"));
            }
        });

        // Receive
        let (receive, panel) = section("Receive");
        let quick_save = gtk::DropDown::from_strings(&["Off", "Favorites", "On"]);
        panel.append(&row(
            "Quick Save",
            Some("Accept requests without asking"),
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
                    set(&app, mode, |s| &mut s.quick_save);
                }
            }
        });

        let pin_box = widgets::hbox(8);
        let pin_label = label_with("", &["dim-label"]);
        pin_label.set_wrap(false);
        pin_box.append(&pin_label);
        let pin = gtk::Switch::new();
        pin.update_property(&[gtk::accessible::Property::Label("Require PIN")]);
        pin_box.append(&pin);
        panel.append(&row(
            "Require PIN",
            Some("Senders have to enter it"),
            &pin_box,
        ));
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
                let entry =
                    widgets::prompt(app.window.upcast_ref(), "Enter PIN", None, "", move |pin| {
                        if let Some(app) = weak.upgrade() {
                            set(&app, pin.trim().to_string(), |s| &mut s.receive_pin);
                            app.apply_receive_settings();
                        }
                    });
                // Closing without a PIN leaves the switch off.
                if let Some(window) = entry.root().and_downcast::<gtk::Window>() {
                    let weak = app.weak();
                    window.connect_destroy(move |_| {
                        if let Some(app) = weak.upgrade() {
                            app.settings_page.refresh(&app);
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
        let choose = widgets::icon_button("folder-open-symbolic", "Choose folder");
        choose.connect_clicked({
            let app = app.clone();
            move |_| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let dialog = gtk::FileDialog::builder()
                    .title("Save to folder")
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
            }
        });
        destination_box.append(&choose);
        let reset = widgets::icon_button("edit-undo-symbolic", "Use the Downloads folder");
        reset.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    set(&app, None, |s| &mut s.destination);
                }
            }
        });
        destination_box.append(&reset);
        panel.append(&row("Save to folder", None, &destination_box));

        let (history_row, history) = switch_row("Save to history", None, settings.save_to_history);
        panel.append(&history_row);
        let (finish_row, auto_finish) = switch_row(
            "Auto Finish",
            Some("Close the progress page after a transfer"),
            settings.auto_finish,
        );
        panel.append(&finish_row);
        let (verify_row, verify) = switch_row(
            "Verify checksums when receiving files",
            None,
            settings.verify_checksums,
        );
        panel.append(&verify_row);
        let (receive_link_row, receive_link_auto_accept) = switch_row(
            "Automatically accept requests in \"Receive via link\" mode",
            None,
            settings.receive_via_link_auto_accept,
        );
        panel.append(&receive_link_row);
        content.append(&receive);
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

        // Send
        let (send, panel) = section("Send");
        let (link_row, link_auto_accept) = switch_row(
            "Automatically accept requests in \"Share via link\" mode",
            None,
            settings.share_via_link_auto_accept,
        );
        panel.append(&link_row);
        let (checksum_row, checksums) = switch_row(
            "Create checksums when sending files",
            None,
            settings.create_checksums,
        );
        panel.append(&checksum_row);
        content.append(&send);
        on_switch(&link_auto_accept, app, |app, active| {
            set(app, active, |s| &mut s.share_via_link_auto_accept)
        });
        on_switch(&checksums, app, |app, active| {
            set(app, active, |s| &mut s.create_checksums)
        });

        // Network
        let (network, panel) = section("Network");
        let restart_notice = widgets::hbox(8);
        restart_notice.add_css_class("notice");
        let notice_text = widgets::label("Restart the server to apply the settings!");
        notice_text.set_hexpand(true);
        restart_notice.append(&notice_text);
        let restart = gtk::Button::with_label("Restart");
        restart.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.start_network();
                }
            }
        });
        restart_notice.append(&restart);
        network.insert_child_after(&restart_notice, network.first_child().as_ref());

        let server_box = widgets::hbox(6);
        let server_status = label_with("", &["dim-label"]);
        server_box.append(&server_status);
        let server_start = widgets::icon_button("media-playback-start-symbolic", "Start");
        server_start.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.start_network();
                }
            }
        });
        server_box.append(&server_start);
        let server_stop = widgets::icon_button("media-playback-stop-symbolic", "Stop");
        server_stop.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.stop_network();
                }
            }
        });
        server_box.append(&server_stop);
        panel.append(&row("Server", None, &server_box));

        let alias_box = widgets::hbox(6);
        let alias = gtk::Entry::new();
        alias.update_property(&[gtk::accessible::Property::Label("Device name")]);
        alias.set_width_chars(22);
        alias_box.append(&alias);
        let random =
            widgets::icon_button("media-playlist-shuffle-symbolic", "Generate random alias");
        random.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    set(&app, util::random_alias(), |s| &mut s.alias);
                }
            }
        });
        alias_box.append(&random);
        let system = widgets::icon_button("computer-symbolic", "Use system name");
        system.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    set(&app, util::host_name(), |s| &mut s.alias);
                }
            }
        });
        alias_box.append(&system);
        panel.append(&row("Device name", None, &alias_box));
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
        panel.append(&row("Device type", None, &device_type));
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
        panel.append(&row("Device model", None, &device_model));
        on_commit(&device_model, {
            let app = app.clone();
            move |text| {
                if let Some(app) = app.upgrade() {
                    set(&app, text.trim().to_string(), |s| &mut s.device_model);
                }
            }
        });

        let port = gtk::SpinButton::with_range(1.0, 65535.0, 1.0);
        panel.append(&row(
            "Port",
            Some("Other devices might not find this one on a port other than 53317."),
            &port,
        ));
        port.connect_value_changed({
            let app = app.clone();
            move |spin| {
                if let Some(app) = app.upgrade() {
                    set(&app, spin.value() as u16, |s| &mut s.port);
                }
            }
        });

        let whitelist = gtk::Entry::new();
        whitelist.set_placeholder_text(Some("All"));
        whitelist.set_width_chars(22);
        panel.append(&row(
            "Network: only these",
            Some("Interface addresses, comma separated, * matches a number (192.168.1.*)"),
            &whitelist,
        ));
        on_commit(&whitelist, {
            let app = app.clone();
            move |text| {
                if let Some(app) = app.upgrade() {
                    set(&app, patterns(&text), |s| &mut s.network_whitelist);
                }
            }
        });
        let blacklist = gtk::Entry::new();
        blacklist.set_placeholder_text(Some("None"));
        blacklist.set_width_chars(22);
        panel.append(&row("Network: never these", None, &blacklist));
        on_commit(&blacklist, {
            let app = app.clone();
            move |text| {
                if let Some(app) = app.upgrade() {
                    set(&app, patterns(&text), |s| &mut s.network_blacklist);
                }
            }
        });

        let timeout = gtk::SpinButton::with_range(100.0, 10_000.0, 100.0);
        panel.append(&row(
            "Discovery Timeout",
            Some("Milliseconds per address of a scan"),
            &timeout,
        ));
        timeout.connect_value_changed({
            let app = app.clone();
            move |spin| {
                if let Some(app) = app.upgrade() {
                    set(&app, spin.value() as u64, |s| &mut s.discovery_timeout_ms);
                }
            }
        });

        let (https_row, https) = switch_row(
            "Encryption",
            Some("HTTPS with this device's certificate"),
            settings.https,
        );
        panel.append(&https_row);
        on_switch(&https, app, |app, active| {
            if app.settings.borrow().https == active {
                return;
            }
            set(app, active, |s| &mut s.https);
            if !active {
                widgets::message(
                    app.window.upcast_ref(),
                    "Encryption disabled",
                    "Communication now takes place via the unencrypted HTTP protocol. To use HTTPS protocol, enable encryption again.",
                );
            }
        });

        let multicast = gtk::Entry::new();
        multicast.set_width_chars(22);
        panel.append(&row(
            "Multicast address",
            Some("Other devices might not find this one with an address other than 224.0.0.167."),
            &multicast,
        ));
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
                    app.toast("Not an IPv4 multicast address");
                    app.settings_page.refresh(&app);
                }
            }
        });
        content.append(&network);

        // Other
        let (other, panel) = section("Other");
        let about = widgets::text_button("help-about-symbolic", "About LocalSend");
        about.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.show_page(Page::About);
                }
            }
        });
        panel.append(&row("About", None, &about));
        let folder = widgets::text_button("folder-symbolic", "Open");
        folder.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let uri = gio::File::for_path(&app.dir).uri();
                    app.open_uri(&uri);
                }
            }
        });
        panel.append(&row("Settings folder", None, &folder));
        content.append(&other);

        let root = widgets::vbox(0);
        root.append(&widgets::scrolled(&content));
        Self {
            root,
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
            restart_notice,
            server_status,
            server_start,
            server_stop,
            alias,
            device_type,
            device_model,
            port,
            whitelist,
            blacklist,
            timeout,
            https,
            multicast,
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
        self.destination.set_text(&match &settings.destination {
            Some(path) => path.display().to_string(),
            None => format!("{} (Downloads)", settings.destination_dir().display()),
        });
        set_switch(&self.history, settings.save_to_history);
        set_switch(&self.auto_finish, settings.auto_finish);
        set_switch(&self.verify, settings.verify_checksums);
        set_switch(&self.link_auto_accept, settings.share_via_link_auto_accept);
        set_switch(
            &self.receive_link_auto_accept,
            settings.receive_via_link_auto_accept,
        );
        set_switch(&self.checksums, settings.create_checksums);

        self.restart_notice
            .set_visible(app.needs_restart() && !app.offline);
        let (status, running) = match &*app.server.borrow() {
            ServerState::Running { port, .. } => (format!("Running on port {port}"), true),
            ServerState::Starting => ("Starting…".to_string(), true),
            ServerState::Failed(error) => (format!("Error: {error}"), false),
            ServerState::Stopped => ("Stopped".to_string(), false),
        };
        self.server_status.set_text(&status);
        self.server_start.set_icon_name(if running {
            "view-refresh-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        self.server_start
            .set_tooltip_text(Some(if running { "Restart" } else { "Start" }));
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
        set_entry(&self.whitelist, &settings.network_whitelist.join(", "));
        set_entry(&self.blacklist, &settings.network_blacklist.join(", "));
        if self.timeout.value() as u64 != settings.discovery_timeout_ms {
            self.timeout.set_value(settings.discovery_timeout_ms as f64);
        }
        set_switch(&self.https, settings.https);
        set_entry(&self.multicast, &settings.multicast_group);
    }
}
