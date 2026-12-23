//! The Send tab: the selection and the nearby devices.

use super::transfer::Phase;
use super::widgets::{self, label, label_with};
use super::{App, Page, dialogs};
use crate::backend::files::{self, Item};
use crate::config::SendMode;
use crate::i18n::{tr, tr_args};
use crate::util;
use gtk::prelude::*;
use gtk::{gio, glib};
use localsend::discovery::DeviceChannel;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Weak;

struct DeviceRow {
    fingerprint: String,
    progress: gtk::ProgressBar,
    status: gtk::Label,
}

pub struct SendPage {
    pub root: gtk::Box,
    app: Weak<App>,
    summary: gtk::Label,
    /// The size of the selection it was computed for: folders are walked
    /// only when the selection changes, not on every refresh.
    selection_size: std::cell::RefCell<Option<(Vec<Item>, u64)>>,
    clear: gtk::Button,
    items: gtk::ListBox,
    /// Small previews of the selected images, loaded once per file.
    thumbnails: RefCell<HashMap<PathBuf, gtk::gdk::Texture>>,
    scan_stack: gtk::Stack,
    mode: gtk::DropDown,
    devices: gtk::ListBox,
    device_rows: RefCell<Vec<DeviceRow>>,
    empty: gtk::Label,
    hint: gtk::Label,
}

