//! Small widget builders, so the pages read like their layout.

use gtk::prelude::*;

pub fn label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label
}

pub fn label_with(text: &str, classes: &[&str]) -> gtk::Label {
    let label = label(text);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub fn spacer() -> gtk::Box {
    let spacer = hbox(0);
    spacer.set_hexpand(true);
    spacer
}

pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(tooltip));
    button.set_valign(gtk::Align::Center);
    button
}

/// A button with an icon above a label, like the big pickers of the send page.
pub fn tile_button(icon: &str, text: &str) -> gtk::Button {
    let content = vbox(6);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(32);
    content.append(&image);
    content.append(&gtk::Label::new(Some(text)));
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("tile");
    button
}

/// A button with an icon before a label.
pub fn text_button(icon: &str, text: &str) -> gtk::Button {
    let content = hbox(6);
    content.append(&gtk::Image::from_icon_name(icon));
    content.append(&gtk::Label::new(Some(text)));
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button
}

/// A titled panel; returns the outer box and the panel to fill.
pub fn section(title: &str) -> (gtk::Box, gtk::Box) {
    let outer = vbox(6);
    outer.append(&label_with(title, &["section-title"]));
    let panel = vbox(0);
    panel.add_css_class("panel");
    outer.append(&panel);
    (outer, panel)
}

/// A settings row: a title (and an optional explanation) on the left, the
/// control on the right.
pub fn row(title: &str, subtitle: Option<&str>, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = hbox(12);
    row.add_css_class("row");
    let text = vbox(2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let title = label(title);
    text.append(&title);
    // Screen readers announce the control by the row's title.
    let accessible = control.upcast_ref::<gtk::Widget>();
    accessible.update_relation(&[gtk::accessible::Relation::LabelledBy(&[title.upcast_ref()])]);
    if let Some(subtitle) = subtitle {
        let subtitle = label_with(subtitle, &["dim-label", "caption"]);
        text.append(&subtitle);
        accessible.update_relation(&[gtk::accessible::Relation::DescribedBy(&[
            subtitle.upcast_ref()
        ])]);
    }
    row.append(&text);
    control.set_valign(gtk::Align::Center);
    row.append(control);
    row
}

pub fn switch_row(title: &str, subtitle: Option<&str>, active: bool) -> (gtk::Box, gtk::Switch) {
    let switch = gtk::Switch::new();
    switch.set_active(active);
    (row(title, subtitle, &switch), switch)
}

pub fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

pub fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_child(Some(child));
    scrolled.set_vexpand(true);
    scrolled
}

/// The header of a pushed page: a back button and the title.
pub fn page_header(title: &str) -> (gtk::Box, gtk::Button, gtk::Label) {
    let header = hbox(12);
    header.add_css_class("page-header");
    let back = icon_button("go-previous-symbolic", &crate::i18n::tr("gtk.back"));
    header.append(&back);
    let title = label_with(title, &["title-2"]);
    title.set_hexpand(true);
    header.append(&title);
    (header, back, title)
}

/// An icon for a device type.
pub fn device_icon(device_type: Option<&localsend::model::discovery::DeviceType>) -> &'static str {
    use localsend::model::discovery::DeviceType;
    match device_type {
        Some(DeviceType::Mobile) => "phone-symbolic",
        Some(DeviceType::Web) => "web-browser-symbolic",
        Some(DeviceType::Headless) => "utilities-terminal-symbolic",
        Some(DeviceType::Server) => "network-server-symbolic",
        _ => "computer-symbolic",
    }
}

/// A modal window for a dialog. Without decorations; Escape closes it.
pub fn dialog(parent: &gtk::Window, title: &str) -> (gtk::Window, gtk::Box) {
    let window = gtk::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_decorated(false);
    window.set_title(Some(title));
    window.set_default_width(420);
    window.add_css_class("localsend");
    window.add_css_class("dialog-window");
    let content = vbox(12);
    content.add_css_class("dialog-content");
    content.append(&label_with(title, &["title-3"]));
    window.set_child(Some(&content));

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed({
        let window = window.downgrade();
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        }
    });
    window.add_controller(keys);
    (window, content)
}

