//! About LocalSend, and the changelog.

use super::widgets::{self, label, label_with};
use super::{App, Page, credits};
use crate::i18n::{self, tr, tr_list};
use gtk::glib;
use gtk::prelude::*;
use std::rc::Weak;

pub struct AboutPage {
    pub root: gtk::Box,
    pub changelog: gtk::Box,
}

/// `Name (@login)` and `@login` with the login linked to GitHub.
fn person(text: &str) -> String {
    let escaped = glib::markup_escape_text(text).to_string();
    let Some(at) = text.find('@') else {
        return escaped;
    };
    let login: String = text[at + 1..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if login.is_empty() {
        return escaped;
    }
    escaped.replacen(
        &format!("@{login}"),
        &format!("<a href=\"https://github.com/{login}\">@{login}</a>"),
        1,
    )
}

fn people(names: &[&str]) -> gtk::Label {
    let text = label("");
    text.set_markup(
        &names
            .iter()
            .map(|name| person(name))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    text
}

/// A table of a group (a distribution, a language) and its people.
fn grouped(groups: &[(String, &[&str])]) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.set_column_spacing(18);
    grid.set_row_spacing(6);
    for (row, (group, names)) in groups.iter().enumerate() {
        let name = label(group);
        name.set_valign(gtk::Align::Start);
        grid.attach(&name, 0, row as i32, 1, 1);
        grid.attach(&people(names), 1, row as i32, 1, 1);
    }
    grid
}

impl AboutPage {
    pub fn new(app: &Weak<App>) -> Self {
        let (root, _, content) = widgets::sub_page(app, &tr("aboutPage.title"));
        content.set_spacing(10);

        let logo = gtk::Image::from_paintable(Some(&super::logo_texture()));
        logo.set_pixel_size(128);
        content.append(&logo);
        let name = label_with("LocalSend", &["title-1"]);
        name.set_xalign(0.5);
        content.append(&name);
        let version = label_with(
            &format!(
                "{} {}",
                tr("deviceDetailsPage.info.version"),
                env!("CARGO_PKG_VERSION")
            ),
            &["dim-label"],
        );
        version.set_xalign(0.5);
        content.append(&version);
        for paragraph in tr_list("aboutPage.description") {
            content.append(&label(&paragraph));
        }
        content.append(&label_with(&tr("gtk.about.fork"), &["dim-label"]));

        let title = |key: &str| {
            let title = label_with(&tr(key), &["section-title"]);
            title.set_margin_top(6);
            title
        };
        content.append(&title("aboutPage.author"));
        content.append(&people(&["Tien Do Nam (@Tienisto)"]));
        content.append(&title("aboutPage.contributors"));
        content.append(&people(credits::CONTRIBUTORS));
        content.append(&title("aboutPage.packagers"));
        let packagers: Vec<(String, &[&str])> = credits::PACKAGERS
            .iter()
            .map(|(channel, names)| (channel.to_string(), *names))
            .collect();
        content.append(&grouped(&packagers));
        content.append(&title("aboutPage.translators"));
        let translators: Vec<(String, &[&str])> = credits::TRANSLATORS
            .iter()
            .map(|(code, names)| {
                let language = i18n::LOCALES
                    .iter()
                    .find(|(known, _)| known == code)
                    .map_or(*code, |(_, name)| *name);
                (language.to_string(), *names)
            })
            .collect();
        content.append(&grouped(&translators));

        let links = gtk::FlowBox::new();
        links.set_selection_mode(gtk::SelectionMode::None);
        links.set_margin_top(12);
        links.set_max_children_per_line(4);
        for (text, uri) in [
            ("Homepage", "https://localsend.org"),
            (
                "Source Code (Github)",
                "https://github.com/localsend/localsend",
            ),
            (
                "Source Code (LocalSend GTK)",
                "https://github.com/TheElevatedOne/localsend-gtk",
            ),
            (
                "Apache License 2.0",
                "https://www.apache.org/licenses/LICENSE-2.0",
            ),
        ] {
            let button = gtk::Button::with_label(text);
            button.connect_clicked({
                let app = app.clone();
                move |_| {
                    if let Some(app) = app.upgrade() {
                        app.open_uri(uri);
                    }
                }
            });
            links.insert(&button, -1);
        }
        for (text, page) in [
            (tr("changelogPage.title"), Page::Changelog),
            (tr("gtk.settings.debugging"), Page::Debug),
        ] {
            let button = gtk::Button::with_label(&text);
            button.connect_clicked({
                let app = app.clone();
                move |_| {
                    if let Some(app) = app.upgrade() {
                        app.show_page(page);
                    }
                }
            });
            links.insert(&button, -1);
        }
        content.append(&links);

        // The changelog: the headings of CHANGELOG.md as titles.
        let (changelog, _, content) = widgets::sub_page(app, &tr("changelogPage.title"));
        let mut paragraph = String::new();
        let flush = |paragraph: &mut String, content: &gtk::Box| {
            let text = paragraph.trim_matches('\n');
            if !text.is_empty() {
                let text = label(text);
                text.set_selectable(true);
                content.append(&text);
            }
            paragraph.clear();
        };
        for line in include_str!("../../../CHANGELOG.md").lines() {
            match line.strip_prefix("## ") {
                Some(heading) => {
                    flush(&mut paragraph, &content);
                    let heading = label_with(heading, &["title-3"]);
                    heading.set_margin_top(12);
                    content.append(&heading);
                }
                None => {
                    paragraph.push_str(line);
                    paragraph.push('\n');
                }
            }
        }
        flush(&mut paragraph, &content);

        Self { root, changelog }
    }
}

/// "What's new" for someone coming from an older version of the upstream
/// app: the news that version would have shown.
pub fn whats_new(app: &App) {
    let changes = tr_list("whatsNewPage.changes.v1_18_0.changes");
    if changes.is_empty() {
        return;
    }
    let title = i18n::tr_args("whatsNewPage.title", &[("version", "1.18.0")]);
    let text = changes
        .iter()
        .map(|change| format!("- {change}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    widgets::message(app.window.upcast_ref(), &title, &text);
}
