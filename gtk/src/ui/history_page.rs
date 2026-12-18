//! The receive history.

use super::App;
use super::widgets::{self, label, label_with};
use crate::util;
use gtk::glib;
use gtk::prelude::*;
use std::rc::Weak;

pub struct HistoryPage {
    pub root: gtk::Box,
    list: gtk::ListBox,
    empty: gtk::Label,
}

impl HistoryPage {
    pub fn new(app: &Weak<App>) -> Self {
        let root = widgets::vbox(8);
        root.add_css_class("page");
        let (header, back, _) = widgets::page_header("History");
        back.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.go_back();
                }
            }
        });
        let folder = widgets::text_button("folder-open-symbolic", "Open folder");
        folder.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let dir = app.settings.borrow().destination_dir();
                    app.open_uri(&gtk::gio::File::for_path(dir).uri());
                }
            }
        });
        header.append(&folder);
        let clear = widgets::text_button("user-trash-symbolic", "Delete history");
        clear.connect_clicked({
            let app = app.clone();
            move |_| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let weak = app.weak();
                widgets::confirm(
                    app.window.upcast_ref(),
                    "Clear history",
                    "Do you really want to delete the entire history?",
                    "Delete",
                    move || {
                        if let Some(app) = weak.upgrade() {
                            app.history.borrow_mut().items.clear();
                            app.save_history();
                            app.history_page.refresh(&app);
                        }
                    },
                );
            }
        });
        header.append(&clear);
        root.append(&header);

        let list = gtk::ListBox::new();
        list.add_css_class("panel");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_valign(gtk::Align::Start);
        root.append(&widgets::scrolled(&list));
        let empty = label_with("The history is empty.", &["dim-label"]);
        root.append(&empty);
        Self { root, list, empty }
    }

    pub fn refresh(&self, app: &App) {
        widgets::clear_list(&self.list);
        let entries = app.history.borrow().items.clone();
        self.empty.set_visible(entries.is_empty());
        self.list.set_visible(!entries.is_empty());
        for entry in entries {
            let row = widgets::hbox(10);
            row.append(&gtk::Image::from_icon_name(if entry.is_message {
                "insert-text-symbolic"
            } else {
                "text-x-generic-symbolic"
            }));
            let text = widgets::vbox(2);
            text.set_hexpand(true);
            let title = if entry.is_message {
                entry.file_name.lines().next().unwrap_or("").to_string()
            } else {
                entry.file_name.clone()
            };
            let name = label(&title);
            name.set_wrap(false);
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            text.append(&name);
            let time = glib::DateTime::from_unix_local(entry.timestamp)
                .and_then(|time| time.format("%x %H:%M"))
                .map(|time| time.to_string())
                .unwrap_or_default();
            text.append(&label_with(
                &format!(
                    "{} · {} · {time}",
                    util::format_bytes(entry.file_size),
                    entry.sender_alias
                ),
                &["dim-label", "caption"],
            ));
            row.append(&text);

            if entry.is_message {
                let copy = widgets::icon_button("edit-copy-symbolic", "Copy");
                copy.add_css_class("flat");
                copy.connect_clicked({
                    let app = app.weak();
                    let text = entry.file_name.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            app.copy(&text);
                        }
                    }
                });
                row.append(&copy);
            } else if let Some(path) = entry.path.clone() {
                let open = widgets::icon_button("document-open-symbolic", "Open file");
                open.add_css_class("flat");
                open.connect_clicked({
                    let app = app.weak();
                    let path = path.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            app.open_path(&path);
                        }
                    }
                });
                row.append(&open);
                let show = widgets::icon_button("folder-open-symbolic", "Show in folder");
                show.add_css_class("flat");
                show.connect_clicked({
                    let app = app.weak();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            app.show_in_folder(&path);
                        }
                    }
                });
                row.append(&show);
            }
            let delete = widgets::icon_button("user-trash-symbolic", "Delete from history");
            delete.add_css_class("flat");
            delete.connect_clicked({
                let app = app.weak();
                let id = entry.id.clone();
                move |_| {
                    let Some(app) = app.upgrade() else {
                        return;
                    };
                    let id = id.clone();
                    // Rebuilding the list destroys this button; leave the handler first.
                    glib::idle_add_local_once(move || {
                        app.history
                            .borrow_mut()
                            .items
                            .retain(|entry| entry.id != id);
                        app.save_history();
                        app.history_page.refresh(&app);
                    });
                }
            });
            row.append(&delete);
            self.list.append(&row);
        }
    }
}
