use gpui::{
    App, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Render, Size, Styled,
    Window, WindowBounds, WindowKind, WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, rgb,
};
use gpui_platform::application;
use std::env;
use std::fs::{File, TryLockError};
use std::io;
use std::path::PathBuf;

mod battery;
mod clock;
mod compositors;
mod dither;
mod theme;
mod upower;
mod workspaces;

use theme::BAR_HEIGHT;

struct Bar {
    clock: Entity<clock::Clock>,
    workspaces: Entity<workspaces::Workspaces>,
    battery: Entity<battery::Battery>,
}

impl Bar {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            clock: cx.new(clock::Clock::new),
            workspaces: cx.new(workspaces::Workspaces::new),
            battery: cx.new(battery::Battery::new),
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
            .child(div().flex_1().child(self.clock.clone()))
            .child(self.workspaces.clone())
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .child(self.battery.clone()),
            )
    }
}

fn open_bar(cx: &mut App) {
    let options = WindowOptions {
        titlebar: None,
        // A width of 0 lets the compositor stretch the surface between the
        // left and right anchors.
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: Size::new(px(0.), px(BAR_HEIGHT)),
        })),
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
    };

    let window = cx.open_window(options, |_, cx| cx.new(Bar::new));

    // Without a window there is nothing to show, so say why and exit rather
    // than idle invisibly (e.g. a compositor without wlr-layer-shell).
    cx.spawn(async move |cx| {
        if let Err(error) = window.await {
            eprintln!("couldn't open the bar: {error:#}");
            cx.update(|cx| cx.quit());
        }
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

    application().run(open_bar);
}
