use compositors::niri;
use config::{Config, Edge, Source};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, DisplayEvent, DisplayId, Entity, Global,
    IntoElement, ParentElement, PlatformDisplay, QuitMode, Render, Size, Styled, Window,
    WindowBounds, WindowKind, WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, rgb,
};
use gpui_platform::application;
use std::collections::HashMap;
use std::env;
use std::fs::{File, TryLockError};
use std::io;
use std::path::PathBuf;
use std::rc::Rc;

mod backdrop;
mod battery;
mod bluetooth;
mod bluez;
mod brightness;
mod caffeine;
mod calendar;
mod clock;
mod compositors;
mod config;
mod control_centre;
mod dither;
mod icon;
mod ipc;
mod keyboard;
mod media;
mod mpris;
mod network;
mod niri_state;
mod nm;
mod notifyd;
mod outputs;
mod plugins;
mod pulse;
mod session;
mod theme;
mod toasts;
mod upower;
mod volume;
mod wallpaper;
mod window_title;
mod workspaces;

use futures::StreamExt;
use futures::channel::mpsc;
use niri_state::NiriState;
use theme::BAR_HEIGHT;

/// Each system service watched once, shared by every bar and the panel.
#[derive(Clone)]
pub struct Services {
    pub network: Entity<network::NetworkState>,
    pub bluetooth: Entity<bluetooth::BluetoothState>,
    pub volume: Entity<volume::VolumeState>,
    pub media: Entity<media::MediaState>,
    pub battery: Entity<battery::BatteryState>,
}

impl Global for Services {}

/// The loaded config, readable from any view.
pub struct Settings(pub Config);

impl Global for Settings {}

struct Bar {
    clock: Entity<clock::Clock>,
    media: Entity<media::Media>,
    workspaces: Entity<workspaces::Workspaces>,
    title: Entity<window_title::WindowTitle>,
    network: Entity<network::Network>,
    bluetooth: Entity<bluetooth::Bluetooth>,
    volume: Entity<volume::Volume>,
    battery: Entity<battery::Battery>,
    keyboard: Entity<keyboard::KeyboardLayout>,
    toasts: Entity<toasts::Toasts>,
}

impl Bar {
    fn new(
        state: Entity<NiriState>,
        toasts: Entity<toasts::Toasts>,
        output: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Re-render when optional widgets appear or disappear so flex gaps stay even.
        let services = cx.global::<Services>().clone();
        cx.observe(&toasts, |_, _, cx| cx.notify()).detach();
        cx.observe(&services.bluetooth, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&services.media, |_, _, cx| cx.notify()).detach();
        cx.observe(&state, |_, _, cx| cx.notify()).detach();

        Self {
            toasts,
            clock: cx.new(clock::Clock::new),
            media: cx.new(|cx| media::Media::new(services.media, cx)),
            workspaces: cx.new(|cx| workspaces::Workspaces::new(state.clone(), output.clone(), cx)),
            title: cx.new(|cx| window_title::WindowTitle::new(state.clone(), output, cx)),
            network: cx.new(|cx| network::Network::new(services.network, cx)),
            bluetooth: cx.new(|cx| bluetooth::Bluetooth::new(services.bluetooth, cx)),
            volume: cx.new(|cx| volume::Volume::new(services.volume, cx)),
            battery: cx.new(|cx| battery::Battery::new(services.battery, cx)),
            keyboard: cx.new(|cx| keyboard::KeyboardLayout::new(state, cx)),
        }
    }
}

impl Render for Bar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dnd = self.toasts.read(cx).dnd();
        let show_media = self.media.read(cx).is_visible(cx);
        let show_bluetooth = self.bluetooth.read(cx).is_visible(cx);
        let show_keyboard = self.keyboard.read(cx).is_visible(cx);
        let bar = div()
            .size_full()
            .flex()
            .items_center()
            .px(px(16.))
            .bg(rgb(theme::CANVAS));

        // The border faces the windows.
        let bar = match cx.global::<Settings>().0.bar.edge {
            Edge::Top => bar.border_b_1(),
            Edge::Bottom => bar.border_t_1(),
        };

        // Equivalent of GTK's CenterBox: the two flex_1 sides share the leftover
        // space equally, so the middle child stays centred on the screen.
        bar.border_color(rgb(theme::HAIRLINE))
            .font_family(theme::MONO_FONT)
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.clock.clone())
                    .children(show_media.then(|| self.media.clone())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(self.workspaces.clone())
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(px(16.))
                    .children(dnd.then(|| {
                        div()
                            .text_color(rgb(theme::ACCENT))
                            .text_size(px(11.))
                            .child("DND")
                    }))
                    .child(self.network.clone())
                    .children(show_bluetooth.then(|| self.bluetooth.clone()))
                    .child(self.volume.clone())
                    .child(self.battery.clone())
                    .children(show_keyboard.then(|| self.keyboard.clone())),
            )
    }
}

