//! The window and the application state. All of it lives on the GTK main
//! thread; the network side reports through [`BackendEvent`]s.

mod about_page;
mod credits;
mod debug_page;
pub mod demo;
mod device_page;
mod dialogs;
mod history_page;
mod progress_page;
mod receive_page;
mod request_page;
mod send_page;
mod settings_page;
pub mod transfer;
mod troubleshoot_page;
mod verify_page;
mod web_page;
pub mod widgets;

use crate::backend::files::{self, FileSource, Item};
use crate::backend::send::{self, SendCancel, SendEvent, SendJob, SendOutcome, SendTarget};
use crate::backend::{BackendEvent, EventTx, NetConfig, Network, WebShare, runtime};
use crate::config::{QuickSave, SendMode, Settings};
use crate::i18n::{tr, tr_args, tr_list, tr_plural};
use crate::identity::Identity;
use crate::store::{Favorite, HistoryEntry, JsonList, now_unix};
use crate::tray::{TrayAction, TrayHandle};
use crate::util;
pub use debug_page::LogKind;
use gtk::prelude::*;
use gtk::{gio, glib};
use localsend::discovery::{
    DeviceChannel, DiscoveredDevice, DiscoveryEvent, HttpChannel, StatefulDevice,
};
use localsend::http::dto_v2::RegisterDtoV2;
use localsend::http::server::common::save::FileUploadTarget;
use localsend::http::server::v2::{PrepareUploadDecisionV2, ServerEventV2, SessionEndReasonV2};
use localsend::http::server::web::WebDownloadEvent;
use localsend::model::discovery::{DeviceType, PROTOCOL_VERSION_V2, ProtocolType};
use localsend::model::transfer::{FileContent, FileDto};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use transfer::{Direction, FileState, Phase, Transfer, TransferFile};

#[derive(Clone, Debug)]
pub enum ServerState {
    Starting,
    Running {
        port: u16,
        https: bool,
        addresses: Vec<SocketAddr>,
    },
    Failed(String),
    Stopped,
}

/// An incoming request waiting for Accept/Decline.
pub struct PendingReceive {
    pub session_id: String,
    pub alias: String,
    pub info: RegisterDtoV2,
    pub sender: SendTarget,
    pub files: Vec<FileDto>,
    /// The files to accept, by ID, with the name each is saved under.
    pub names: HashMap<String, String>,
    /// Where to save this request's files, when not the usual folder.
    pub destination: Option<PathBuf>,
    pub decision_tx: oneshot::Sender<PrepareUploadDecisionV2>,
}

impl PendingReceive {
    pub fn destination_dir(&self, app: &App) -> PathBuf {
        self.destination
            .clone()
            .unwrap_or_else(|| app.settings.borrow().destination_dir())
    }

    /// Every offered file, under its original name.
    pub fn reset_names(&mut self) {
        self.names = self
            .files
            .iter()
            .map(|file| (file.id.clone(), file.file_name.clone()))
            .collect();
    }

    /// Names the chosen files `prefix1`, `prefix2`, … in the order they are
    /// listed, or sorted by their current names first.
    pub fn name_by_counter(&mut self, prefix: &str, pad_zero: bool, sort_first: bool) {
        let mut chosen: Vec<(String, String)> = self
            .files
            .iter()
            .filter_map(|file| Some((file.id.clone(), self.names.get(&file.id)?.clone())))
            .collect();
        if sort_first {
            chosen.sort_by(|a, b| a.1.cmp(&b.1));
        }
        let width = match pad_zero {
            true => chosen.len().to_string().len(),
            false => 1,
        };
        for (index, (id, name)) in chosen.into_iter().enumerate() {
            let base = format!("{prefix}{:0width$}", index + 1);
            self.names.insert(id, util::with_base_name(&name, &base));
        }
    }

    pub fn name_at_random(&mut self) {
        for name in self.names.values_mut() {
            *name = util::with_base_name(name, &uuid::Uuid::new_v4().to_string());
        }
    }
}

/// A received message, shown on the request page.
pub struct ReceivedMessage {
    pub alias: String,
    pub info: RegisterDtoV2,
    pub host: String,
    pub text: String,
}

pub enum WebRequestState {
    Pending(oneshot::Sender<bool>),
    Accepted,
    Declined,
}

pub struct WebRequest {
    pub session_id: String,
    pub ip: String,
    pub user_agent: Option<String>,
    pub state: WebRequestState,
}

pub enum WebState {
    Off,
    /// "Share via link": browsers download the selection.
    Share {
        files: HashMap<String, FileDto>,
        sources: HashMap<String, FileSource>,
        pin: Option<String>,
        requests: Vec<WebRequest>,
    },
    /// "Receive via link": browsers upload to this device.
    Receive,
}

impl WebState {
    pub fn is_on(&self) -> bool {
        !matches!(self, WebState::Off)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Receive,
    Send,
    Settings,
    SettingsGeneral,
    SettingsReceive,
    SettingsSend,
    SettingsNetwork,
    SettingsOther,
    Interfaces,
    History,
    Request,
    Options,
    Progress,
    Web,
    About,
    Changelog,
    Device,
    Verify,
    Troubleshoot,
    Debug,
    Logs,
}

impl Page {
    fn name(self) -> &'static str {
        match self {
            Page::Receive => "receive",
            Page::Send => "send",
            Page::Settings => "settings",
            Page::SettingsGeneral => "settings-general",
            Page::SettingsReceive => "settings-receive",
            Page::SettingsSend => "settings-send",
            Page::SettingsNetwork => "settings-network",
            Page::SettingsOther => "settings-other",
            Page::Interfaces => "interfaces",
            Page::History => "history",
            Page::Request => "request",
            Page::Options => "options",
            Page::Progress => "progress",
            Page::Web => "web",
            Page::About => "about",
            Page::Changelog => "changelog",
            Page::Device => "device",
            Page::Verify => "verify",
            Page::Troubleshoot => "troubleshoot",
            Page::Debug => "debug",
            Page::Logs => "logs",
        }
    }

    /// The pages of the navigation rail; the others are pushed on top.
    fn is_tab(self) -> bool {
        matches!(self, Page::Receive | Page::Send | Page::Settings)
    }
}

pub struct Startup {
    pub dir: PathBuf,
    pub settings: Settings,
    pub identity: Identity,
    pub favorites: JsonList<Favorite>,
    pub history: JsonList<HistoryEntry>,
    /// Problems worth telling the user about once the window is up.
    pub warnings: Vec<String>,
    /// Show the news of 1.18 (the preferences came from an older version).
    pub whats_new: bool,
    /// No server, no discovery (screenshots).
    pub offline: bool,
}

pub struct App {
    pub application: gtk::Application,
    pub window: gtk::ApplicationWindow,
    pub dir: PathBuf,
    pub offline: bool,
    pub identity: Identity,
    pub settings: RefCell<Settings>,
    /// The settings the running server was started with.
    pub applied: RefCell<Settings>,
    pub favorites: RefCell<JsonList<Favorite>>,
    pub history: RefCell<JsonList<HistoryEntry>>,
    pub network: Network,
    pub events: EventTx,

    pub server: RefCell<ServerState>,
    pub multicast_error: RefCell<Option<String>>,
    pub web: RefCell<WebState>,
    pub selection: RefCell<Vec<Item>>,
    pub scanning: Cell<bool>,
    pub pending: RefCell<Option<PendingReceive>>,
    pub message: RefCell<Option<ReceivedMessage>>,
    pub transfers: RefCell<BTreeMap<u64, Transfer>>,
    pub receive_id: Cell<Option<u64>>,
    /// Multiple-recipients mode: the last transfer per device fingerprint.
    pub device_transfers: RefCell<HashMap<String, u64>>,
    pub shown_transfer: Cell<Option<u64>>,
    /// The device of the details page, as last seen.
    pub shown_device: RefCell<Option<StatefulDevice>>,
    /// The fingerprint the verify page compares with.
    pub verify_with: RefCell<Option<String>>,
    /// The log the log page shows.
    pub log_kind: Cell<LogKind>,
    /// The discovery log and the HTTP log, oldest first.
    logs: RefCell<[VecDeque<(i64, String)>; 2]>,
    /// The devices shown in offline (screenshot) mode.
    pub demo_devices: RefCell<Vec<StatefulDevice>>,
    next_id: Cell<u64>,
    started_once: Cell<bool>,
    /// Receive settings changed during a transfer; the server restarts with
    /// them once it is over.
    apply_when_idle: Cell<bool>,
    /// When the discovery was last restarted after its sockets failed.
    multicast_restarted: Cell<Option<std::time::Instant>>,

    /// The pages; replaced as a whole when the language changes.
    pages: RefCell<Rc<Pages>>,
    overlay: gtk::Overlay,
    toast: gtk::Revealer,
    toast_label: gtk::Label,
    toast_timeout: RefCell<Option<glib::SourceId>>,
    /// The pages to return to, the tab first.
    back: RefCell<Vec<Page>>,
    tab: Cell<Page>,
    current: Cell<Page>,

    tray: RefCell<Option<TrayHandle>>,
    /// A tray registration is in flight.
    tray_pending: Cell<bool>,
    quitting: Cell<bool>,
    me: Weak<App>,
    _hold: gio::ApplicationHoldGuard,
}

/// Every page of the window, with the navigation rail.
pub struct Pages {
    root: gtk::Box,
    stack: gtk::Stack,
    nav: Vec<(Page, gtk::ToggleButton)>,
    pub receive_page: receive_page::ReceivePage,
    pub send_page: send_page::SendPage,
    pub settings_page: settings_page::SettingsPage,
    pub history_page: history_page::HistoryPage,
    pub request_page: request_page::RequestPage,
    pub progress_page: progress_page::ProgressPage,
    pub web_page: web_page::WebPage,
    pub device_page: device_page::DevicePage,
    pub verify_page: verify_page::VerifyPage,
    pub troubleshoot_page: troubleshoot_page::TroubleshootPage,
    pub debug_page: debug_page::DebugPage,
}

