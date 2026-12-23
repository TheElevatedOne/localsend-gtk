//! The dialogs of the send page: message input, manual address, favorites.

use super::widgets::{self, label, label_with};
use super::{App, ServerState};
use crate::backend::files::Item;
use crate::i18n::{tr, tr_args};
use crate::store::Favorite;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A callback a dialog sets while it is open, for nested dialogs to call.
type Slot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// Runs the callback in `slot`, if the dialog that set it is still open.
fn run(slot: &Slot) {
    let callback = slot.borrow().clone();
    if let Some(callback) = callback {
        callback();
    }
}

fn closer(window: &gtk::Window) -> impl Fn(&gtk::Button) + 'static {
    let window = window.downgrade();
    move |_| {
        if let Some(window) = window.upgrade() {
            window.close();
        }
    }
}

/// "Type message": adds a text to the selection, or edits the text at
/// `edit` in it.
pub fn message_input(app: &Rc<App>, edit: Option<usize>) {
    let (window, content) =
        widgets::dialog(app.window.upcast_ref(), &tr("dialogs.messageInput.title"));
    window.set_default_size(480, 320);
    let buffer = gtk::TextBuffer::new(None);
    if let Some(Item::Text(text)) =
        edit.and_then(|index| app.selection.borrow().get(index).cloned())
    {
        buffer.set_text(&text);
    }
    let view = gtk::TextView::with_buffer(&buffer);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_top_margin(8);
    view.set_bottom_margin(8);
    view.set_left_margin(8);
    view.set_right_margin(8);
    let scrolled = widgets::scrolled(&view);
    scrolled.add_css_class("panel");
    scrolled.set_min_content_height(160);
    content.append(&scrolled);

    let cancel = gtk::Button::with_label(&tr("general.cancel"));
    cancel.connect_clicked(closer(&window));
    let confirm = gtk::Button::with_label(&tr("general.confirm"));
    confirm.add_css_class("suggested-action");
    confirm.connect_clicked({
        let window = window.downgrade();
        let app = app.weak();
        move |_| {
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            if let Some(app) = app.upgrade()
                && !text.is_empty()
            {
                match edit {
                    Some(index) => {
                        if let Some(Item::Text(old)) = app.selection.borrow_mut().get_mut(index) {
                            *old = text;
                        }
                        app.ui().send_page.refresh(&app);
                    }
                    None => app.add_items(vec![Item::Text(text)]),
                }
            }
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    widgets::dialog_buttons(&content, &[&cancel, &confirm]);
    window.present();
    view.grab_focus();
}

/// "Manual sending": a device by IP address or by hashtag (the last number
/// of its IPv4 address in this network).
pub fn address_input(app: &Rc<App>) {
    let (window, content) =
        widgets::dialog(app.window.upcast_ref(), &tr("dialogs.addressInput.title"));

    let modes = widgets::hbox(0);
    modes.add_css_class("linked");
    let hashtag = gtk::ToggleButton::with_label(&tr("dialogs.addressInput.hashtag"));
    let ip = gtk::ToggleButton::with_label(&tr("dialogs.addressInput.ip"));
    ip.set_group(Some(&hashtag));
    hashtag.set_active(true);
    modes.append(&hashtag);
    modes.append(&ip);
    content.append(&modes);

    let entry = gtk::Entry::new();
    entry.update_property(&[gtk::accessible::Property::Label(&tr(
        "dialogs.addressInput.title",
    ))]);
    entry.set_placeholder_text(Some("123"));
    entry.set_activates_default(true);
    content.append(&entry);
    let port = gtk::SpinButton::with_range(1.0, 65535.0, 1.0);
    port.set_value(f64::from(app.settings.borrow().port));
    content.append(&widgets::row(
        &tr("dialogs.favoriteEditDialog.port"),
        None,
        &port,
    ));

    // The /24 prefix of this device's first IPv4 address.
    let prefix = match &*app.server.borrow() {
        ServerState::Running { addresses, .. } => {
            addresses.iter().find_map(|address| match address.ip() {
                std::net::IpAddr::V4(ip) => {
                    let o = ip.octets();
                    Some(format!("{}.{}.{}.", o[0], o[1], o[2]))
                }
                _ => None,
            })
        }
        _ => None,
    };
    let hint = label_with("", &["dim-label", "caption"]);
    content.append(&hint);
    let update_hint = {
        let hint = hint.clone();
        let hashtag = hashtag.clone();
        let entry = entry.clone();
        let prefix = prefix.clone();
        move || {
            if hashtag.is_active() {
                entry.set_placeholder_text(Some("123"));
                hint.set_text(&match &prefix {
                    Some(prefix) => format!("{prefix}{}", entry.text()),
                    None => tr("gtk.dialogs.noNetwork"),
                });
            } else {
                entry.set_placeholder_text(Some("192.168.2.1"));
                hint.set_text("");
            }
        }
    };
    update_hint();
    hashtag.connect_toggled({
        let update_hint = update_hint.clone();
        move |_| update_hint()
    });
    entry.connect_changed(move |_| update_hint());

    let cancel = gtk::Button::with_label(&tr("general.cancel"));
    cancel.connect_clicked(closer(&window));
    let confirm = gtk::Button::with_label(&tr("general.confirm"));
    confirm.add_css_class("suggested-action");
    let submit = {
        let window = window.downgrade();
        let app = app.weak();
        let entry = entry.clone();
        let port = port.clone();
        move || {
            let text = entry.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            let host = match (hashtag.is_active(), &prefix) {
                (true, Some(prefix)) => {
                    let Ok(last) = text.trim_start_matches('#').parse::<u8>() else {
                        return;
                    };
                    format!("{prefix}{last}")
                }
                (true, None) => return,
                (false, _) => text,
            };
            // A typed port only becomes the value on Enter or focus loss.
            port.update();
            if let Some(app) = app.upgrade() {
                app.send_to_address(host, port.value() as u16, None);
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

/// The favorites: send to one, edit, delete, add.
pub fn favorites(app: &Rc<App>) {
    let (window, content) =
        widgets::dialog(app.window.upcast_ref(), &tr("dialogs.favoriteDialog.title"));
    window.set_default_size(520, 420);
    let list = gtk::ListBox::new();
    list.add_css_class("panel");
    list.set_selection_mode(gtk::SelectionMode::None);
    let scrolled = widgets::scrolled(&list);
    scrolled.set_min_content_height(220);
    content.append(&scrolled);
    let empty = label_with(&tr("dialogs.favoriteDialog.noFavorites"), &["dim-label"]);
    content.append(&empty);

    // The list refills itself after an edit or a delete (in nested dialogs),
    // so the closures inside reach it through this slot.
    let refill: Slot = Rc::new(RefCell::new(None));
    let fill: Rc<dyn Fn()> = Rc::new({
        let refill = refill.clone();
        let app = app.weak();
        let list = list.clone();
        let empty = empty.clone();
        let window = window.downgrade();
        move || {
            let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) else {
                return;
            };
            widgets::clear_list(&list);
            let favorites = app.favorites.borrow().items.clone();
            empty.set_visible(favorites.is_empty());
            list.set_visible(!favorites.is_empty());
            for favorite in favorites {
                let row = widgets::hbox(8);
                let text = widgets::vbox(2);
                text.set_hexpand(true);
                text.append(&label(&favorite.alias));
                text.append(&label_with(
                    &format!("{}:{}", favorite.ip, favorite.port),
                    &["dim-label", "caption"],
                ));
                row.append(&text);

                let send = widgets::icon_button("document-send-symbolic", &tr("sendTab.title"));
                send.connect_clicked({
                    let app = app.weak();
                    let window = window.downgrade();
                    let favorite = favorite.clone();
                    move |_| {
                        if let Some(app) = app.upgrade() {
                            app.send_to_address(
                                favorite.ip.clone(),
                                favorite.port,
                                Some(favorite.fingerprint.clone()),
                            );
                        }
                        if let Some(window) = window.upgrade() {
                            window.close();
                        }
                    }
                });
                row.append(&send);

                let edit = widgets::icon_button("document-edit-symbolic", &tr("general.edit"));
                edit.connect_clicked({
                    let app = app.weak();
                    let favorite = favorite.clone();
                    let window = window.downgrade();
                    let refill = refill.clone();
                    move |_| {
                        if let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) {
                            favorite_edit(&app, &window, Some(favorite.clone()), refill.clone());
                        }
                    }
                });
                row.append(&edit);

                let delete = widgets::icon_button("user-trash-symbolic", &tr("general.delete"));
                delete.connect_clicked({
                    let app = app.weak();
                    let favorite = favorite.clone();
                    let window = window.downgrade();
                    let refill = refill.clone();
                    move |_| {
                        let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) else {
                            return;
                        };
                        let weak = app.weak();
                        let id = favorite.id.clone();
                        let refill = refill.clone();
                        widgets::confirm(
                            &window,
                            &tr("dialogs.favoriteDeleteDialog.title"),
                            &tr_args(
                                "dialogs.favoriteDeleteDialog.content",
                                &[("name", &favorite.alias)],
                            ),
                            &tr("general.delete"),
                            move || {
                                if let Some(app) = weak.upgrade() {
                                    app.favorites
                                        .borrow_mut()
                                        .items
                                        .retain(|favorite| favorite.id != id);
                                    app.save_favorites();
                                    app.ui().send_page.refresh_devices(&app);
                                }
                                run(&refill);
                            },
                        );
                    }
                });
                row.append(&delete);
                list.append(&row);
            }
        }
    });
    *refill.borrow_mut() = Some(fill.clone());
    fill();
    // The slot holds `fill`, which holds the slot: break the cycle.
    window.connect_destroy({
        let refill = refill.clone();
        move |_| {
            refill.borrow_mut().take();
        }
    });

    let add = widgets::text_button(
        "list-add-symbolic",
        &tr("dialogs.favoriteDialog.addFavorite"),
    );
    add.connect_clicked({
        let app = app.weak();
        let window = window.downgrade();
        let refill = refill.clone();
        move |_| {
            if let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) {
                favorite_edit(&app, &window, None, refill.clone());
            }
        }
    });
    let close = gtk::Button::with_label(&tr("general.close"));
    close.connect_clicked(closer(&window));
    widgets::dialog_buttons(&content, &[&add, &close]);
    window.present();
}

/// Adds (`None`) or edits a favorite.
fn favorite_edit(app: &Rc<App>, parent: &gtk::Window, favorite: Option<Favorite>, on_saved: Slot) {
    let title = if favorite.is_some() {
        tr("general.edit")
    } else {
        tr("dialogs.favoriteEditDialog.titleAdd")
    };
    let (window, content) = widgets::dialog(parent, &title);
    let name = gtk::Entry::new();
    name.set_placeholder_text(Some(&tr("dialogs.favoriteEditDialog.auto")));
    let ip = gtk::Entry::new();
    let port = gtk::SpinButton::with_range(1.0, 65535.0, 1.0);
    port.set_value(f64::from(app.settings.borrow().port));
    if let Some(favorite) = &favorite {
        if favorite.custom_alias {
            name.set_text(&favorite.alias);
        }
        ip.set_text(&favorite.ip);
        port.set_value(f64::from(favorite.port));
    }
    content.append(&widgets::row(
        &tr("dialogs.favoriteEditDialog.name"),
        None,
        &name,
    ));
    content.append(&widgets::row(
        &tr("dialogs.favoriteEditDialog.ip"),
        None,
        &ip,
    ));
    content.append(&widgets::row(
        &tr("dialogs.favoriteEditDialog.port"),
        None,
        &port,
    ));

    let cancel = gtk::Button::with_label(&tr("general.cancel"));
    cancel.connect_clicked(closer(&window));
    let save = gtk::Button::with_label(&if favorite.is_some() {
        tr("general.save")
    } else {
        tr("general.add")
    });
    save.add_css_class("suggested-action");
    save.connect_clicked({
        let app = app.weak();
        let window = window.downgrade();
        move |_| {
            let Some(app) = app.upgrade() else {
                return;
            };
            let host = ip.text().trim().to_string();
            if host.is_empty() {
                return;
            }
            port.update();
            let alias = name.text().trim().to_string();
            let custom_alias = !alias.is_empty();
            {
                let mut favorites = app.favorites.borrow_mut();
                match &favorite {
                    Some(existing) => {
                        if let Some(entry) =
                            favorites.items.iter_mut().find(|f| f.id == existing.id)
                        {
                            entry.ip = host.clone();
                            entry.port = port.value() as u16;
                            entry.custom_alias = custom_alias;
                            if custom_alias {
                                entry.alias = alias;
                            }
                        }
                    }
                    None => favorites.items.push(Favorite {
                        id: uuid::Uuid::new_v4().to_string(),
                        fingerprint: String::new(),
                        ip: host.clone(),
                        port: port.value() as u16,
                        alias: if custom_alias { alias } else { host.clone() },
                        custom_alias,
                    }),
                }
            }
            app.save_favorites();
            app.ui().send_page.refresh_devices(&app);
            run(&on_saved);
            // A favorite added by address learns its fingerprint on the next scan.
            app.scan();
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    widgets::dialog_buttons(&content, &[&cancel, &save]);
    window.present();
}

/// Explains the send modes.
pub fn send_mode_help(app: &Rc<App>) {
    let (window, content) =
        widgets::dialog(app.window.upcast_ref(), &tr("dialogs.sendModeHelp.title"));
    for (name, text) in [
        ("sendTab.sendModes.single", "dialogs.sendModeHelp.single"),
        (
            "sendTab.sendModes.multiple",
            "dialogs.sendModeHelp.multiple",
        ),
        ("sendTab.sendModes.link", "dialogs.sendModeHelp.link"),
    ] {
        content.append(&label_with(&tr(name), &["section-title"]));
        content.append(&label(&tr(text)));
    }
    let close = gtk::Button::with_label(&tr("general.close"));
    close.connect_clicked(closer(&window));
    widgets::dialog_buttons(&content, &[&close]);
    window.present();
}