/// Every open bar, keyed by the display it sits on, plus the niri state they
/// share. `None` marks a bar whose window is still opening.
struct Bars {
    state: Entity<NiriState>,
    /// Also keeps the notification daemon alive for the life of the app.
    toasts: Entity<toasts::Toasts>,
    centre: Entity<control_centre::ControlCentre>,
    windows: HashMap<DisplayId, Option<AnyWindowHandle>>,
}

impl Global for Bars {}

fn bar_options(display: DisplayId, edge: Edge) -> WindowOptions {
    let side = match edge {
        Edge::Top => Anchor::TOP,
        Edge::Bottom => Anchor::BOTTOM,
    };

    WindowOptions {
        titlebar: None,
        // A width of 0 lets the compositor stretch the surface between the
        // left and right anchors.
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: Size::new(px(0.), px(BAR_HEIGHT)),
        })),
        display_id: Some(display),
        app_id: Some("rs.ivy.bark".to_owned()),
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "bark".to_owned(),
            layer: Layer::Top,
            anchor: side | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(BAR_HEIGHT)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn open_bar(display: DisplayId, output: Option<String>, cx: &mut App) {
    // Before the bar's early return, so `reload` can add backdrops to bars
    // that are already open. It does nothing for a display that has one.
    backdrop::open(display, output.clone(), cx);

    let bars = cx.global_mut::<Bars>();
    if bars.windows.contains_key(&display) {
        return;
    }
    bars.windows.insert(display, None);
    let state = bars.state.clone();
    let toasts = bars.toasts.clone();
    let edge = cx.global::<Settings>().0.bar.edge;

    let window = cx.open_window(bar_options(display, edge), |_, cx| {
        cx.new(|cx| Bar::new(state, toasts, output, cx))
    });

    cx.spawn(async move |cx| match window.await {
        Ok(handle) => cx.update(|cx| {
            let handle = AnyWindowHandle::from(handle);
            match cx.global_mut::<Bars>().windows.get_mut(&display) {
                Some(slot) => *slot = Some(handle),
                // The display went away while the window was opening.
                None => remove_window(handle, "bar", cx),
            }
        }),
        Err(error) => cx.update(|cx| {
            eprintln!("couldn't open a bar on display {display:?}: {error:#}");
            let bars = cx.global_mut::<Bars>();
            bars.windows.remove(&display);

            // Without any bar there is nothing to show, so say why and exit
            // rather than idle invisibly (e.g. no wlr-layer-shell support).
            if bars.windows.is_empty() {
                cx.quit();
            }
        }),
    })
    .detach();
}

fn remove_window(handle: AnyWindowHandle, label: &str, cx: &mut App) {
    // Fails if the compositor already closed the surface; nothing to do then.
    if handle
        .update(cx, |_, window, _| window.remove_window())
        .is_err()
    {
        eprintln!("{label} window was already closed");
    }
}

fn close_bar(display: DisplayId, cx: &mut App) {
    if let Some(Some(handle)) = cx.global_mut::<Bars>().windows.remove(&display) {
        remove_window(handle, "bar", cx);
    }
}

/// Opens a bar on each of `displays`, matched to niri outputs by name.
fn open_bars(displays: Vec<Rc<dyn PlatformDisplay>>, cx: &mut App) {
    let names = cx.background_spawn(async { niri::output_names() });

    cx.spawn(async move |cx| {
        let names = names.await.unwrap_or_else(|error| {
            eprintln!("couldn't list niri outputs: {error}");
            Vec::new()
        });

        cx.update(|cx| {
            for display in displays {
                let output = display
                    .uuid()
                    .ok()
                    .and_then(|uuid| outputs::output_for(uuid, &names));

                if output.is_none() {
                    eprintln!(
                        "no niri output matches display {:?}; showing all workspaces",
                        display.id()
                    );
                }

                open_bar(display.id(), output, cx);
            }
        });
    })
    .detach();
}

/// Re-reads the config. A broken file keeps the running config and reports
/// why; an edge change reopens the bars.
fn reload(cx: &mut App) -> Result<(), String> {
    let config = config::load().map_err(|error| format!("{error:#}"))?;
    let (plugin_settings, unknown) =
        plugins::parse(&config.plugins).map_err(|error| format!("{error:#}"))?;
    let edge_changed = config.bar.edge != cx.global::<Settings>().0.bar.edge;
    let old_wallpaper = cx.global::<Settings>().0.wallpaper.clone();
    let wallpaper_changed = config.wallpaper != old_wallpaper;
    let wallpaper = config.wallpaper.clone();
    cx.set_global(Settings(config));
    cx.set_global(plugin_settings);
    warn_unknown_plugins(&unknown);

    if edge_changed {
        let displays: Vec<_> = cx.global::<Bars>().windows.keys().copied().collect();
        for display in displays {
            close_bar(display, cx);
        }
        open_bars(cx.displays(), cx);
    }

    if wallpaper_changed {
        // Backdrops read the settings when they render, so a new generation
        // is what makes them pick up the change.
        backdrop::apply(&wallpaper, cx);
        match (old_wallpaper.source, wallpaper.source) {
            (old, new) if old == new => {}
            (_, Source::None) => backdrop::close_all(cx),
            // Opens only the backdrops that are missing; the bars stay put.
            _ => open_bars(cx.displays(), cx),
        }
    }

    cx.refresh_windows();
    Ok(())
}