impl Pages {
    fn build(
        weak: &Weak<App>,
        settings: &Settings,
        identity: &Identity,
        dir: &std::path::Path,
    ) -> Self {
        gtk::Widget::set_default_direction(match crate::i18n::is_right_to_left() {
            true => gtk::TextDirection::Rtl,
            false => gtk::TextDirection::Ltr,
        });
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        let receive_page = receive_page::ReceivePage::new(weak);
        let send_page = send_page::SendPage::new(weak);
        let settings_page = settings_page::SettingsPage::new(weak, settings);
        let history_page = history_page::HistoryPage::new(weak);
        let request_page = request_page::RequestPage::new(weak);
        let progress_page = progress_page::ProgressPage::new(weak);
        let web_page = web_page::WebPage::new(weak);
        let about_page = about_page::AboutPage::new(weak);
        let device_page = device_page::DevicePage::new(weak);
        let verify_page = verify_page::VerifyPage::new(weak);
        let troubleshoot_page = troubleshoot_page::TroubleshootPage::new(weak);
        let debug_page = debug_page::DebugPage::new(weak, identity, dir);
        for (page, widget) in [
            (
                Page::Receive,
                receive_page.root.clone().upcast::<gtk::Widget>(),
            ),
            (Page::Send, send_page.root.clone().upcast()),
            (Page::Settings, settings_page.root.clone().upcast()),
            (
                Page::SettingsGeneral,
                settings_page.general.clone().upcast(),
            ),
            (
                Page::SettingsReceive,
                settings_page.receive.clone().upcast(),
            ),
            (Page::SettingsSend, settings_page.send.clone().upcast()),
            (
                Page::SettingsNetwork,
                settings_page.network.clone().upcast(),
            ),
            (Page::SettingsOther, settings_page.other.clone().upcast()),
            (Page::Interfaces, settings_page.interfaces.clone().upcast()),
            (Page::History, history_page.root.clone().upcast()),
            (Page::Request, request_page.root.clone().upcast()),
            (Page::Options, request_page.options.clone().upcast()),
            (Page::Progress, progress_page.root.clone().upcast()),
            (Page::Web, web_page.root.clone().upcast()),
            (Page::About, about_page.root.clone().upcast()),
            (Page::Changelog, about_page.changelog.clone().upcast()),
            (Page::Device, device_page.root.clone().upcast()),
            (Page::Verify, verify_page.root.clone().upcast()),
            (Page::Troubleshoot, troubleshoot_page.root.clone().upcast()),
            (Page::Debug, debug_page.root.clone().upcast()),
            (Page::Logs, debug_page.logs.clone().upcast()),
        ] {
            stack.add_named(&widget, Some(page.name()));
        }

        // Navigation rail, like the desktop layout of the other apps.
        let sidebar = widgets::vbox(4);
        sidebar.add_css_class("sidebar");
        let logo = gtk::Image::from_paintable(Some(&logo_texture()));
        logo.set_pixel_size(48);
        logo.set_margin_top(6);
        sidebar.append(&logo);
        let name = gtk::Label::new(Some("LocalSend"));
        name.add_css_class("app-name");
        sidebar.append(&name);
        let mut nav: Vec<(Page, gtk::ToggleButton)> = Vec::new();
        for (page, icon, text) in [
            (
                Page::Receive,
                "network-wireless-symbolic",
                tr("receiveTab.title"),
            ),
            (Page::Send, "document-send-symbolic", tr("sendTab.title")),
            (
                Page::Settings,
                "emblem-system-symbolic",
                tr("settingsTab.title"),
            ),
        ] {
            let text = text.as_str();
            let content = widgets::vbox(4);
            let image = gtk::Image::from_icon_name(icon);
            image.set_pixel_size(22);
            content.append(&image);
            content.append(&gtk::Label::new(Some(text)));
            let button = gtk::ToggleButton::new();
            button.set_child(Some(&content));
            button.add_css_class("nav-button");
            button.update_property(&[gtk::accessible::Property::Label(text)]);
            if let Some((_, first)) = nav.first() {
                button.set_group(Some(first));
            }
            button.connect_clicked({
                let weak = weak.clone();
                move |button| {
                    if !button.is_active() {
                        return;
                    }
                    if let Some(app) = weak.upgrade() {
                        app.show_page(page);
                    }
                }
            });
            sidebar.append(&button);
            nav.push((page, button));
        }

        let layout = widgets::hbox(0);
        layout.append(&sidebar);
        layout.append(&stack);

        Pages {
            root: layout,
            stack,
            nav,
            receive_page,
            send_page,
            settings_page,
            history_page,
            request_page,
            progress_page,
            web_page,
            device_page,
            verify_page,
            troubleshoot_page,
            debug_page,
        }
    }
}

