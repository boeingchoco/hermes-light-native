//! Hermes Light Native: a remote-only client for Hermes, drawn by the GPU without a browser engine.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod appearance;
mod approval;
mod callout;
mod chat;
mod composer;
mod connect;
mod dialogs;
mod fatal;
mod i18n;
mod ime;
mod log_file;
mod math;
mod media;
mod model_menu;
mod outbox;
mod place;
mod plugin_screens;
mod plugins;
mod prefs;
mod prompts;
mod rows;
mod server;
mod settings;
mod sidebar;
#[cfg(windows)]
mod single;
mod theme;
mod time;
mod ui;
mod workspace;

use chat::Unsent;
use connect::{Connect, ConnectEvent};
use gpui_kit::*;
use hermes_client::store::{Connection, Store};
use i18n::{t, ta, tab};
use prefs::Env;
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use workspace::{Workspace, WorkspaceEvent};

enum Screen {
    Connect(Entity<Connect>),
    Workspace(Entity<Workspace>),
}

/// The window content: the connect screen or the signed-in workspace.
struct Root {
    store: Arc<Store>,
    screen: Screen,
    /// Unsent messages and files by connection, while its workspace is closed.
    unsent: HashMap<String, Vec<Unsent>>,
    /// Alive while the question before closing is on the screen.
    closing: Weak<()>,
    focus: ime::FocusWatch,
    _screen: Subscription,
    _subscriptions: Vec<Subscription>,
}

impl Root {
    fn new(store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (screen, subscription) = match first_connection(&store) {
            Some(connection) => Self::workspace(connection, Vec::new(), &store, window, cx),
            None => Self::connect(None, &store, window, cx),
        };
        let subscriptions = vec![
            cx.observe_window_appearance(window, |_, _, cx| theme::paint(cx)),
            cx.observe_window_bounds(window, |_, window, cx| place::remember(window, cx)),
            cx.on_app_quit(|this, cx| {
                // Windows logs off without closing the window first.
                if let Screen::Workspace(workspace) = &this.screen {
                    workspace.update(cx, |workspace, cx| workspace.save_drafts(cx));
                }
                prefs::save_now(cx);
                this.store.flush();
                std::future::ready(())
            }),
            cx.on_system_wake({
                let this = cx.entity().downgrade();
                move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Screen::Workspace(workspace) = &this.screen {
                            workspace.read(cx).wake(cx);
                        }
                    });
                }
            }),
        ];
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx)).unwrap_or(true)
        });
        Self {
            store,
            screen,
            unsent: HashMap::new(),
            closing: Weak::new(),
            focus: ime::FocusWatch::default(),
            _screen: subscription,
            _subscriptions: subscriptions,
        }
    }

    /// Words outlive the window in the settings. Files that are not sent do not, so the user decides.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Nobody gets back to the files of a machine that was removed.
        let machines = self.store.list();
        self.unsent.retain(|id, _| machines.iter().any(|machine| machine.id == *id));
        let here = match &self.screen {
            Screen::Workspace(workspace) => workspace.read(cx).needs_window(cx),
            Screen::Connect(_) => false,
        };
        if !here && !self.unsent.values().flatten().any(Unsent::needs_window) {
            return true;
        }
        if self.closing.upgrade().is_none() {
            let open = Rc::new(());
            self.closing = Rc::downgrade(&open);
            let (title, text) = (t("attach.close_title"), t("attach.close_text"));
            dialogs::confirm(title, text, t("attach.close_yes"), true, window, cx, move |window, _| {
                let _open = &open;
                window.remove_window();
            });
        }
        false
    }

    fn connect(
        again: Option<Connection>,
        store: &Arc<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Screen, Subscription) {
        theme::go(None, cx);
        let view = cx.new(|cx| Connect::new(store.clone(), again, window, cx));
        let subscription = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            ConnectEvent::Done(connection) => {
                let unsent = this.unsent.remove(&connection.id).unwrap_or_default();
                (this.screen, this._screen) = Self::workspace(connection.clone(), unsent, &this.store, window, cx);
                cx.notify();
            }
        });
        (Screen::Connect(view), subscription)
    }

    fn workspace(
        connection: Connection,
        unsent: Vec<Unsent>,
        store: &Arc<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Screen, Subscription) {
        let id = connection.id.clone();
        let view = cx.new(|cx| Workspace::new(connection, unsent, store.clone(), window, cx));
        let subscription = cx.subscribe_in(&view, window, move |this, workspace, event, window, cx| {
            let left = workspace.update(cx, |workspace, cx| workspace.take_unsent(cx));
            if !left.is_empty() {
                this.unsent.insert(id.clone(), left);
            }
            let (target, again) = match event {
                WorkspaceEvent::SignIn => (Some(id.clone()), true),
                WorkspaceEvent::Switch(target) => (target.clone(), false),
            };
            let connection = this.store.list().into_iter().find(|c| Some(&c.id) == target.as_ref());
            window.close_all_dialogs_now(cx);
            // They lead to chats of the workspace that ends here.
            gpui_kit::component::WindowExt::remove_notification::<Unsent>(window, cx);
            plugins::forget_notes(window, cx);
            (this.screen, this._screen) = match connection {
                Some(connection) if !again && has_sign_in(&connection) => {
                    if let Err(error) = this.store.set_last_used(&connection.id) {
                        log::warn!("{error}");
                    }
                    let unsent = this.unsent.remove(&connection.id).unwrap_or_default();
                    Self::workspace(connection, unsent, &this.store, window, cx)
                }
                connection => Self::connect(connection, &this.store, window, cx),
            };
            cx.notify();
        });
        (Screen::Workspace(view), subscription)
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus.check(window, cx);
        div()
            .size_full()
            .font(theme::with_fallback(gpui_kit::component::Theme::global(cx).font_family.clone()))
            .bg(theme::Tokens::get(cx).canvas)
            .on_action(|_: &actions::Larger, _, cx| settings::step_text_size(true, cx))
            .on_action(|_: &actions::Smaller, _, cx| settings::step_text_size(false, cx))
            .on_action(|_: &actions::NormalSize, _, cx| settings::set_text_size(100, cx))
            .on_action(|_: &actions::ToggleMode, _, cx| theme::toggle_mode(cx))
            .child(match &self.screen {
                Screen::Connect(view) => view.clone().into_any_element(),
                Screen::Workspace(view) => view.clone().into_any_element(),
            })
    }
}

