//! Verify: both devices show the same icons (or text) when nobody sits
//! between them.

use super::App;
use super::widgets::{self, label, label_with};
use crate::i18n::tr;
use crate::util;
use gtk::prelude::*;
use include_dir::{Dir, include_dir};
use std::rc::Weak;

/// The icons of the upstream app's alphabet (Material Icons, Apache-2.0),
/// with `alphabet.txt` giving their order.
static ICONS: Dir = include_dir!("$CARGO_MANIFEST_DIR/data/verify-icons");

fn alphabet() -> Vec<&'static str> {
    ICONS
        .get_file("alphabet.txt")
        .and_then(|file| file.contents_utf8())
        .map(|text| text.lines().filter(|line| !line.is_empty()).collect())
        .unwrap_or_default()
}

/// An icon of the alphabet in the given color.
fn icon(name: &str, color: &gtk::gdk::RGBA) -> Option<gtk::gdk::Texture> {
    let svg = ICONS
        .get_file(format!("{name}.svg"))?
        .contents_utf8()?
        .replacen(
            "<svg ",
            &format!(
                "<svg fill=\"#{:02x}{:02x}{:02x}\" ",
                (color.red() * 255.0) as u8,
                (color.green() * 255.0) as u8,
                (color.blue() * 255.0) as u8
            ),
            1,
        );
    let stream = gtk::gio::MemoryInputStream::from_bytes(&gtk::glib::Bytes::from_owned(svg));
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_stream_at_scale(
        &stream,
        96,
        96,
        true,
        gtk::gio::Cancellable::NONE,
    )
    .ok()?;
    Some(gtk::gdk::Texture::for_pixbuf(&pixbuf))
}

pub struct VerifyPage {
    pub root: gtk::Box,
    stack: gtk::Stack,
    grid: gtk::Grid,
    text: gtk::Label,
}

impl VerifyPage {
    pub fn new(app: &Weak<App>) -> Self {
        let (root, _, content) = widgets::sub_page(app, &tr("verifyPage.title"));
        content.set_spacing(18);

        let modes = widgets::hbox(0);
        modes.add_css_class("linked");
        modes.set_halign(gtk::Align::Center);
        let icons = gtk::ToggleButton::with_label(&tr("verifyPage.icons"));
        let text_mode = gtk::ToggleButton::with_label(&tr("verifyPage.text"));
        text_mode.set_group(Some(&icons));
        icons.set_active(true);
        modes.append(&icons);
        modes.append(&text_mode);
        content.append(&modes);

        let stack = gtk::Stack::new();
        stack.set_halign(gtk::Align::Center);
        let grid = gtk::Grid::new();
        grid.set_row_spacing(12);
        grid.set_column_spacing(12);
        stack.add_named(&grid, Some("icons"));
        let text = label_with("", &["monospace"]);
        text.set_selectable(true);
        text.set_max_width_chars(32);
        text.set_wrap_mode(gtk::pango::WrapMode::Char);
        stack.add_named(&text, Some("text"));
        content.append(&stack);
        icons.connect_toggled({
            let stack = stack.clone();
            move |button| {
                stack.set_visible_child_name(if button.is_active() { "icons" } else { "text" });
            }
        });

        let question = label(&tr("verifyPage.question"));
        question.add_css_class("dim-label");
        question.set_xalign(0.5);
        question.set_justify(gtk::Justification::Center);
        content.append(&question);
        Self {
            root,
            stack,
            grid,
            text,
        }
    }

    pub fn refresh(&self, app: &App) {
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        let Some(peer) = app.verify_with.borrow().clone() else {
            self.text.set_text("");
            return;
        };
        let alphabet = alphabet();
        let (combined, digits) =
            util::verification(&app.identity.fingerprint, &peer, alphabet.len());
        self.text.set_text(&combined);
        let color = self.stack.color();
        for (index, digit) in digits.iter().enumerate() {
            let Some(name) = alphabet.get(*digit) else {
                continue;
            };
            let image = gtk::Image::new();
            image.set_pixel_size(48);
            match icon(name, &color) {
                Some(texture) => image.set_paintable(Some(&texture)),
                None => image.set_icon_name(Some("image-missing-symbolic")),
            }
            // The name helps when comparing out loud.
            image.set_tooltip_text(Some(&name.replace('_', " ")));
            image.update_property(&[gtk::accessible::Property::Label(&name.replace('_', " "))]);
            self.grid
                .attach(&image, (index % 4) as i32, (index / 4) as i32, 1, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_of_the_alphabet_is_embedded() {
        let alphabet = alphabet();
        assert_eq!(alphabet.len(), 260);
        for name in alphabet {
            assert!(ICONS.get_file(format!("{name}.svg")).is_some(), "{name}");
        }
    }
}