impl SendPage {
    pub fn new(app: &Weak<App>) -> Self {
        let content = widgets::vbox(6);
        content.add_css_class("page");

        // Selection
        content.append(&label_with(&tr("sendTab.selection.title"), &["title-3"]));
        let pickers = widgets::hbox(8);
        let file = widgets::tile_button("text-x-generic-symbolic", &tr("sendTab.picker.file"));
        let folder = widgets::tile_button("folder-symbolic", &tr("sendTab.picker.folder"));
        let text = widgets::tile_button("insert-text-symbolic", &tr("sendTab.picker.text"));
        let paste = widgets::tile_button("edit-paste-symbolic", &tr("sendTab.picker.clipboard"));
        for button in [&file, &folder, &text, &paste] {
            pickers.append(button);
        }
        content.append(&pickers);

        file.connect_clicked({
            let app = app.clone();
            move |_| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let dialog = gtk::FileDialog::builder()
                    .title(tr("sendTab.picker.file"))
                    .modal(true)
                    .build();
                let weak = app.weak();
                dialog.open_multiple(Some(&app.window), gio::Cancellable::NONE, move |result| {
                    let (Some(app), Ok(list)) = (weak.upgrade(), result) else {
                        return;
                    };
                    let paths = (0..list.n_items())
                        .filter_map(|i| list.item(i).and_downcast::<gio::File>())
                        .filter_map(|file| file.path())
                        .collect();
                    app.add_paths(paths);
                });
            }
        });
        folder.connect_clicked({
            let app = app.clone();
            move |_| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let dialog = gtk::FileDialog::builder()
                    .title(tr("sendTab.picker.folder"))
                    .modal(true)
                    .build();
                let weak = app.weak();
                dialog.select_multiple_folders(
                    Some(&app.window),
                    gio::Cancellable::NONE,
                    move |result| {
                        let (Some(app), Ok(list)) = (weak.upgrade(), result) else {
                            return;
                        };
                        let paths = (0..list.n_items())
                            .filter_map(|i| list.item(i).and_downcast::<gio::File>())
                            .filter_map(|file| file.path())
                            .collect();
                        app.add_paths(paths);
                    },
                );
            }
        });
        text.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    dialogs::message_input(&app, None);
                }
            }
        });
        paste.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.paste();
                }
            }
        });

        let summary_row = widgets::hbox(8);
        summary_row.set_margin_top(6);
        let summary = label_with("", &["dim-label"]);
        summary.set_hexpand(true);
        summary_row.append(&summary);
        let clear = widgets::text_button(
            "edit-clear-all-symbolic",
            &tr("selectedFilesPage.deleteAll"),
        );
        clear.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.selection.borrow_mut().clear();
                    app.ui().send_page.refresh(&app);
                }
            }
        });
        summary_row.append(&clear);
        content.append(&summary_row);

        let items = gtk::ListBox::new();
        items.add_css_class("panel");
        items.set_selection_mode(gtk::SelectionMode::None);
        content.append(&items);

        // Nearby devices
        let header = widgets::hbox(6);
        header.set_margin_top(18);
        let title = label_with(&tr("sendTab.nearbyDevices"), &["title-3"]);
        title.set_hexpand(true);
        title.set_wrap(false);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        header.append(&title);

        let scan = widgets::icon_button("view-refresh-symbolic", &tr("sendTab.scan"));
        let spinner = gtk::Spinner::new();
        spinner.start();
        let scan_stack = gtk::Stack::new();
        scan_stack.add_named(&scan, Some("idle"));
        scan_stack.add_named(&spinner, Some("busy"));
        scan.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.scan();
                }
            }
        });
        header.append(&scan_stack);

        let manual = widgets::icon_button("network-server-symbolic", &tr("sendTab.manualSending"));
        manual.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    dialogs::address_input(&app);
                }
            }
        });
        header.append(&manual);

        let favorites =
            widgets::icon_button("starred-symbolic", &tr("dialogs.favoriteDialog.title"));
        favorites.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    dialogs::favorites(&app);
                }
            }
        });
        header.append(&favorites);

        let mode = gtk::DropDown::from_strings(&[
            &tr("sendTab.sendModes.single"),
            &tr("sendTab.sendModes.multiple"),
        ]);
        mode.set_tooltip_text(Some(&tr("sendTab.sendMode")));
        mode.set_valign(gtk::Align::Center);
        mode.connect_selected_notify({
            let app = app.clone();
            move |dropdown| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let mode = match dropdown.selected() {
                    1 => SendMode::Multiple,
                    _ => SendMode::Single,
                };
                if app.settings.borrow().send_mode != mode {
                    app.update_settings(|settings| settings.send_mode = mode);
                }
            }
        });
        header.append(&mode);

        let help = widgets::icon_button("help-about-symbolic", &tr("sendTab.sendModeHelp"));
        help.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    dialogs::send_mode_help(&app);
                }
            }
        });
        header.append(&help);

        let link = widgets::text_button("insert-link-symbolic", &tr("sendTab.sendModes.link"));
        link.set_tooltip_text(Some(&tr("dialogs.sendModeHelp.link")));
        link.set_valign(gtk::Align::Center);
        link.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    if app.web.borrow().is_on() {
                        app.show_page(Page::Web);
                    } else {
                        app.start_web_share();
                    }
                }
            }
        });
        header.append(&link);
        content.append(&header);

        let devices = gtk::ListBox::new();
        devices.add_css_class("panel");
        devices.set_selection_mode(gtk::SelectionMode::None);
        devices.set_activate_on_single_click(true);
        content.append(&devices);

        let empty = label_with("", &["dim-label"]);
        empty.set_margin_top(6);
        content.append(&empty);

        let troubleshoot =
            widgets::text_button("dialog-question-symbolic", &tr("troubleshootPage.title"));
        troubleshoot.set_halign(gtk::Align::Start);
        troubleshoot.set_margin_top(12);
        troubleshoot.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.show_page(Page::Troubleshoot);
                }
            }
        });
        content.append(&troubleshoot);
        let hint = label_with(&tr("sendTab.help"), &["dim-label", "caption"]);
        content.append(&hint);

        let page = Self {
            root: widgets::vbox(0),
            app: app.clone(),
            summary,
            selection_size: std::cell::RefCell::new(None),
            clear,
            items,
            thumbnails: RefCell::new(HashMap::new()),
            scan_stack,
            mode,
            devices,
            device_rows: RefCell::new(Vec::new()),
            empty,
            hint,
        };
        page.devices.connect_row_activated({
            let app = app.clone();
            move |_, row| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let fingerprint = {
                    let ui = app.ui();
                    let rows = ui.send_page.device_rows.borrow();
                    let Some(entry) = rows.get(row.index() as usize) else {
                        return;
                    };
                    entry.fingerprint.clone()
                };
                let active = app
                    .device_transfers
                    .borrow()
                    .get(&fingerprint)
                    .copied()
                    .filter(|id| {
                        app.transfers
                            .borrow()
                            .get(id)
                            .is_some_and(|transfer| transfer.is_active())
                    });
                if let Some(id) = active {
                    app.show_transfer(id);
                    return;
                }
                let device = app
                    .devices()
                    .into_iter()
                    .find(|device| device.device.fingerprint == fingerprint);
                if let Some(device) = device {
                    app.send_to_device(&device);
                }
            }
        });
        page.root.append(&widgets::scrolled(&content));
        page
    }

    pub fn refresh(&self, app: &App) {
        // Selection
        widgets::clear_list(&self.items);
        let selection = app.selection.borrow().clone();
        self.thumbnails
            .borrow_mut()
            .retain(|path, _| selection.contains(&Item::Path(path.clone())));
        self.items.set_visible(!selection.is_empty());
        self.clear.set_visible(!selection.is_empty());
        if selection.is_empty() {
            self.summary.set_text(&tr("sendTab.placeItems"));
        } else {
            let mut cached = self.selection_size.borrow_mut();
            let size = match &*cached {
                Some((items, size)) if *items == *selection => *size,
                _ => {
                    let size = files::selection_size(&selection);
                    *cached = Some((selection.to_vec(), size));
                    size
                }
            };
            self.summary.set_text(&format!(
                "{}    {}",
                tr_args(
                    "sendTab.selection.files",
                    &[("files", &selection.len().to_string())]
                ),
                tr_args(
                    "sendTab.selection.size",
                    &[("size", &util::format_bytes(size))]
                ),
            ));
        }
        for (index, item) in selection.iter().enumerate() {
            let row = widgets::hbox(10);
            row.append(&self.item_icon(item));
            let name = label(&item.label());
            name.set_hexpand(true);
            name.set_wrap(false);
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            if let Item::Path(path) = item {
                name.set_tooltip_text(Some(&path.display().to_string()));
            }
            row.append(&name);
            let size = match item {
                Item::Text(text) => util::format_bytes(text.len() as u64),
                Item::Path(path) if path.is_file() => util::format_bytes(
                    std::fs::metadata(path)
                        .map(|metadata| metadata.len())
                        .unwrap_or(0),
                ),
                Item::Path(_) => String::new(),
            };
            row.append(&label_with(&size, &["dim-label"]));
            if let Item::Text(_) = item {
                let edit = widgets::icon_button("document-edit-symbolic", &tr("general.edit"));
                edit.add_css_class("flat");
                edit.connect_clicked({
                    let app = self.app.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            dialogs::message_input(&app, Some(index));
                        }
                    }
                });
                row.append(&edit);
            }
            let remove = widgets::icon_button("window-close-symbolic", &tr("general.delete"));
            remove.add_css_class("flat");
            remove.connect_clicked({
                let app = self.app.clone();
                move |_| {
                    if let Some(app) = app.upgrade() {
                        {
                            let mut selection = app.selection.borrow_mut();
                            if index < selection.len() {
                                selection.remove(index);
                            }
                        }
                        app.ui().send_page.refresh(&app);
                    }
                }
            });
            row.append(&remove);
            self.items.append(&row);
        }

        // Header
        self.scan_stack
            .set_visible_child_name(if app.scanning.get() { "busy" } else { "idle" });
        let mode = match app.settings.borrow().send_mode {
            SendMode::Single => 0,
            SendMode::Multiple => 1,
        };
        if self.mode.selected() != mode {
            self.mode.set_selected(mode);
        }
        self.refresh_devices(app);
    }

    /// The icon of a selected item: a preview for images, otherwise the
    /// icon of the file type.
    fn item_icon(&self, item: &Item) -> gtk::Image {
        let image = gtk::Image::new();
        image.set_pixel_size(32);
        let path = match item {
            Item::Text(_) => {
                image.set_icon_name(Some("insert-text-symbolic"));
                return image;
            }
            Item::Path(path) if path.is_dir() => {
                image.set_icon_name(Some("folder-symbolic"));
                return image;
            }
            Item::Path(path) => path,
        };
        if let Some(texture) = self.thumbnails.borrow().get(path) {
            image.set_paintable(Some(texture));
            return image;
        }
        let (content_type, _) = gio::content_type_guess(Some(path), None::<&[u8]>);
        image.set_from_gicon(&gio::content_type_get_symbolic_icon(&content_type));
        if !content_type.starts_with("image/") {
            return image;
        }
        let app = self.app.clone();
        let path = path.clone();
        let target = image.downgrade();
        glib::spawn_future_local(async move {
            let file = gio::File::for_path(&path);
            let Ok(stream) = file.read_future(glib::Priority::LOW).await else {
                return;
            };
            let loaded =
                gtk::gdk_pixbuf::Pixbuf::from_stream_at_scale_future(&stream, 64, 64, true).await;
            let Ok(pixbuf) = loaded else {
                return;
            };
            let texture = gtk::gdk::Texture::for_pixbuf(&pixbuf);
            if let Some(image) = target.upgrade() {
                image.set_paintable(Some(&texture));
            }
            if let Some(app) = app.upgrade() {
                let ui = app.ui();
                ui.send_page.thumbnails.borrow_mut().insert(path, texture);
            }
        });
        image
    }

    pub fn refresh_devices(&self, app: &App) {
        widgets::clear_list(&self.devices);
        let mut rows = Vec::new();
        let devices = app.devices();
        for device in &devices {
            let fingerprint = device.device.fingerprint.clone();
            let row = widgets::hbox(12);
            let icon = gtk::Image::from_icon_name(widgets::device_icon(
                device.device.device_type.as_ref(),
            ));
            icon.set_pixel_size(32);
            row.append(&icon);

            let text = widgets::vbox(4);
            text.set_hexpand(true);
            let alias = label(&util::single_line(&device.device.alias));
            alias.add_css_class("title-4");
            alias.set_markup(&format!(
                "<b>{}</b>",
                glib::markup_escape_text(&util::single_line(&device.device.alias))
            ));
            text.append(&alias);
            let badges = widgets::hbox(6);
            let http = device.get_best_channel().and_then(DeviceChannel::http);
            if let Some(tag) = http.and_then(|http| util::hashtag(&http.host)) {
                badges.append(&label_with(&tag, &["badge"]));
            } else if let Some(http) = http {
                badges.append(&label_with(&http.host, &["badge"]));
            }
            if let Some(http) = http {
                badges.append(&label_with(util::protocol_name(http.protocol), &["badge"]));
            }
            if let Some(model) = &device.device.device_model {
                badges.append(&label_with(&util::single_line(model), &["badge"]));
            }
            text.append(&badges);
            let progress = gtk::ProgressBar::new();
            progress.set_visible(false);
            text.append(&progress);
            row.append(&text);

            let status = label_with("", &["dim-label", "caption"]);
            status.set_wrap(false);
            row.append(&status);

            let star = widgets::icon_button(
                if app.is_favorite(&fingerprint) {
                    "starred-symbolic"
                } else {
                    "non-starred-symbolic"
                },
                &tr("deviceDetailsPage.favorite"),
            );
            star.add_css_class("flat");
            star.connect_clicked({
                let app = self.app.clone();
                let fingerprint = fingerprint.clone();
                move |_| {
                    let Some(app) = app.upgrade() else {
                        return;
                    };
                    if let Some(device) = app
                        .devices()
                        .into_iter()
                        .find(|d| d.device.fingerprint == fingerprint)
                    {
                        app.toggle_favorite(&device);
                    }
                }
            });
            row.append(&star);
            let details = widgets::icon_button(
                "dialog-information-symbolic",
                &tr("deviceDetailsPage.title"),
            );
            details.add_css_class("flat");
            details.connect_clicked({
                let app = self.app.clone();
                let fingerprint = fingerprint.clone();
                move |_| {
                    if let Some(app) = app.upgrade() {
                        app.show_device(&fingerprint);
                    }
                }
            });
            row.append(&details);
            self.devices.append(&row);
            rows.push(DeviceRow {
                fingerprint,
                progress,
                status,
            });
        }
        *self.device_rows.borrow_mut() = rows;
        self.devices.set_visible(!devices.is_empty());

        let empty = if !devices.is_empty() {
            String::new()
        } else if app.scanning.get() {
            tr("gtk.send.searching")
        } else if app.offline {
            tr("gtk.send.noDevices")
        } else if !app.server_running() {
            tr("gtk.send.serverOff")
        } else {
            tr("gtk.send.noDevicesHint")
        };
        self.empty.set_text(&empty);
        self.empty.set_visible(!empty.is_empty());
        match &*app.multicast_error.borrow() {
            Some(error) => self.hint.set_text(&format!(
                "{}\n{}",
                tr_args("gtk.send.multicastUnavailable", &[("error", error)]),
                tr("sendTab.help")
            )),
            None => self.hint.set_text(&tr("sendTab.help")),
        }
        self.tick(app);
    }

    /// Updates the per-device transfer state (multiple recipients mode).
    pub fn tick(&self, app: &App) {
        let device_transfers = app.device_transfers.borrow();
        let transfers = app.transfers.borrow();
        for row in self.device_rows.borrow().iter() {
            let transfer = device_transfers
                .get(&row.fingerprint)
                .and_then(|id| transfers.get(id));
            let Some(transfer) = transfer else {
                row.progress.set_visible(false);
                row.status.set_text("");
                continue;
            };
            let (status, fraction) = match &transfer.phase {
                Phase::Preparing(text) => (text.clone(), None),
                Phase::Waiting => (tr("sendPage.waiting"), None),
                Phase::Running => {
                    let total = transfer.total_bytes().max(1);
                    let fraction = transfer.done_bytes() as f64 / total as f64;
                    (format!("{:.0} %", fraction * 100.0), Some(fraction))
                }
                Phase::Finished => (tr("general.finished"), None),
                Phase::Ended(reason) => (reason.clone(), None),
            };
            row.status.set_text(&status);
            row.progress.set_visible(fraction.is_some());
            if let Some(fraction) = fraction {
                row.progress.set_fraction(fraction);
            }
        }
    }
}