impl App {
    pub fn new(application: &gtk::Application, startup: Startup) -> Rc<Self> {
        let (events, mut events_rx) = mpsc::unbounded_channel::<BackendEvent>();
        let network = Network::new(events.clone());

        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .title("LocalSend")
            .decorated(false)
            .build();
        window.add_css_class("localsend");
        let saved = &startup.settings;
        let (width, height) = match saved.save_window_size && !startup.offline {
            true => (saved.window_width.max(480), saved.window_height.max(360)),
            false => crate::config::DEFAULT_WINDOW_SIZE,
        };
        window.set_default_size(width, height);
        if saved.save_window_size && saved.window_maximized && !startup.offline {
            window.maximize();
        }

        let app = Rc::new_cyclic(|weak: &Weak<App>| {
            crate::i18n::set_locale(startup.settings.locale.as_deref());
            let pages = Pages::build(weak, &startup.settings, &startup.identity, &startup.dir);

            let toast_label = gtk::Label::new(None);
            toast_label.set_wrap(true);
            toast_label.add_css_class("toast");
            let toast = gtk::Revealer::new();
            toast.set_transition_type(gtk::RevealerTransitionType::SlideUp);
            toast.set_child(Some(&toast_label));
            toast.set_halign(gtk::Align::Center);
            toast.set_valign(gtk::Align::End);
            toast.set_can_target(false);
            let overlay = gtk::Overlay::new();
            overlay.set_child(Some(&pages.root));
            overlay.add_overlay(&toast);
            window.set_child(Some(&overlay));

            App {
                application: application.clone(),
                window: window.clone(),
                dir: startup.dir,
                offline: startup.offline,
                identity: startup.identity,
                applied: RefCell::new(startup.settings.clone()),
                settings: RefCell::new(startup.settings),
                favorites: RefCell::new(startup.favorites),
                history: RefCell::new(startup.history),
                network,
                events,
                server: RefCell::new(ServerState::Stopped),
                multicast_error: RefCell::new(None),
                web: RefCell::new(WebState::Off),
                selection: RefCell::new(Vec::new()),
                scanning: Cell::new(false),
                pending: RefCell::new(None),
                message: RefCell::new(None),
                transfers: RefCell::new(BTreeMap::new()),
                receive_id: Cell::new(None),
                device_transfers: RefCell::new(HashMap::new()),
                shown_transfer: Cell::new(None),
                shown_device: RefCell::new(None),
                verify_with: RefCell::new(None),
                log_kind: Cell::new(LogKind::Discovery),
                logs: RefCell::new([VecDeque::new(), VecDeque::new()]),
                demo_devices: RefCell::new(Vec::new()),
                next_id: Cell::new(1),
                started_once: Cell::new(false),
                apply_when_idle: Cell::new(false),
                multicast_restarted: Cell::new(None),
                pages: RefCell::new(Rc::new(pages)),
                overlay,
                toast,
                toast_label,
                toast_timeout: RefCell::new(None),
                back: RefCell::new(Vec::new()),
                tab: Cell::new(Page::Receive),
                current: Cell::new(Page::Receive),
                tray: RefCell::new(None),
                tray_pending: Cell::new(false),
                quitting: Cell::new(false),
                me: weak.clone(),
                _hold: application.hold(),
            }
        });

        glib::spawn_future_local({
            let weak = Rc::downgrade(&app);
            async move {
                while let Some(event) = events_rx.recv().await {
                    let Some(app) = weak.upgrade() else {
                        break;
                    };
                    app.handle_event(event);
                }
            }
        });

        app.window.connect_close_request({
            let weak = Rc::downgrade(&app);
            move |_| {
                if let Some(app) = weak.upgrade() {
                    app.close_window();
                }
                glib::Propagation::Stop
            }
        });

        // Drop files anywhere to add them to the selection.
        let drop = gtk::DropTarget::new(
            gtk::gdk::FileList::static_type(),
            gtk::gdk::DragAction::COPY,
        );
        drop.connect_drop({
            let weak = Rc::downgrade(&app);
            move |_, value, _, _| {
                let (Some(app), Ok(list)) = (weak.upgrade(), value.get::<gtk::gdk::FileList>())
                else {
                    return false;
                };
                let paths: Vec<PathBuf> =
                    list.files().iter().filter_map(|file| file.path()).collect();
                app.add_paths(paths);
                true
            }
        });
        app.window.add_controller(drop);

        // Ctrl+V on the send page pastes like the "Paste" button, Ctrl+Q
        // quits, Escape leaves a pushed page.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Bubble);
        keys.connect_key_pressed({
            let weak = Rc::downgrade(&app);
            move |_, key, _, modifiers| {
                let Some(app) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let control = modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK);
                let paste = control && (key == gtk::gdk::Key::v || key == gtk::gdk::Key::V);
                if paste && app.current.get() == Page::Send {
                    app.paste();
                    return glib::Propagation::Stop;
                }
                if control && (key == gtk::gdk::Key::q || key == gtk::gdk::Key::Q) {
                    app.quit();
                    return glib::Propagation::Stop;
                }
                if key == gtk::gdk::Key::Escape && app.escape() {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        app.window.add_controller(keys);

        // Progress bars follow the byte counters of the running transfers.
        glib::timeout_add_local(Duration::from_millis(250), {
            let weak = Rc::downgrade(&app);
            move || {
                let Some(app) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if app.apply_when_idle.get() && !app.receiving() {
                    app.apply_when_idle.set(false);
                    app.apply_receive_settings();
                }
                let active = app.transfers.borrow().values().any(Transfer::is_active);
                if active {
                    if app.current.get() == Page::Progress {
                        app.ui().progress_page.refresh(&app);
                    }
                    app.ui().send_page.tick(&app);
                }
                glib::ControlFlow::Continue
            }
        });

        app.show_page(Page::Receive);
        app.refresh_all();
        for warning in startup.warnings {
            widgets::message(app.window.upcast_ref(), "LocalSend", &warning);
        }
        if startup.whats_new && !app.offline {
            about_page::whats_new(&app);
        }
        app.update_tray();
        app.start_network();
        app
    }

    // ----- navigation ------------------------------------------------------

    /// The current pages. Cloned out, so no borrow is held while a page
    /// refreshes.
    pub fn ui(&self) -> Rc<Pages> {
        self.pages.borrow().clone()
    }

    /// Shows a tab, or pushes a page on top of the current one.
    pub fn show_page(&self, page: Page) {
        let current = self.current.get();
        if page.is_tab() {
            self.back.borrow_mut().clear();
        } else if current != page {
            let mut back = self.back.borrow_mut();
            if page == Page::Progress {
                // An answered request is not a page to return to.
                back.retain(|page| !matches!(page, Page::Request | Page::Options));
            }
            if let Some(at) = back.iter().position(|known| *known == page) {
                back.truncate(at);
            } else if current != Page::Progress
                && !(page == Page::Progress && matches!(current, Page::Request | Page::Options))
            {
                back.push(current);
            }
        }
        self.set_page(page);
    }

    fn set_page(&self, page: Page) {
        let ui = self.ui();
        if page.is_tab() {
            self.tab.set(page);
        }
        self.current.set(page);
        ui.stack.set_visible_child_name(page.name());
        for (nav_page, button) in &ui.nav {
            if *nav_page == page && !button.is_active() {
                button.set_active(true);
            }
        }
        match page {
            Page::History => ui.history_page.refresh(self),
            Page::Progress => ui.progress_page.refresh(self),
            Page::Send => ui.send_page.refresh(self),
            Page::Receive => ui.receive_page.refresh(self),
            Page::Web => ui.web_page.refresh(self),
            Page::Settings
            | Page::SettingsGeneral
            | Page::SettingsReceive
            | Page::SettingsSend
            | Page::SettingsNetwork
            | Page::SettingsOther
            | Page::Interfaces => ui.settings_page.refresh(self),
            Page::Request => ui.request_page.refresh(self),
            Page::Options => ui.request_page.refresh_options(self),
            Page::Device => ui.device_page.refresh(self),
            Page::Verify => ui.verify_page.refresh(self),
            Page::Troubleshoot => ui.troubleshoot_page.refresh(self),
            Page::Logs => ui.debug_page.refresh(self),
            _ => {}
        }
    }

    /// Leaves a pushed page for the one it was opened from.
    pub fn go_back(&self) {
        let page = self.back.borrow_mut().pop().unwrap_or(self.tab.get());
        self.set_page(page);
    }

    /// Leaves the request page (or its options) once the request is gone.
    fn leave_request(&self) {
        if matches!(self.current.get(), Page::Request | Page::Options) {
            self.back
                .borrow_mut()
                .retain(|page| !matches!(page, Page::Request | Page::Options));
            self.go_back();
        }
    }

    /// Opens the details of a nearby device.
    pub fn show_device(&self, fingerprint: &str) {
        let device = self
            .devices()
            .into_iter()
            .find(|device| device.device.fingerprint == fingerprint);
        if device.is_some() {
            *self.shown_device.borrow_mut() = device;
            self.show_page(Page::Device);
        }
    }

    /// Opens the page that compares this device's identity with a peer's.
    pub fn show_verify(&self, fingerprint: &str) {
        *self.verify_with.borrow_mut() = Some(fingerprint.to_string());
        self.show_page(Page::Verify);
    }

    /// Adds a line to one of the debug logs (the last 300 are kept).
    pub fn log(&self, kind: LogKind, text: String) {
        {
            let mut logs = self.logs.borrow_mut();
            let log = &mut logs[kind as usize];
            if log.len() >= 300 {
                log.pop_front();
            }
            log.push_back((now_unix(), text));
        }
        if self.current.get() == Page::Logs && self.log_kind.get() == kind {
            self.ui().debug_page.refresh(self);
        }
    }

    /// The lines of a debug log, newest first.
    pub fn log_lines(&self, kind: LogKind) -> Vec<String> {
        self.logs.borrow()[kind as usize]
            .iter()
            .rev()
            .map(|(time, text)| debug_page::line(*time, text))
            .collect()
    }

    pub fn clear_log(&self, kind: LogKind) {
        self.logs.borrow_mut()[kind as usize].clear();
    }

    /// Escape: declines a request, otherwise leaves a pushed page. Returns
    /// whether the key did something.
    fn escape(self: &Rc<Self>) -> bool {
        match self.current.get() {
            page if page.is_tab() => false,
            Page::Request if self.pending.borrow().is_some() => {
                self.answer_pending(false);
                true
            }
            // A transfer is left with its own buttons (Cancel, Done).
            Page::Progress | Page::Web => false,
            Page::Options => {
                self.show_page(Page::Request);
                true
            }
            _ => {
                self.go_back();
                true
            }
        }
    }

    /// Sets Quick Save and explains what it means when it is turned on.
    pub fn set_quick_save(&self, mode: QuickSave) {
        if self.settings.borrow().quick_save == mode {
            return;
        }
        self.update_settings(|settings| settings.quick_save = mode);
        let ui = self.ui();
        ui.settings_page.refresh(self);
        ui.receive_page.refresh(self);
        let notice = match mode {
            QuickSave::On => Some((
                tr("dialogs.quickSaveNotice.title"),
                tr("dialogs.quickSaveNotice.content"),
            )),
            QuickSave::Favorites => Some((
                tr("dialogs.quickSaveFromFavoritesNotice.title"),
                tr_list("dialogs.quickSaveFromFavoritesNotice.content").join("\n\n"),
            )),
            QuickSave::Off => None,
        };
        if let Some((title, text)) = notice {
            widgets::message(self.window.upcast_ref(), &title, &text);
        }
    }

    /// Builds the pages again, in the language of the settings.
    pub fn rebuild_pages(&self) {
        crate::i18n::set_locale(self.settings.borrow().locale.as_deref());
        let pages = Pages::build(&self.me, &self.settings.borrow(), &self.identity, &self.dir);
        self.overlay.set_child(Some(&pages.root));
        *self.pages.borrow_mut() = Rc::new(pages);
        self.set_page(self.current.get());
        self.refresh_all();
        if let Some(tray) = &*self.tray.borrow() {
            tray.refresh();
        }
    }

    pub fn toast(&self, text: &str) {
        self.toast_label.set_text(text);
        self.toast.set_reveal_child(true);
        if let Some(previous) = self.toast_timeout.borrow_mut().take() {
            previous.remove();
        }
        let weak = self.weak();
        let id = glib::timeout_add_local_once(Duration::from_millis(2500), move || {
            if let Some(app) = weak.upgrade() {
                // The source is gone once it fired; it must not be removed again.
                app.toast_timeout.borrow_mut().take();
                app.toast.set_reveal_child(false);
            }
        });
        *self.toast_timeout.borrow_mut() = Some(id);
    }

    pub fn refresh_all(&self) {
        self.ui().receive_page.refresh(self);
        self.ui().send_page.refresh(self);
        self.ui().settings_page.refresh(self);
        self.ui().progress_page.refresh(self);
        self.ui().web_page.refresh(self);
    }

    pub fn present(&self) {
        self.window.present();
    }

    pub fn toggle_window(&self) {
        if self.window.is_visible() {
            self.window.set_visible(false);
        } else {
            self.present();
        }
    }

    /// Remembers the window's size for the next start.
    fn save_window_size(&self) {
        if self.offline || !self.settings.borrow().save_window_size {
            return;
        }
        let maximized = self.window.is_maximized();
        let (width, height) = (self.window.width(), self.window.height());
        let mut settings = self.settings.borrow_mut();
        let before = (
            settings.window_width,
            settings.window_height,
            settings.window_maximized,
        );
        settings.window_maximized = maximized;
        // A maximized window keeps the size to restore to.
        if !maximized && width > 0 && height > 0 {
            settings.window_width = width;
            settings.window_height = height;
        }
        let after = (
            settings.window_width,
            settings.window_height,
            settings.window_maximized,
        );
        drop(settings);
        if before != after {
            self.save_settings();
        }
    }

    fn close_window(&self) {
        self.save_window_size();
        let to_tray = self.settings.borrow().minimize_to_tray && self.tray.borrow().is_some();
        if to_tray {
            self.window.set_visible(false);
        } else {
            self.quit();
        }
    }

    /// Stops the server and the discovery, then quits.
    pub fn quit(&self) {
        if self.quitting.replace(true) {
            return;
        }
        if self.window.is_visible() {
            self.save_window_size();
        }
        self.window.set_visible(false);
        if let Some(tray) = self.tray.borrow_mut().take() {
            tray.shutdown();
        }
        let stopped = self.network.stop();
        let application = self.application.clone();
        glib::spawn_future_local(async move {
            let _ = glib::future_with_timeout(Duration::from_secs(3), stopped).await;
            application.quit();
        });
    }

    pub fn update_tray(&self) {
        if self.offline {
            return;
        }
        let wanted = self.settings.borrow().show_tray_icon;
        let present = self.tray.borrow().is_some();
        if wanted && !present && !self.tray_pending.get() {
            self.tray_pending.set(true);
            let weak = self.weak();
            crate::tray::spawn(self.events.clone(), move |result| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                app.tray_pending.set(false);
                match result {
                    Ok(handle) if app.settings.borrow().show_tray_icon && !app.quitting.get() => {
                        *app.tray.borrow_mut() = Some(handle);
                    }
                    Ok(handle) => handle.shutdown(),
                    Err(err) => tracing::warn!("No tray icon: {err}"),
                }
                app.ui().settings_page.refresh(&app);
            });
        } else if !wanted
            && present
            && let Some(tray) = self.tray.borrow_mut().take()
        {
            tray.shutdown();
        }
    }

    pub fn weak(&self) -> Weak<App> {
        self.me.clone()
    }

    // ----- settings and network --------------------------------------------

    pub fn save_settings(&self) {
        if self.offline {
            return;
        }
        if let Err(err) = self.settings.borrow().save(&self.dir) {
            self.toast(&format!("{err:#}"));
        }
    }

    pub fn update_settings(&self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings.borrow_mut());
        self.save_settings();
    }

    pub fn needs_restart(&self) -> bool {
        self.settings
            .borrow()
            .network_differs(&self.applied.borrow())
    }

    fn net_config(&self) -> NetConfig {
        let settings = self.settings.borrow();
        let filter = settings.interface_filter();
        NetConfig {
            identity_fingerprint: self.identity.fingerprint.clone(),
            alias: settings.alias.clone(),
            port: settings.port,
            https: settings.https,
            pin: settings.pin(),
            device_type: settings.device_type.core(),
            device_model: settings.device_model.clone(),
            multicast_group: settings.multicast_group(),
            interface_filter: (filter.whitelist, filter.blacklist),
            discovery_timeout: settings.discovery_timeout(),
            verify_checksums: settings.verify_checksums,
        }
    }

    fn web_share(&self) -> WebShare {
        match &*self.web.borrow() {
            WebState::Off => WebShare::Off,
            WebState::Receive => WebShare::Upload,
            WebState::Share { files, pin, .. } => WebShare::Download {
                files: files.clone(),
                pin: pin.clone(),
            },
        }
    }

    pub fn register_dto(&self) -> RegisterDtoV2 {
        let settings = self.settings.borrow();
        RegisterDtoV2 {
            alias: settings.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: Some(settings.device_model.clone()),
            device_type: Some(settings.device_type.core()),
            fingerprint: self.identity.fingerprint.clone(),
            port: self.applied.borrow().port,
            protocol: self.protocol(),
            download: false,
        }
    }

    pub fn protocol(&self) -> ProtocolType {
        match self.applied.borrow().https {
            true => ProtocolType::Https,
            false => ProtocolType::Http,
        }
    }

    /// (Re)starts the server (and the discovery when needed) with the
    /// current settings.
    pub fn start_network(&self) {
        if self.offline {
            return;
        }
        *self.server.borrow_mut() = ServerState::Starting;
        *self.applied.borrow_mut() = self.settings.borrow().clone();
        self.network
            .start(&self.identity, self.net_config(), self.web_share());
        self.refresh_all();
    }

    pub fn stop_network(&self) {
        // Nobody waits for the stop; the actor reports it.
        drop(self.network.stop());
        *self.server.borrow_mut() = ServerState::Stopped;
        self.refresh_all();
    }

    /// A request is waiting for an answer or files are being received.
    pub fn receiving(&self) -> bool {
        self.receive_id.get().is_some() || self.pending.borrow().is_some()
    }

    /// Restarts a running server so that changed receive settings (the PIN,
    /// checksum verification) take effect right away, or after the current
    /// receive. A PIN that is shown as set but not asked for would be worse
    /// than none.
    pub fn apply_receive_settings(&self) {
        if self.offline || !self.needs_restart() || !self.server_running() {
            return;
        }
        if self.receiving() {
            self.apply_when_idle.set(true);
            self.toast(&tr("gtk.settings.applyLater"));
            return;
        }
        self.start_network();
    }

    pub fn server_running(&self) -> bool {
        matches!(*self.server.borrow(), ServerState::Running { .. })
    }

    pub fn scan(&self) {
        if self.offline || self.scanning.get() {
            return;
        }
        let protocol = self.protocol();
        let known = self
            .favorites
            .borrow()
            .items
            .iter()
            .map(|favorite| HttpChannel {
                host: favorite.ip.clone(),
                port: favorite.port,
                protocol,
            })
            .collect();
        self.scanning.set(true);
        self.network.scan(known);
        self.ui().send_page.refresh(self);
    }

    /// The discovered devices, without this device and browsers.
    pub fn devices(&self) -> Vec<StatefulDevice> {
        if self.offline {
            return self.demo_devices.borrow().clone();
        }
        let Some(discovery) = self.network.discovery() else {
            return Vec::new();
        };
        discovery
            .devices()
            .into_iter()
            .filter(|stored| stored.device.fingerprint != self.identity.fingerprint)
            .filter(|stored| stored.device.device_type != Some(DeviceType::Web))
            .collect()
    }

    /// What an event adds to the debug logs. The lines are technical and
    /// stay in English.
    fn log_line(event: &BackendEvent) -> Option<(LogKind, String)> {
        let device = |device: &DiscoveredDevice| {
            let channel = match &device.channel {
                DeviceChannel::Http(http) => format!(
                    "{} {}:{}",
                    util::protocol_name(http.protocol),
                    http.host,
                    http.port
                ),
            };
            format!("{} ({channel})", util::single_line(&device.alias))
        };
        Some(match event {
            BackendEvent::ServerStarted { port, https, .. } => (
                LogKind::Http,
                format!(
                    "Server started on port {port} ({})",
                    if *https { "HTTPS" } else { "HTTP" }
                ),
            ),
            BackendEvent::ServerFailed(error) => (LogKind::Http, format!("Server failed: {error}")),
            BackendEvent::ServerStopped => (LogKind::Http, "Server stopped".to_string()),
            BackendEvent::Multicast(Some(error)) => (
                LogKind::Discovery,
                format!("Multicast unavailable: {error}"),
            ),
            BackendEvent::Multicast(None) => (LogKind::Discovery, "Multicast started".to_string()),
            BackendEvent::ScanFinished => (LogKind::Discovery, "Scan finished".to_string()),
            BackendEvent::Discovery(event) => (
                LogKind::Discovery,
                match event {
                    DiscoveryEvent::Discovered { device: found } => {
                        format!("Discovered {}", device(found))
                    }
                    DiscoveryEvent::Updated { device: found } => {
                        format!("Updated {}", device(found))
                    }
                    DiscoveryEvent::Unreachable {
                        device: lost,
                        error,
                    } => format!("Unreachable {}: {error}", device(lost)),
                    DiscoveryEvent::MulticastFailed => "Multicast sockets failed".to_string(),
                    #[allow(unreachable_patterns)]
                    _ => return None,
                },
            ),
            BackendEvent::Server(event) => (
                LogKind::Http,
                match event {
                    ServerEventV2::Register { ip, info } => {
                        format!("← {ip} register ({})", util::single_line(&info.alias))
                    }
                    ServerEventV2::PrepareUpload {
                        ip, info, files, ..
                    } => format!(
                        "← {ip} prepare-upload ({}, {} files)",
                        util::single_line(&info.alias),
                        files.len()
                    ),
                    ServerEventV2::FileUpload { file, .. } => {
                        format!("← upload {}", util::single_line(&file.file_name))
                    }
                    ServerEventV2::SessionEnd { reason, .. } => {
                        format!("Session ended: {reason:?}")
                    }
                    ServerEventV2::PrepareUploadAborted { .. } => {
                        "← prepare-upload aborted".to_string()
                    }
                    ServerEventV2::CancelReceived { ip, .. } => format!("← {ip} cancel"),
                    #[allow(unreachable_patterns)]
                    _ => return None,
                },
            ),
            BackendEvent::Web(event) => (
                LogKind::Http,
                match event {
                    WebDownloadEvent::PrepareDownload { ip, .. } => {
                        format!("← {ip} prepare-download")
                    }
                    WebDownloadEvent::FileDownload { file, .. } => {
                        format!("← download {}", util::single_line(&file.file_name))
                    }
                    #[allow(unreachable_patterns)]
                    _ => return None,
                },
            ),
            BackendEvent::Send { event, .. } => (
                LogKind::Http,
                match event {
                    SendEvent::Waiting => "→ prepare-upload".to_string(),
                    SendEvent::Accepted { file_ids, .. } => {
                        format!("→ prepare-upload accepted ({} files)", file_ids.len())
                    }
                    SendEvent::FileDone(id) => format!("→ upload {id} done"),
                    SendEvent::FileFailed { file_id, error } => {
                        format!("→ upload {file_id} failed: {error}")
                    }
                    SendEvent::Finished(outcome) => format!("→ finished: {outcome:?}"),
                    _ => return None,
                },
            ),
            BackendEvent::ReceiveFileResult {
                file_id, result, ..
            } => (
                LogKind::Http,
                match result {
                    Ok(()) => format!("← upload {file_id} saved"),
                    Err(error) => format!("← upload {file_id} failed: {error}"),
                },
            ),
            BackendEvent::Tray(_) => return None,
        })
    }

    fn handle_event(self: &Rc<Self>, event: BackendEvent) {
        if let Some((kind, text)) = Self::log_line(&event) {
            self.log(kind, text);
        }
        match event {
            BackendEvent::ServerStarted {
                port,
                https,
                addresses,
            } => {
                *self.server.borrow_mut() = ServerState::Running {
                    port,
                    https,
                    addresses,
                };
                if !self.started_once.replace(true) {
                    self.scan();
                }
                self.refresh_all();
            }
            BackendEvent::ServerFailed(error) => {
                *self.server.borrow_mut() = ServerState::Failed(error);
                self.refresh_all();
            }
            BackendEvent::ServerStopped => {
                *self.server.borrow_mut() = ServerState::Stopped;
                self.refresh_all();
            }
            BackendEvent::Multicast(error) => {
                *self.multicast_error.borrow_mut() = error;
                self.ui().send_page.refresh(self);
            }
            BackendEvent::Server(event) => self.handle_server_event(event),
            BackendEvent::Web(event) => self.handle_web_event(event),
            BackendEvent::Discovery(DiscoveryEvent::MulticastFailed) => {
                // The sockets died (e.g. the interface went away); rebind
                // them, but not in a loop when that fails right away again.
                let now = std::time::Instant::now();
                let recently = self
                    .multicast_restarted
                    .replace(Some(now))
                    .is_some_and(|last| now.duration_since(last) < Duration::from_secs(30));
                if recently {
                    *self.multicast_error.borrow_mut() = Some(tr("gtk.send.multicastStopped"));
                    self.ui().send_page.refresh(self);
                } else {
                    self.network.restart_discovery();
                }
            }
            BackendEvent::Discovery(event) => {
                if let DiscoveryEvent::Discovered { device } | DiscoveryEvent::Updated { device } =
                    &event
                {
                    self.refresh_favorite(device);
                }
                let ui = self.ui();
                ui.send_page.refresh_devices(self);
                if self.current.get() == Page::Device {
                    ui.device_page.refresh(self);
                }
            }
            BackendEvent::ScanFinished => {
                self.scanning.set(false);
                self.ui().send_page.refresh(self);
            }
            BackendEvent::Send { transfer, event } => self.handle_send_event(transfer, event),
            BackendEvent::ReceiveFileResult {
                session_id,
                file_id,
                result,
            } => self.receive_file_result(&session_id, &file_id, result),
            BackendEvent::Tray(action) => match action {
                TrayAction::Toggle => self.toggle_window(),
                TrayAction::Show => self.present(),
                TrayAction::Quit => self.quit(),
            },
        }
    }

    /// Keeps a favorite's address and (unless the user named it) alias in
    /// sync with the device.
    fn refresh_favorite(&self, device: &DiscoveredDevice) {
        let mut favorites = self.favorites.borrow_mut();
        let http = device.channel.http();
        let Some(favorite) = favorites.items.iter_mut().find(|favorite| {
            match favorite.fingerprint.is_empty() {
                false => favorite.fingerprint == device.fingerprint,
                // Added by address: adopt the device answering there.
                true => {
                    http.is_some_and(|http| http.host == favorite.ip && http.port == favorite.port)
                }
            }
        }) else {
            return;
        };
        let mut changed = favorite.fingerprint.is_empty();
        favorite.fingerprint = device.fingerprint.clone();
        if !favorite.custom_alias && favorite.alias != device.alias {
            favorite.alias = util::single_line(&device.alias);
            changed = true;
        }
        if let Some(http) = device.channel.http()
            && (favorite.ip != http.host || favorite.port != http.port)
        {
            favorite.ip = http.host.clone();
            favorite.port = http.port;
            changed = true;
        }
        if changed && !self.offline {
            let _ = favorites.save();
        }
    }

    /// Feeds a device that contacted this device into the discovery store.
    fn device_confirmed(&self, host: String, info: RegisterDtoV2) {
        if info.fingerprint == self.identity.fingerprint
            || info.device_type == Some(DeviceType::Web)
        {
            return;
        }
        let Some(discovery) = self.network.discovery() else {
            return;
        };
        let device = DiscoveredDevice {
            alias: info.alias,
            version: info.version,
            device_model: info.device_model,
            device_type: info.device_type,
            fingerprint: info.fingerprint,
            channel: DeviceChannel::Http(HttpChannel {
                host,
                port: info.port,
                protocol: info.protocol,
            }),
            download: info.download,
        };
        runtime().spawn(async move {
            discovery.observe_inbound(device).await;
        });
    }

    fn next_transfer_id(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        id
    }

    /// Sends a notification unless the window is in front.
    fn notify(&self, id: &str, title: &str, body: &str, buttons: &[(&str, &str)]) {
        if self.window.is_visible() && self.window.is_active() {
            return;
        }
        let notification = gio::Notification::new(title);
        notification.set_body(Some(body));
        notification.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
        notification.set_default_action("app.show");
        for (label, action) in buttons {
            notification.add_button(label, action);
        }
        self.application.send_notification(Some(id), &notification);
    }

    // ----- receiving -------------------------------------------------------

    fn handle_server_event(self: &Rc<Self>, event: ServerEventV2) {
        match event {
            ServerEventV2::Register { ip, info } => self.device_confirmed(ip.to_string(), info),
            ServerEventV2::PrepareUpload {
                session_id,
                ip,
                info,
                sender_fingerprint,
                files,
                decision_tx,
            } => self.prepare_upload(
                session_id,
                ip.to_string(),
                info,
                sender_fingerprint,
                files,
                decision_tx,
            ),
            ServerEventV2::FileUpload {
                session_id,
                file_id,
                file,
                target_tx,
            } => self.file_upload(&session_id, &file_id, &file, target_tx),
            ServerEventV2::SessionEnd { session_id, reason } => {
                let Some(id) = self.receive_id.get() else {
                    return;
                };
                {
                    let mut transfers = self.transfers.borrow_mut();
                    let Some(transfer) = transfers
                        .get_mut(&id)
                        .filter(|t| t.session_id.as_deref() == Some(session_id.as_str()))
                    else {
                        return;
                    };
                    transfer.server_ended = Some(reason == SessionEndReasonV2::Finished);
                }
                self.finish_receive_if_done();
            }
            ServerEventV2::PrepareUploadAborted { session_id } => {
                let aborted = self
                    .pending
                    .borrow()
                    .as_ref()
                    .is_some_and(|pending| pending.session_id == session_id);
                if aborted {
                    self.pending.borrow_mut().take();
                    self.application.withdraw_notification("request");
                    self.ui().request_page.refresh(self);
                    self.leave_request();
                    self.toast(&tr("receivePage.canceled"));
                }
            }
            ServerEventV2::CancelReceived { ip, session_id } => {
                let ip = ip.to_string();
                for transfer in self.transfers.borrow().values() {
                    if transfer.direction == Direction::Send
                        && transfer.session_id.as_deref() == Some(session_id.as_str())
                        && transfer.peer_host == ip
                        && let Some(cancel) = &transfer.cancel
                    {
                        cancel
                            .by_peer
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                        cancel.token.cancel();
                    }
                }
            }
            ServerEventV2::ListenerFailed { error } => {
                *self.server.borrow_mut() = ServerState::Failed(error);
                self.refresh_all();
            }
        }
    }

    fn prepare_upload(
        self: &Rc<Self>,
        session_id: String,
        host: String,
        info: RegisterDtoV2,
        sender_fingerprint: Option<String>,
        files: HashMap<String, FileDto>,
        decision_tx: oneshot::Sender<PrepareUploadDecisionV2>,
    ) {
        let from_browser = info.device_type == Some(DeviceType::Web);
        // Without a fingerprint the sender is anonymous (a browser on the
        // "receive via link" page): its self-reported `info` must neither
        // enter the device list nor match a favorite.
        if sender_fingerprint.is_some() {
            self.device_confirmed(host.clone(), info.clone());
        }
        let alias = util::single_line(&info.alias);

        if let Some(text) = message_of(&files) {
            // The text is the request; accepting no file ends it right away.
            let _ = decision_tx.send(PrepareUploadDecisionV2::Accept(HashSet::new()));
            let text = util::multi_line(text);
            if self.settings.borrow().save_to_history {
                let mut history = self.history.borrow_mut();
                history.push(HistoryEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    file_name: text.clone(),
                    path: None,
                    is_message: true,
                    file_size: text.len() as u64,
                    sender_alias: alias.clone(),
                    timestamp: now_unix(),
                });
                if !self.offline {
                    let _ = history.save();
                }
            }
            self.notify(
                "message",
                &alias,
                &format!(
                    "{}\n{}",
                    tr("receivePage.subTitleMessage"),
                    text.chars().take(300).collect::<String>()
                ),
                &[],
            );
            *self.message.borrow_mut() = Some(ReceivedMessage {
                alias,
                info,
                host,
                text,
            });
            self.ui().request_page.refresh(self);
            self.show_page(Page::Request);
            return;
        }

        if self.pending.borrow().is_some() || self.receive_id.get().is_some() {
            let _ = decision_tx.send(PrepareUploadDecisionV2::Decline);
            return;
        }

        let fingerprint = sender_fingerprint.unwrap_or_default();
        let sender = SendTarget {
            alias: alias.clone(),
            host: host.clone(),
            port: info.port,
            protocol: info.protocol,
            fingerprint: fingerprint.clone(),
        };
        let mut sorted: Vec<FileDto> = files.into_values().collect();
        sorted.sort_by(|a, b| a.file_name.cmp(&b.file_name));

        let quick_save = {
            let settings = self.settings.borrow();
            let by_setting = match settings.quick_save {
                QuickSave::On => true,
                QuickSave::Favorites => {
                    !fingerprint.is_empty()
                        && self.favorites.borrow().contains_fingerprint(&fingerprint)
                }
                QuickSave::Off => false,
            };
            let by_link = from_browser
                && settings.receive_via_link_auto_accept
                && matches!(*self.web.borrow(), WebState::Receive);
            by_setting || by_link
        };
        let mut pending = PendingReceive {
            session_id,
            alias,
            info,
            sender,
            files: sorted,
            names: HashMap::new(),
            destination: None,
            decision_tx,
        };
        pending.reset_names();
        if quick_save {
            self.accept_pending(pending);
            return;
        }
        let count = pending.files.len();
        let body = format!(
            "{} {}",
            pending.alias,
            tr_plural("receivePage.subTitle", count)
        );
        *self.pending.borrow_mut() = Some(pending);
        self.notify(
            "request",
            "LocalSend",
            &body,
            &[
                (&tr("general.decline"), "app.decline"),
                (&tr("general.accept"), "app.accept"),
            ],
        );
        self.ui().request_page.refresh(self);
        self.show_page(Page::Request);
    }

