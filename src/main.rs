use compositors::niri;
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, DisplayEvent, DisplayId, Entity, Global,
    IntoElement, ParentElement, PlatformDisplay, Render, Size, Styled, Window, WindowBounds,
    WindowKind, WindowOptions, div,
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

mod battery;
mod bluetooth;
mod bluez;
mod clock;
mod compositors;
mod dither;
mod keyboard;
mod media;
mod mpris;
mod network;
mod niri_state;
mod nm;
mod notifyd;
mod outputs;
mod pulse;
mod theme;
mod toasts;
mod upower;
mod volume;
mod window_title;
mod workspaces;

use niri_state::NiriState;
use theme::BAR_HEIGHT;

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
}

impl Bar {
    fn new(state: Entity<NiriState>, output: Option<String>, cx: &mut Context<Self>) -> Self {
        Self {
            clock: cx.new(clock::Clock::new),
            media: cx.new(media::Media::new),
            workspaces: cx.new(|cx| workspaces::Workspaces::new(state.clone(), output.clone(), cx)),
            title: cx.new(|cx| window_title::WindowTitle::new(state.clone(), output, cx)),
            network: cx.new(network::Network::new),
            bluetooth: cx.new(bluetooth::Bluetooth::new),
            volume: cx.new(volume::Volume::new),
            battery: cx.new(battery::Battery::new),
            keyboard: cx.new(|cx| keyboard::KeyboardLayout::new(state, cx)),
        }
    }
}

impl Render for Bar {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // Equivalent of GTK's CenterBox: the two flex_1 sides share the leftover
        // space equally, so the middle child stays centred on the screen.
        div()
            .size_full()
            .flex()
            .items_center()
            .px(px(16.))
            .bg(rgb(theme::CANVAS))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .font_family(theme::MONO_FONT)
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(self.clock.clone())
                    .child(self.media.clone()),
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
                    .child(self.network.clone())
                    .child(self.bluetooth.clone())
                    .child(self.volume.clone())
                    .child(self.battery.clone())
                    .child(self.keyboard.clone()),
            )
    }
}

/// Every open bar, keyed by the display it sits on, plus the niri state they
/// share. `None` marks a bar whose window is still opening.
struct Bars {
    state: Entity<NiriState>,
    /// Kept here so the notification daemon lives as long as the app.
    _toasts: Entity<toasts::Toasts>,
    windows: HashMap<DisplayId, Option<AnyWindowHandle>>,
}

impl Global for Bars {}

fn bar_options(display: DisplayId) -> WindowOptions {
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
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(BAR_HEIGHT)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn open_bar(display: DisplayId, output: Option<String>, cx: &mut App) {
    let bars = cx.global_mut::<Bars>();
    if bars.windows.contains_key(&display) {
        return;
    }
    bars.windows.insert(display, None);
    let state = bars.state.clone();

    let window = cx.open_window(bar_options(display), |_, cx| {
        cx.new(|cx| Bar::new(state, output, cx))
    });

    cx.spawn(async move |cx| match window.await {
        Ok(handle) => cx.update(|cx| {
            let handle = AnyWindowHandle::from(handle);
            match cx.global_mut::<Bars>().windows.get_mut(&display) {
                Some(slot) => *slot = Some(handle),
                // The display went away while the window was opening.
                None => remove_window(handle, cx),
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

fn remove_window(handle: AnyWindowHandle, cx: &mut App) {
    // Fails if the compositor already closed the surface; nothing to do then.
    if handle
        .update(cx, |_, window, _| window.remove_window())
        .is_err()
    {
        eprintln!("bar window was already closed");
    }
}

fn close_bar(display: DisplayId, cx: &mut App) {
    if let Some(Some(handle)) = cx.global_mut::<Bars>().windows.remove(&display) {
        remove_window(handle, cx);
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

fn start(cx: &mut App) {
    let state = cx.new(NiriState::new);
    let toasts = cx.new(|cx| toasts::Toasts::new(state.clone(), cx));
    cx.set_global(Bars {
        state,
        _toasts: toasts,
        windows: HashMap::new(),
    });

    let displays = cx.displays();
    open_bars(displays, cx);

    cx.observe_displays(|event, cx| match event {
        DisplayEvent::Added(id) => {
            if let Some(display) = cx.find_display(id) {
                open_bars(vec![display], cx);
            }
        }
        DisplayEvent::Removed(id) => close_bar(id, cx),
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

fn main() {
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