trait CloseDialogs {
    fn close_all_dialogs_now(&mut self, cx: &mut App);
}

impl CloseDialogs for Window {
    fn close_all_dialogs_now(&mut self, cx: &mut App) {
        gpui_kit::component::WindowExt::close_all_dialogs(self, cx);
    }
}

/// The connection that the app opens with.
fn first_connection(store: &Store) -> Option<Connection> {
    let last = store.last_used()?;
    store.list().into_iter().find(|connection| connection.id == last && has_sign_in(connection))
}

fn has_sign_in(connection: &Connection) -> bool {
    connection.credential != hermes_client::auth::Credential::None
}

/// Also the font of words in formulas.
static PRETENDARD: &[u8] = include_bytes!("../../../assets/fonts/Pretendard-Regular.otf");
static PRETENDARD_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Pretendard-Bold.otf");

fn load_fonts(cx: &App) -> Result<()> {
    macro_rules! font {
        ($name:literal) => {
            Cow::Borrowed(include_bytes!(concat!("../../../assets/fonts/", $name)).as_slice())
        };
    }
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(PRETENDARD),
        font!("Pretendard-Medium.otf"),
        font!("Pretendard-SemiBold.otf"),
        Cow::Borrowed(PRETENDARD_BOLD),
        font!("Oswald.ttf"),
        font!("JetBrainsMono-Regular.ttf"),
        font!("JetBrainsMono-Bold.ttf"),
    ])
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(hermes_plugin_host::ARG.as_ref()) {
        std::process::exit(i32::from(!hermes_plugin_host::run()));
    }
    let dir = prefs::data_dir();
    i18n::set_language(prefs::load(&dir).language);
    // Before anything is written: a second start must not touch the files of the running copy.
    #[cfg(windows)]
    let mut show = match single::claim(&dir) {
        single::Claim::First(show) => show,
        single::Claim::Shown => return,
        single::Claim::Stuck => fatal::quit(i18n::t("start.stuck")),
    };
    log_file::start(&dir);
    // Read again: a copy that was about to end has saved its last drafts by now.
    let prefs = match prefs::take(&dir) {
        Ok(prefs) => prefs,
        Err(error) => fatal::quit(&tab("start.no_settings", error, dir.display())),
    };
    let store = match Store::open(&dir) {
        Ok(store) => Arc::new(store),
        Err(error) => fatal::quit(&tab("start.no_store", error, dir.display())),
    };
    let start = move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("net")
            .enable_all()
            .build()
            .expect("the network runtime starts");
        let handle = rt.handle().clone();
        gpui_kit::application().with_assets(ui::AppAssets).run(move |cx| {
            cx.set_app_identity("HermesLightNative", "Hermes Light Native");
            if let Err(error) = load_fonts(cx) {
                log::error!("cannot load the fonts: {error}");
            }
            gpui_kit::init(cx);
            actions::bind(cx);
            let options = place::options(&prefs, cx);
            #[cfg(windows)]
            let wanted = options.window_bounds.filter(|_| prefs.window.is_some());
            let place = first_connection(&store).map(|connection| workspace::last_place(&connection, &prefs));
            cx.set_global(Env { rt: handle, dir, prefs });
            theme::start(place, cx);
            let at_the_end = store.clone();
            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                #[cfg(windows)]
                if let Some(wanted) = wanted {
                    place::undo_scaling(wanted, window);
                }
                cx.new(|cx| Root::new(store, window, cx))
            });
            cx.spawn(async move |_| {
                if let Err(error) = window.await {
                    fatal::quit(&ta("start.no_window", format!("{error:#}")));
                }
            })
            .detach();
            cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    let store = at_the_end.clone();
                    // Later: the closed chats still hand over their drafts.
                    cx.defer(move |cx| {
                        prefs::save_now(cx);
                        store.flush();
                        cx.quit();
                    });
                }
            })
            .detach();
            #[cfg(windows)]
            cx.spawn(async move |cx| {
                while show.next().await {
                    let shown = cx.update(|cx| {
                        let mut shown = false;
                        for window in cx.windows() {
                            shown |= window.update(cx, |_, window, _| window.activate_window()).is_ok();
                        }
                        shown
                    });
                    if shown {
                        show.done();
                    }
                }
            })
            .detach();
            cx.activate(true);
        });
        // Not longer: a look-up of a server name can take many seconds, and the next start would have to wait for it.
        rt.shutdown_timeout(std::time::Duration::from_secs(1));
    };
    // Without a usable graphics device GPUI panics before there is a window.
    if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(start)) {
        let text = panic.downcast_ref::<String>().map(String::as_str).or(panic.downcast_ref::<&str>().copied());
        fatal::quit(&ta("start.no_window", text.unwrap_or_default()));
    }
}