    /// Answers the pending request.
    pub fn answer_pending(self: &Rc<Self>, accept: bool) {
        self.application.withdraw_notification("request");
        let Some(pending) = self.pending.borrow_mut().take() else {
            return;
        };
        if accept {
            self.accept_pending(pending);
        } else {
            let _ = pending.decision_tx.send(PrepareUploadDecisionV2::Decline);
            self.ui().request_page.refresh(self);
            self.leave_request();
        }
    }

    fn accept_pending(self: &Rc<Self>, pending: PendingReceive) {
        let ids: HashSet<String> = pending.names.keys().cloned().collect();
        if pending
            .decision_tx
            .send(PrepareUploadDecisionV2::Accept(ids))
            .is_err()
        {
            self.toast(&tr("receivePage.canceled"));
            self.ui().request_page.refresh(self);
            self.leave_request();
            return;
        }
        let id = self.next_transfer_id();
        let transfer = Transfer {
            id,
            direction: Direction::Receive,
            peer_alias: pending.alias.clone(),
            peer_host: pending.sender.host.clone(),
            session_id: Some(pending.session_id),
            files: pending
                .files
                .iter()
                .filter_map(|file| {
                    let name = pending.names.get(&file.id)?;
                    let mut entry =
                        TransferFile::new(file.id.clone(), util::single_line(name), file.size);
                    entry.save_as = (*name != file.file_name).then(|| name.clone());
                    Some(entry)
                })
                .collect(),
            destination: pending.destination.clone(),
            phase: Phase::Running,
            started: std::time::Instant::now(),
            ended: None,
            speed: util::SpeedMeter::new(),
            cancel: None,
            sender: Some(pending.sender),
            server_ended: None,
            is_message: false,
        };
        self.transfers.borrow_mut().insert(id, transfer);
        self.receive_id.set(Some(id));
        self.ui().request_page.refresh(self);
        self.show_transfer(id);
    }