fn warn_unknown_plugins(unknown: &[String]) {
    for name in unknown {
        eprintln!("no plugin named {name} in this build; [plugins.{name}] ignored");
    }
}

fn run_command(command: ipc::Command, cx: &mut App) {
    let toasts = cx.global::<Bars>().toasts.clone();

    match command {
        ipc::Command::Dismiss => toasts.update(cx, toasts::Toasts::dismiss_newest),
        ipc::Command::DismissAll => toasts.update(cx, toasts::Toasts::dismiss_all),
        ipc::Command::Dnd => toasts.update(cx, toasts::Toasts::toggle_dnd),
        ipc::Command::ControlCentre => {
            let centre = cx.global::<Bars>().centre.clone();
            centre.update(cx, control_centre::ControlCentre::toggle);
        }
        ipc::Command::WallpaperNext => backdrop::next(cx),
        ipc::Command::Reload => {
            if let Err(error) = reload(cx) {
                eprintln!("reload failed: {error}");
            }
        }
    }
}

/// Serves `bark msg` and runs what arrives on the foreground executor.
fn listen(cx: &mut App) {
    let (sender, mut requests) = mpsc::unbounded();

    cx.spawn(async move |cx| {
        // Held for as long as this task runs, so the service stays up.
        let _connection = match cx.background_spawn(ipc::serve(sender)).await {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("bark msg won't work: {error}");
                return;
            }
        };

        while let Some(request) = requests.next().await {
            cx.update(|cx| match request {
                ipc::Request::Run(command) => run_command(command, cx),
                ipc::Request::Reload(reply) => {
                    let _ = reply.send(reload(cx));
                }
            });
        }
    })
    .detach();
}

fn start(cx: &mut App) {
    // GPUI quits on Linux when the last window closes by default; Bark closes
    // every bar when the edge changes or all outputs go away, and must live on.
    cx.set_quit_mode(QuitMode::Explicit);

    let config = config::load().unwrap_or_else(|error| {
        eprintln!("config ignored, using defaults: {error:#}");
        Config::default()
    });
    let (plugin_settings, unknown) = plugins::parse(&config.plugins).unwrap_or_else(|error| {
        eprintln!("plugin config ignored, using defaults: {error:#}");
        (plugins::Settings::default(), Vec::new())
    });
    cx.set_global(Settings(config));
    cx.set_global(plugin_settings);
    warn_unknown_plugins(&unknown);

    let services = Services {
        network: cx.new(network::NetworkState::new),
        bluetooth: cx.new(bluetooth::BluetoothState::new),
        volume: cx.new(volume::VolumeState::new),
        media: cx.new(media::MediaState::new),
        battery: cx.new(battery::BatteryState::new),
    };
    cx.set_global(services);

    let state = cx.new(NiriState::new);
    let toasts = cx.new(|cx| toasts::Toasts::new(state.clone(), cx));
    let centre = cx.new(|_| control_centre::ControlCentre::new(state.clone(), toasts.clone()));
    cx.set_global(Bars {
        state,
        toasts,
        centre,
        windows: HashMap::new(),
    });

    backdrop::init(cx);
    listen(cx);

    let displays = cx.displays();
    open_bars(displays, cx);

    cx.observe_displays(|event, cx| match event {
        DisplayEvent::Added(id) => {
            if let Some(display) = cx.find_display(id) {
                open_bars(vec![display], cx);
            }
        }
        DisplayEvent::Removed(id) => {
            close_bar(id, cx);
            backdrop::close(id, cx);
        }
        _ => {}
    })
    .detach();
}

/// GTK used to keep Bark to one process through its application ID. GPUI has
/// no equivalent, so hold an exclusive file lock for the life of the process.
/// Returns `Ok(None)` when another Bark already holds the lock.
fn instance_lock() -> io::Result<Option<File>> {
    let dir = env::var_os("XDG_RUNTIME_DIR").map_or_else(env::temp_dir, PathBuf::from);
    let file = File::create(dir.join("bark.lock"))?;

    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// `bark msg <command>`: sends one command to the running Bark.
fn msg(args: &[String]) -> i32 {
    let Some(command) = args.first().and_then(|arg| ipc::Command::parse(arg)) else {
        eprintln!("{}", ipc::Command::USAGE);
        return 2;
    };

    match ipc::send(command) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("bark: {error:#}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("msg") {
        std::process::exit(msg(&args[1..]));
    }

    // Bound to a name (not `_`) so the lock lives until `main` returns.
    let _lock = match instance_lock() {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            eprintln!("bark is already running");
            return;
        }
        Err(error) => {
            eprintln!("couldn't check for a running bark ({error}); starting anyway");
            None
        }
    };

    application().run(start);
}