/// The button row at the bottom of a dialog.
pub fn dialog_buttons(content: &gtk::Box, buttons: &[&gtk::Button]) {
    let row = hbox(6);
    row.set_halign(gtk::Align::End);
    row.set_margin_top(6);
    for button in buttons {
        row.append(*button);
    }
    content.append(&row);
}

/// A simple message box with a Close button.
pub fn message(parent: &gtk::Window, title: &str, text: &str) {
    let (window, content) = dialog(parent, title);
    content.append(&label(text));
    let close = gtk::Button::with_label(&crate::i18n::tr("general.close"));
    close.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    dialog_buttons(&content, &[&close]);
    window.present();
}

/// Asks a yes/no question; `on_confirm` runs on "confirm".
pub fn confirm(
    parent: &gtk::Window,
    title: &str,
    text: &str,
    confirm_label: &str,
    on_confirm: impl Fn() + 'static,
) {
    let (window, content) = dialog(parent, title);
    content.append(&label(text));
    let cancel = gtk::Button::with_label(&crate::i18n::tr("general.cancel"));
    let confirm = gtk::Button::with_label(confirm_label);
    confirm.add_css_class("suggested-action");
    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    confirm.connect_clicked({
        let window = window.downgrade();
        move |_| {
            on_confirm();
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    dialog_buttons(&content, &[&cancel, &confirm]);
    window.present();
}

/// Asks for one line of text; `on_done` receives the entered text.
pub fn prompt(
    parent: &gtk::Window,
    title: &str,
    text: Option<&str>,
    initial: &str,
    on_done: impl Fn(String) + 'static,
) -> gtk::Entry {
    let (window, content) = dialog(parent, title);
    if let Some(text) = text {
        content.append(&label(text));
    }
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    entry.set_activates_default(true);
    content.append(&entry);
    let cancel = gtk::Button::with_label(&crate::i18n::tr("general.cancel"));
    let ok = gtk::Button::with_label(&crate::i18n::tr("general.confirm"));
    ok.add_css_class("suggested-action");
    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    let on_done = std::rc::Rc::new(on_done);
    let submit = {
        let window = window.downgrade();
        let entry = entry.downgrade();
        let on_done = on_done.clone();
        move || {
            let (Some(window), Some(entry)) = (window.upgrade(), entry.upgrade()) else {
                return;
            };
            on_done(entry.text().to_string());
            window.close();
        }
    };
    ok.connect_clicked({
        let submit = submit.clone();
        move |_| submit()
    });
    entry.connect_activate(move |_| submit());
    dialog_buttons(&content, &[&cancel, &ok]);
    window.present();
    entry.grab_focus();
    entry
}

/// A pushed page: a header with a back button above scrolled content.
/// Returns the page, its header (for more buttons) and the content box.
pub fn sub_page(app: &std::rc::Weak<super::App>, title: &str) -> (gtk::Box, gtk::Box, gtk::Box) {
    let root = vbox(8);
    root.add_css_class("page");
    let (header, back, _) = page_header(title);
    back.connect_clicked({
        let app = app.clone();
        move |_| {
            if let Some(app) = app.upgrade() {
                app.go_back();
            }
        }
    });
    root.append(&header);
    let content = vbox(6);
    root.append(&scrolled(&content));
    (root, header, content)
}

/// A row of a panel that opens something: an icon, a title, a value and an
/// arrow. Returns the button and the value label.
pub fn nav_row(icon: &str, title: &str) -> (gtk::Button, gtk::Label) {
    let content = hbox(12);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(20);
    content.append(&image);
    let title_label = label(title);
    title_label.set_hexpand(true);
    content.append(&title_label);
    let value = label_with("", &["dim-label"]);
    value.set_wrap(false);
    value.set_ellipsize(gtk::pango::EllipsizeMode::End);
    content.append(&value);
    content.append(&gtk::Image::from_icon_name("go-next-symbolic"));
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("nav-row");
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    (button, value)
}
