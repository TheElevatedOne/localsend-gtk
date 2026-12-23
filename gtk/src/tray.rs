//! The tray icon (StatusNotifierItem over D-Bus, shown by Waybar, KDE,
//! GNOME with the AppIndicator extension, …).

use crate::backend::{BackendEvent, EventTx, runtime};

#[derive(Clone, Copy, Debug)]
pub enum TrayAction {
    Toggle,
    Show,
    Quit,
}

struct Tray {
    events: EventTx,
    pixmap: Vec<ksni::Icon>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::APP_ID.to_string()
    }

    fn title(&self) -> String {
        "LocalSend".to_string()
    }

    fn icon_name(&self) -> String {
        crate::APP_ID.to_string()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.pixmap.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.events.send(BackendEvent::Tray(TrayAction::Toggle));
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
            ksni::menu::StandardItem {
                label: crate::i18n::tr("tray.open"),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.events.send(BackendEvent::Tray(TrayAction::Show));
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            ksni::menu::StandardItem {
                label: crate::i18n::tr("tray.close"),
                icon_name: "application-exit".to_string(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.events.send(BackendEvent::Tray(TrayAction::Quit));
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct TrayHandle(ksni::Handle<Tray>);

impl TrayHandle {
    /// Reads the menu again (its labels follow the language).
    pub fn refresh(&self) {
        let handle = self.0.clone();
        runtime().spawn(async move {
            handle.update(|_| {}).await;
        });
    }

    /// Removes the icon.
    pub fn shutdown(self) {
        let handle = self.0;
        runtime().spawn(async move {
            handle.shutdown().await;
        });
    }
}

/// Registers the tray icon; `on_ready` receives the handle, or the reason
/// there is no tray (e.g. no StatusNotifierWatcher on the session bus).
pub fn spawn(events: EventTx, on_ready: impl FnOnce(Result<TrayHandle, String>) + 'static) {
    let tray = Tray {
        events,
        pixmap: pixmap(),
    };
    let task = runtime().spawn(async move {
        use ksni::TrayMethods;
        tray.spawn()
            .await
            .map(TrayHandle)
            .map_err(|err| err.to_string())
    });
    gtk::glib::spawn_future_local(async move {
        match task.await {
            Ok(result) => on_ready(result),
            Err(err) => on_ready(Err(err.to_string())),
        }
    });
}

/// The logo as an ARGB32 (network byte order) pixmap, for trays that do not
/// find the icon by name (e.g. when the app is not installed).
fn pixmap() -> Vec<ksni::Icon> {
    use gtk::prelude::*;
    let bytes = gtk::glib::Bytes::from_static(include_bytes!(
        "../data/icons/hicolor/32x32/apps/org.localsend.localsend_app.png"
    ));
    let Ok(texture) = gtk::gdk::Texture::from_bytes(&bytes) else {
        return Vec::new();
    };
    let (width, height) = (texture.width(), texture.height());
    let mut downloader = gtk::gdk::TextureDownloader::new(&texture);
    downloader.set_format(gtk::gdk::MemoryFormat::R8g8b8a8);
    let (rgba, stride) = downloader.download_bytes();
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let i = y * stride + x * 4;
            data.extend_from_slice(&[rgba[i + 3], rgba[i], rgba[i + 1], rgba[i + 2]]);
        }
    }
    vec![ksni::Icon {
        width,
        height,
        data,
    }]
}