    fn file_upload(
        &self,
        session_id: &str,
        file_id: &str,
        file: &FileDto,
        target_tx: oneshot::Sender<FileUploadTarget>,
    ) {
        let Some(id) = self.receive_id.get() else {
            // Unknown session: dropping the responder fails the request.
            return;
        };
        let usual = self.settings.borrow().destination_dir();
        let mut transfers = self.transfers.borrow_mut();
        let Some(transfer) = transfers
            .get_mut(&id)
            .filter(|t| t.session_id.as_deref() == Some(session_id))
        else {
            return;
        };
        let destination = transfer.destination.clone().unwrap_or(usual);
        let Some(entry) = transfer.file_mut(file_id) else {
            return;
        };
        let name = entry.save_as.as_deref().unwrap_or(&file.file_name);
        let path = util::receive_path(&destination, name);
        if let Some(parent) = path.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            entry.state = FileState::Failed(format!("{}: {err}", parent.display()));
            return;
        }
        entry.state = FileState::Running;
        entry.path = Some(path.clone());
        entry
            .progress
            .store(0, std::sync::atomic::Ordering::Relaxed);
        let progress = entry.progress.clone();

        let (progress_tx, mut progress_rx) = mpsc::channel::<u64>(16);
        runtime().spawn(async move {
            while let Some(written) = progress_rx.recv().await {
                progress.store(written, std::sync::atomic::Ordering::Relaxed);
            }
        });
        let (result_tx, result_rx) = oneshot::channel::<Result<(), String>>();
        let events = self.events.clone();
        let (session_id, file_id) = (session_id.to_string(), file_id.to_string());
        let written = path.clone();
        runtime().spawn(async move {
            let result = result_rx
                .await
                .unwrap_or_else(|_| Err(tr("gtk.transfer.aborted")));
            // A cut-off or corrupt file must not look like a received one.
            if result.is_err() {
                let _ = tokio::fs::remove_file(&written).await;
            }
            let _ = events.send(BackendEvent::ReceiveFileResult {
                session_id,
                file_id,
                result,
            });
        });
        let _ = target_tx.send(FileUploadTarget::Path {
            path,
            result_tx,
            progress_tx: Some(progress_tx),
        });
    }

    fn receive_file_result(&self, session_id: &str, file_id: &str, result: Result<(), String>) {
        let Some(id) = self.receive_id.get() else {
            return;
        };
        {
            let mut transfers = self.transfers.borrow_mut();
            let Some(transfer) = transfers
                .get_mut(&id)
                .filter(|t| t.session_id.as_deref() == Some(session_id))
            else {
                return;
            };
            let alias = transfer.peer_alias.clone();
            let Some(file) = transfer.file_mut(file_id) else {
                return;
            };
            match result {
                Ok(()) => {
                    file.state = FileState::Done;
                    if self.settings.borrow().save_to_history {
                        let mut history = self.history.borrow_mut();
                        history.push(HistoryEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            file_name: file.name.clone(),
                            path: file.path.clone(),
                            is_message: false,
                            file_size: file.size,
                            sender_alias: alias,
                            timestamp: now_unix(),
                        });
                        if !self.offline {
                            let _ = history.save();
                        }
                    }
                }
                Err(err) => file.state = FileState::Failed(err),
            }
        }
        self.finish_receive_if_done();
        self.ui().progress_page.refresh(self);
    }

    /// Ends the receive session once the server reported its end and no file
    /// is in flight anymore.
    fn finish_receive_if_done(&self) {
        let Some(id) = self.receive_id.get() else {
            return;
        };
        let summary = {
            let mut transfers = self.transfers.borrow_mut();
            let Some(transfer) = transfers.get_mut(&id) else {
                return;
            };
            let in_flight = transfer
                .files
                .iter()
                .any(|file| file.state == FileState::Running);
            let Some(finished) = transfer.server_ended.filter(|_| !in_flight) else {
                return;
            };
            let phase = match (finished, transfer.failed_files()) {
                (true, 0) => Phase::Finished,
                (true, _) => Phase::Ended(tr("progressPage.total.title.finishedError")),
                (false, _) => Phase::Ended(tr("progressPage.total.title.canceledSender")),
            };
            if !finished {
                // The upload the sender broke off failed before its cancel
                // arrived: it was canceled, not an error.
                for file in &mut transfer.files {
                    let partial =
                        file.progress.load(std::sync::atomic::Ordering::Relaxed) < file.size;
                    if matches!(file.state, FileState::Failed(_)) && partial {
                        file.state = FileState::Canceled;
                    }
                }
            }
            transfer.end(phase);
            (
                transfer.peer_alias.clone(),
                transfer.finished_files(),
                transfer.phase == Phase::Finished,
            )
        };
        self.receive_id.set(None);
        let (alias, count, success) = summary;
        self.notify(
            "received",
            "LocalSend",
            &match success {
                true => tr_plural("gtk.notify.received", count).replace("{alias}", &alias),
                false => tr_args(
                    "gtk.notify.receiveEnded",
                    &[("alias", &alias), ("n", &count.to_string())],
                ),
            },
            &[],
        );
        self.after_transfer_end(id, success);
    }

    /// Cancels the active receive session and tells the sender.
    pub fn cancel_receive(&self) {
        let Some(id) = self.receive_id.take() else {
            return;
        };
        let (session_id, sender) = {
            let mut transfers = self.transfers.borrow_mut();
            let Some(transfer) = transfers.get_mut(&id) else {
                return;
            };
            transfer.end(Phase::Ended(tr("gtk.progress.canceled")));
            (transfer.session_id.clone(), transfer.sender.clone())
        };
        if let (Some(session_id), Some(server)) = (session_id.clone(), self.network.server()) {
            runtime().spawn(async move {
                server.cancel_v2_session(&session_id).await;
            });
        }
        if let (Some(session_id), Some(sender)) = (session_id, sender) {
            send::notify_receive_cancelled(self.identity.clone(), sender, session_id);
        }
        self.ui().progress_page.refresh(self);
    }

    // ----- sending ---------------------------------------------------------

    pub fn add_items(&self, items: Vec<Item>) {
        if items.is_empty() {
            return;
        }
        {
            // A file picked (or dropped) twice is sent once.
            let mut selection = self.selection.borrow_mut();
            for item in items {
                let duplicate = matches!(&item, Item::Path(path)
                    if selection.iter().any(|known| matches!(known, Item::Path(known) if known == path)));
                if !duplicate {
                    selection.push(item);
                }
            }
        }
        self.ui().send_page.refresh(self);
    }

    pub fn add_paths(&self, paths: Vec<PathBuf>) {
        let added = !paths.is_empty();
        self.add_items(paths.into_iter().map(Item::Path).collect());
        if added && self.current.get() != Page::Send && self.current.get() != Page::Web {
            self.show_page(Page::Send);
        }
    }

    /// Adds the clipboard's files, or else its text.
    pub fn paste(&self) {
        let clipboard = self.window.clipboard();
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let files = clipboard
                .read_value_future(gtk::gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await
                .ok()
                .and_then(|value| value.get::<gtk::gdk::FileList>().ok())
                .map(|list| {
                    list.files()
                        .iter()
                        .filter_map(|file| file.path())
                        .collect::<Vec<_>>()
                })
                .filter(|paths| !paths.is_empty());
            let Some(app) = weak.upgrade() else {
                return;
            };
            if let Some(paths) = files {
                app.add_paths(paths);
                return;
            }
            match clipboard.read_text_future().await {
                Ok(Some(text)) if !text.is_empty() => {
                    app.add_items(vec![Item::Text(text.to_string())])
                }
                _ => app.toast(&tr("general.noItemInClipboard")),
            }
        });
    }

    /// Sends the selection to a discovered device.
    pub fn send_to_device(self: &Rc<Self>, device: &StatefulDevice) {
        let Some(http) = device.get_best_channel().and_then(DeviceChannel::http) else {
            self.toast(&tr("gtk.send.noAddress"));
            return;
        };
        let target = SendTarget {
            alias: util::single_line(&device.device.alias),
            host: http.host.clone(),
            port: http.port,
            protocol: http.protocol,
            fingerprint: device.device.fingerprint.clone(),
        };
        self.send_to(target);
    }

    pub fn send_to(self: &Rc<Self>, target: SendTarget) {
        if self.selection.borrow().is_empty() {
            widgets::message(
                self.window.upcast_ref(),
                &tr("dialogs.noFiles.title"),
                &tr("dialogs.noFiles.content"),
            );
            return;
        }
        let multiple = self.settings.borrow().send_mode == SendMode::Multiple;
        // The borrow must end before `show_transfer` borrows the transfers again.
        let active = self
            .transfers
            .borrow()
            .values()
            .find(|t| t.direction == Direction::Send && t.is_active())
            .map(|t| t.id);
        if !multiple && let Some(id) = active {
            self.show_transfer(id);
            return;
        }
        let offer = files::build_offer(&self.selection.borrow());
        if offer.files.is_empty() {
            let reason = offer
                .skipped
                .first()
                .map(|(path, reason)| format!("{}: {reason}", path.display()))
                .unwrap_or_else(|| tr("dialogs.noFiles.content"));
            widgets::message(
                self.window.upcast_ref(),
                &tr("dialogs.noFiles.title"),
                &reason,
            );
            return;
        }
        let id = self.next_transfer_id();
        let files: Vec<TransferFile> = offer
            .order
            .iter()
            .map(|file_id| {
                let file = &offer.files[file_id];
                let name = match &offer.sources[file_id] {
                    FileSource::Bytes(_) => tr("sendTab.picker.text"),
                    FileSource::Path(_) => file.file_name.clone(),
                };
                TransferFile::new(file_id.clone(), name, file.size)
            })
            .collect();
        let progress = files
            .iter()
            .map(|file| (file.id.clone(), file.progress.clone()))
            .collect();
        let cancel = SendCancel::new();
        let create_checksums = self.settings.borrow().create_checksums;
        self.transfers.borrow_mut().insert(
            id,
            Transfer {
                id,
                direction: Direction::Send,
                peer_alias: target.alias.clone(),
                peer_host: target.host.clone(),
                session_id: None,
                files,
                destination: None,
                phase: Phase::Preparing(tr("gtk.send.preparing")),
                started: std::time::Instant::now(),
                ended: None,
                speed: util::SpeedMeter::new(),
                cancel: Some(cancel.clone()),
                sender: None,
                server_ended: None,
                is_message: offer.is_message(),
            },
        );
        if !target.fingerprint.is_empty() {
            self.device_transfers
                .borrow_mut()
                .insert(target.fingerprint.clone(), id);
        }
        send::spawn(
            SendJob {
                transfer: id,
                identity: self.identity.clone(),
                register: self.register_dto(),
                target,
                offer,
                discovery: self.network.discovery(),
                create_checksums,
                progress,
                cancel,
            },
            self.events.clone(),
        );
        if multiple {
            self.ui().send_page.refresh_devices(self);
        } else {
            self.show_transfer(id);
        }
    }

    fn handle_send_event(self: &Rc<Self>, id: u64, event: SendEvent) {
        if let SendEvent::PinRequired { invalid, reply } = event {
            self.ask_pin(id, invalid, reply);
            return;
        }
        let ended = {
            let mut transfers = self.transfers.borrow_mut();
            let Some(transfer) = transfers.get_mut(&id) else {
                return;
            };
            match event {
                SendEvent::Hashing { done, total } => {
                    transfer.phase = Phase::Preparing(tr_args(
                        "sendPage.calculatingChecksum",
                        &[("curr", &(done + 1).to_string()), ("n", &total.to_string())],
                    ));
                    None
                }
                SendEvent::Waiting => {
                    transfer.phase = Phase::Waiting;
                    None
                }
                SendEvent::PinRequired { .. } => None,
                SendEvent::Accepted {
                    session_id,
                    file_ids,
                } => {
                    transfer.session_id = Some(session_id);
                    for file in &mut transfer.files {
                        if !file_ids.contains(&file.id) {
                            file.state = FileState::Skipped;
                        }
                    }
                    transfer.phase = Phase::Running;
                    None
                }
                SendEvent::FileStarted(file_id) => {
                    if let Some(file) = transfer.file_mut(&file_id) {
                        file.state = FileState::Running;
                    }
                    None
                }
                SendEvent::FileDone(file_id) => {
                    if let Some(file) = transfer.file_mut(&file_id) {
                        file.state = FileState::Done;
                    }
                    None
                }
                SendEvent::FileFailed { file_id, error } => {
                    if let Some(file) = transfer.file_mut(&file_id) {
                        file.state = FileState::Failed(error);
                    }
                    None
                }
                SendEvent::Finished(outcome) => {
                    let phase = match outcome {
                        SendOutcome::Sent | SendOutcome::MessageSent => {
                            for file in &mut transfer.files {
                                if file.state != FileState::Skipped {
                                    file.state = FileState::Done;
                                }
                            }
                            Phase::Finished
                        }
                        SendOutcome::Declined => Phase::Ended(tr("sendPage.rejected")),
                        SendOutcome::Busy => Phase::Ended(tr("sendPage.busy")),
                        SendOutcome::TooManyAttempts => {
                            Phase::Ended(tr("sendPage.tooManyAttempts"))
                        }
                        SendOutcome::Cancelled => Phase::Ended(tr("gtk.progress.canceled")),
                        SendOutcome::CancelledByPeer => {
                            Phase::Ended(tr("progressPage.total.title.canceledReceiver"))
                        }
                        SendOutcome::Failed(reason) => Phase::Ended(format!(
                            "{}: {reason}",
                            tr("progressPage.total.title.finishedError")
                        )),
                    };
                    let success = phase == Phase::Finished;
                    transfer.end(phase);
                    Some(success)
                }
            }
        };
        if let Some(success) = ended {
            if success && self.settings.borrow().send_mode == SendMode::Single {
                // Single recipient: the selection was for this transfer.
                self.selection.borrow_mut().clear();
                self.ui().send_page.refresh(self);
            }
            self.after_transfer_end(id, success);
        }
        self.ui().progress_page.refresh(self);
        self.ui().send_page.refresh_devices(self);
    }

    fn ask_pin(self: &Rc<Self>, id: u64, invalid: bool, reply: oneshot::Sender<Option<String>>) {
        let alias = self
            .transfers
            .borrow()
            .get(&id)
            .map(|t| t.peer_alias.clone())
            .unwrap_or_default();
        let reply = Rc::new(RefCell::new(Some(reply)));
        let text = match invalid {
            true => tr("web.invalidPin"),
            false => tr_args("gtk.send.pinRequired", &[("name", &alias)]),
        };
        let entry = widgets::prompt(
            self.window.upcast_ref(),
            &tr("dialogs.pin.title"),
            Some(&text),
            "",
            {
                let reply = reply.clone();
                move |pin| {
                    if let Some(reply) = reply.borrow_mut().take() {
                        let _ = reply.send(Some(pin));
                    }
                }
            },
        );
        // Closing the dialog without an answer gives up.
        if let Some(root) = entry.root().and_downcast::<gtk::Window>() {
            root.connect_close_request(move |_| {
                if let Some(reply) = reply.borrow_mut().take() {
                    let _ = reply.send(None);
                }
                glib::Propagation::Proceed
            });
        }
    }

    pub fn cancel_send(&self, id: u64) {
        if let Some(cancel) = self
            .transfers
            .borrow()
            .get(&id)
            .and_then(|t| t.cancel.clone())
        {
            cancel.token.cancel();
        }
    }

    // ----- progress ----------------------------------------------------------

    pub fn show_transfer(&self, id: u64) {
        self.shown_transfer.set(Some(id));
        self.ui().progress_page.rebuild(self);
        self.show_page(Page::Progress);
    }

    /// Auto Finish closes the progress page of a successful transfer.
    fn after_transfer_end(&self, id: u64, success: bool) {
        self.ui().progress_page.refresh(self);
        if !(success && self.settings.borrow().auto_finish) {
            return;
        }
        let weak = self.weak();
        glib::timeout_add_local_once(Duration::from_millis(800), move || {
            if let Some(app) = weak.upgrade()
                && app.shown_transfer.get() == Some(id)
            {
                app.close_transfer(id);
            }
        });
    }

    /// The "Done" button: forgets a finished transfer.
    pub fn close_transfer(&self, id: u64) {
        let active = self
            .transfers
            .borrow()
            .get(&id)
            .is_some_and(Transfer::is_active);
        if !active {
            self.transfers.borrow_mut().remove(&id);
            self.device_transfers
                .borrow_mut()
                .retain(|_, transfer| *transfer != id);
        }
        if self.shown_transfer.get() == Some(id) {
            self.shown_transfer.set(None);
            if self.current.get() == Page::Progress {
                self.go_back();
            }
        }
        self.ui().send_page.refresh_devices(self);
    }

    // ----- web share ---------------------------------------------------------

    /// "Share via link": serves the selection to browsers.
    pub fn start_web_share(&self) {
        if self.offline {
            return;
        }
        if self.receive_id.get().is_some() || self.pending.borrow().is_some() {
            self.toast(&tr("gtk.web.notWhileReceiving"));
            return;
        }
        let offer = files::build_offer(&self.selection.borrow());
        if offer.files.is_empty() {
            widgets::message(
                self.window.upcast_ref(),
                &tr("dialogs.noFiles.title"),
                &tr("dialogs.noFiles.content"),
            );
            return;
        }
        let mut files = offer.files;
        for file in files.values_mut() {
            file.preview = None;
        }
        *self.web.borrow_mut() = WebState::Share {
            files,
            sources: offer.sources,
            pin: None,
            requests: Vec::new(),
        };
        self.start_network();
        self.ui().web_page.rebuild(self);
        self.show_page(Page::Web);
    }

    /// "Receive via link": browsers can upload files.
    pub fn start_web_receive(&self) {
        if self.offline {
            return;
        }
        if self.receive_id.get().is_some() || self.pending.borrow().is_some() {
            self.toast(&tr("gtk.web.notWhileReceiving"));
            return;
        }
        *self.web.borrow_mut() = WebState::Receive;
        self.start_network();
        self.ui().web_page.rebuild(self);
        self.show_page(Page::Web);
    }

    pub fn set_web_pin(&self, pin: Option<String>) {
        if let WebState::Share { pin: current, .. } = &mut *self.web.borrow_mut() {
            *current = pin;
        }
        self.start_network();
    }

    pub fn stop_web(&self) {
        *self.web.borrow_mut() = WebState::Off;
        self.start_network();
        self.go_back();
    }

    pub fn answer_web_request(&self, session_id: &str, accept: bool) {
        if let WebState::Share { requests, .. } = &mut *self.web.borrow_mut()
            && let Some(request) = requests
                .iter_mut()
                .find(|request| request.session_id == session_id)
            && let WebRequestState::Pending(_) = request.state
        {
            let state = match accept {
                true => WebRequestState::Accepted,
                false => WebRequestState::Declined,
            };
            if let WebRequestState::Pending(decision_tx) =
                std::mem::replace(&mut request.state, state)
            {
                let _ = decision_tx.send(accept);
            }
        }
        self.ui().web_page.refresh(self);
    }

    fn handle_web_event(&self, event: WebDownloadEvent) {
        match event {
            WebDownloadEvent::PrepareDownload {
                ip,
                session_id,
                user_agent,
                decision_tx,
            } => {
                let auto_accept = self.settings.borrow().share_via_link_auto_accept;
                let mut web = self.web.borrow_mut();
                let WebState::Share { requests, .. } = &mut *web else {
                    let _ = decision_tx.send(false);
                    return;
                };
                let state = match auto_accept {
                    true => {
                        let _ = decision_tx.send(true);
                        WebRequestState::Accepted
                    }
                    false => WebRequestState::Pending(decision_tx),
                };
                requests.push(WebRequest {
                    session_id,
                    ip: ip.to_string(),
                    user_agent: user_agent.map(|agent| util::single_line(&agent)),
                    state,
                });
                drop(web);
                if !auto_accept {
                    self.notify(
                        "web",
                        "LocalSend",
                        &tr_args("gtk.web.downloadRequest", &[("ip", &ip.to_string())]),
                        &[],
                    );
                }
                self.ui().web_page.refresh(self);
            }
            WebDownloadEvent::FileDownload {
                file_id,
                content_tx,
                ..
            } => {
                let web = self.web.borrow();
                let WebState::Share { sources, .. } = &*web else {
                    return;
                };
                let content = match sources.get(&file_id) {
                    Some(FileSource::Path(path)) => FileContent::Path(path.clone()),
                    Some(FileSource::Bytes(bytes)) => {
                        let (tx, rx) = mpsc::channel(1);
                        let _ = tx.try_send(bytes.clone());
                        FileContent::Stream(rx)
                    }
                    // Dropping the responder fails the download.
                    None => return,
                };
                let _ = content_tx.send(content);
            }
        }
    }

    // ----- favorites ---------------------------------------------------------

    pub fn is_favorite(&self, fingerprint: &str) -> bool {
        self.favorites.borrow().contains_fingerprint(fingerprint)
    }

    pub fn toggle_favorite(&self, device: &StatefulDevice) {
        let fingerprint = device.device.fingerprint.clone();
        {
            let mut favorites = self.favorites.borrow_mut();
            if favorites.contains_fingerprint(&fingerprint) {
                favorites
                    .items
                    .retain(|favorite| favorite.fingerprint != fingerprint);
            } else {
                let Some(http) = device.get_best_channel().and_then(DeviceChannel::http) else {
                    return;
                };
                favorites.items.push(Favorite {
                    id: uuid::Uuid::new_v4().to_string(),
                    fingerprint,
                    ip: http.host.clone(),
                    port: http.port,
                    alias: util::single_line(&device.device.alias),
                    custom_alias: false,
                });
            }
            if !self.offline
                && let Err(err) = favorites.save()
            {
                drop(favorites);
                self.toast(&format!("{err:#}"));
            }
        }
        self.ui().send_page.refresh_devices(self);
    }

    pub fn save_favorites(&self) {
        if self.offline {
            return;
        }
        if let Err(err) = self.favorites.borrow().save() {
            self.toast(&format!("{err:#}"));
        }
    }

    /// Reaches a device by address (a favorite or a manually entered one)
    /// and sends the selection to it. `expected` is the fingerprint saved
    /// with a favorite: another device answering at its address gets nothing.
    pub fn send_to_address(self: &Rc<Self>, host: String, port: u16, expected: Option<String>) {
        if self.selection.borrow().is_empty() {
            widgets::message(
                self.window.upcast_ref(),
                &tr("dialogs.noFiles.title"),
                &tr("dialogs.noFiles.content"),
            );
            return;
        }
        let Some(discovery) = self.network.discovery() else {
            self.toast(&tr("general.offline"));
            return;
        };
        let protocol = self.protocol();
        self.toast(&tr_args("gtk.send.connecting", &[("host", &host)]));
        let task = runtime().spawn(async move { discovery.discover(&host, port, protocol).await });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = task.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(Ok(Some(device))) => {
                    let other_device = expected.as_deref().is_some_and(|expected| {
                        !expected.is_empty()
                            && !expected.eq_ignore_ascii_case(&device.device.fingerprint)
                    });
                    if other_device {
                        widgets::message(
                            app.window.upcast_ref(),
                            &tr("gtk.send.otherDevice.title"),
                            &tr_args(
                                "gtk.send.otherDevice.text",
                                &[("name", &util::single_line(&device.device.alias))],
                            ),
                        );
                    } else {
                        app.send_to_device(&device);
                    }
                }
                Ok(Ok(None)) => app.toast(&tr("sendTab.thisDevice")),
                Ok(Err(err)) => widgets::message(
                    app.window.upcast_ref(),
                    &tr("gtk.send.unreachable"),
                    &format!("{err}\n\n{}", tr("sendTab.help")),
                ),
                Err(err) => app.toast(&err.to_string()),
            }
        });
    }

    // ----- history -----------------------------------------------------------

    pub fn save_history(&self) {
        if self.offline {
            return;
        }
        if let Err(err) = self.history.borrow().save() {
            self.toast(&format!("{err:#}"));
        }
    }

    pub fn open_path(&self, path: &std::path::Path) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        let weak = self.weak();
        let shown = path.display().to_string();
        launcher.launch(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if result.is_err()
                && let Some(app) = weak.upgrade()
            {
                widgets::message(
                    app.window.upcast_ref(),
                    &tr("dialogs.cannotOpenFile.title"),
                    &tr_args("dialogs.cannotOpenFile.content", &[("file", &shown)]),
                );
            }
        });
    }

    pub fn show_in_folder(&self, path: &std::path::Path) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        launcher.open_containing_folder(Some(&self.window), gio::Cancellable::NONE, |_| {});
    }

    pub fn open_uri(&self, uri: &str) {
        gtk::UriLauncher::new(uri).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
    }

    pub fn copy(&self, text: &str) {
        self.window.clipboard().set_text(text);
        self.toast(&tr("general.copiedToClipboard"));
    }
}

/// The text of a "message request": a single text file whose content is
/// included as a preview, so there is nothing left to transfer.
fn message_of(files: &HashMap<String, FileDto>) -> Option<&str> {
    if files.len() != 1 {
        return None;
    }
    let file = files.values().next()?;
    if file.file_type != "text" && !file.file_type.starts_with("text/") {
        return None;
    }
    file.preview.as_deref()
}

pub fn logo_texture() -> gtk::gdk::Texture {
    let bytes = glib::Bytes::from_static(include_bytes!("../../data/logo-256.png"));
    gtk::gdk::Texture::from_bytes(&bytes).expect("embedded logo is a valid PNG")
}
