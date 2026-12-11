//! The control centre: toggles, sliders, media and session actions in one
//! panel under the bar (`bark msg control-centre`).

use crate::brightness::{self, Backlight};
use crate::icon::{self, Icon};
use crate::mpris::{self, Control, Playing};
use crate::niri_state::{self, NiriState};
use crate::plugins;
use crate::session::{self, Arm, SessionAction};
use crate::theme::{
    ACCENT, BORDER, CANVAS, DANGER, EMPHASIS, HAIRLINE, MONO_FONT, MUTED, PANEL, RAISED, SANS_FONT,
    STRONG, TEXT,
};
use crate::toasts::Toasts;
use crate::{
    Services, Settings, bluez, caffeine, calendar, clock, dither, media, nm, pulse, volume,
};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, Entity, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Pixels, Render, Size, StatefulInteractiveElement, Styled, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, rgb,
};
use jiff::ToSpan;
use jiff::tz::TimeZone;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const WIDTH: f32 = 384.0;
const GAP: f32 = 8.0;
/// Album art is drawn as `ART_CELLS` x `ART_CELLS` dithered cells.
const ART_CELLS: u32 = 36;
/// Rows the network and device lists show before scrolling.
const LIST_ROWS: f32 = 10.0;
const SIDECAR_WIDTH: f32 = 304.0;
/// How long a failed switch shows on its row.
const FAILED_FOR: Duration = Duration::from_secs(4);
const FAILED: &str = "Failed";
const LIST_ROW_HEIGHT: f32 = 32.0;

/// Maps a pointer x to a slider fraction, clamped to `0.0..=1.0`.
fn slider_value(x: f32, left: f32, width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    ((x - left) / width).clamp(0.0, 1.0)
}

/// The local path behind a `file://` art URL; other schemes aren't loaded.
fn art_path(url: &str) -> Option<PathBuf> {
    let url = url::Url::parse(url).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok()
}

/// Decodes the art and shrinks it to a grid of luminance values.
fn load_art(path: &std::path::Path) -> Option<Vec<f32>> {
    let image = image::open(path).ok()?;
    let small = image
        .resize_exact(ART_CELLS, ART_CELLS, image::imageops::FilterType::Triangle)
        .to_luma8();
    Some(small.pixels().map(|p| f32::from(p.0[0]) / 255.0).collect())
}

/// A soft blob, for when there is no art to show.
#[allow(clippy::cast_precision_loss)] // tiny grid
fn placeholder_art() -> Vec<f32> {
    let n = ART_CELLS as usize;
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32);
            let d = ((x - 0.35).powi(2) + (y - 0.4).powi(2)).sqrt();
            0.12 + 0.7 * (-d * 3.2).exp() + 0.1 * (x * 18.0 + y * 6.0).sin()
        })
        .collect()
}

enum Slot {
    Closed,
    Opening,
    Open(AnyWindowHandle),
}

/// Owns the panel window.
pub struct ControlCentre {
    state: Entity<NiriState>,
    toasts: Entity<Toasts>,
    window: Slot,
}

impl ControlCentre {
    pub fn new(state: Entity<NiriState>, toasts: Entity<Toasts>) -> Self {
        Self {
            state,
            toasts,
            window: Slot::Closed,
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.window, Slot::Closed) {
            Slot::Closed => self.open(cx),
            Slot::Opening => self.window = Slot::Opening,
            Slot::Open(handle) => {
                // If the compositor already closed it (output gone), open anew.
                if handle
                    .update(cx, |_, window, _| window.remove_window())
                    .is_err()
                {
                    self.open(cx);
                }
            }
        }
    }

    /// The panel removed its own window.
    fn forget(&mut self) {
        self.window = Slot::Closed;
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        self.window = Slot::Opening;

        let options = WindowOptions {
            titlebar: None,
            // Anchored to every edge: the compositor sizes it to the output's
            // usable area (below the bar), so clicks outside the panel land here.
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: Size::new(px(0.), px(0.)),
            })),
            display_id: niri_state::focused_display(&self.state, cx),
            app_id: Some("rs.ivy.bark".to_owned()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "bark-control-centre".to_owned(),
                layer: Layer::Overlay,
                anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                keyboard_interactivity: KeyboardInteractivity::Exclusive,
                ..Default::default()
            }),
            ..Default::default()
        };

        let centre = cx.entity();
        let toasts = self.toasts.clone();
        let window = cx.open_window(options, |window, cx| {
            cx.new(|cx| Panel::new(centre, toasts, window, cx))
        });

        cx.spawn(async move |this, cx| {
            let opened = window.await;
            let _ = this.update(cx, |this, _| match opened {
                Ok(handle) => this.window = Slot::Open(handle.into()),
                Err(error) => {
                    eprintln!("couldn't open the control centre: {error:#}");
                    this.window = Slot::Closed;
                }
            });
        })
        .detach();
    }
}

/// The list open under the tiles.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Wifi,
    Bluetooth,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slider {
    Volume,
    Brightness,
}

struct Panel {
    centre: Entity<ControlCentre>,
    toasts: Entity<Toasts>,
    services: Services,
    focus: FocusHandle,
    backlight: Option<Backlight>,
    caffeine: Option<bool>,
    shutdown: Arm,
    volume_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    brightness_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    dragging: Option<Slider>,
    volume_preview: Option<u32>,
    brightness_preview: Option<f32>,
    /// The art URL last asked for, and its grid once loaded.
    art: Option<(String, Option<Vec<f32>>)>,
    /// `None` until the calendars have been read.
    events: Option<Vec<calendar::Event>>,
    /// Months away from the current one.
    month_offset: i32,
    list: Option<List>,
    /// Saved networks in range; `None` until the first read.
    wifi: Option<Vec<nm::SavedWifi>>,
    /// The object path of the network or device being switched.
    pending: Option<String>,
    /// The object path of the network or device whose switch just failed.
    failed: Option<String>,
}

impl Panel {
    fn new(
        centre: Entity<ControlCentre>,
        toasts: Entity<Toasts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let services = cx.global::<Services>().clone();
        // A changed connection changes which saved network is active.
        cx.observe(&services.network, |this, _, cx| {
            if this.list == Some(List::Wifi) {
                Self::load_wifi(cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&services.bluetooth, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&services.volume, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&services.media, |_, _, cx| cx.notify()).detach();
        cx.observe(&toasts, |_, _, cx| cx.notify()).detach();

        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let panel = Self {
            centre,
            toasts,
            services,
            focus,
            backlight: brightness::read(),
            caffeine: None,
            shutdown: Arm::default(),
            volume_bounds: Rc::new(Cell::new(None)),
            brightness_bounds: Rc::new(Cell::new(None)),
            dragging: None,
            volume_preview: None,
            brightness_preview: None,
            art: None,
            events: None,
            month_offset: 0,
            list: None,
            wifi: None,
            pending: None,
            failed: None,
        };
        Self::refresh_caffeine(cx);
        Self::load_calendars(cx);
        panel
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        self.centre.update(cx, |centre, _| centre.forget());
    }

    fn toggle_list(&mut self, list: List, cx: &mut Context<Self>) {
        if self.list == Some(list) {
            self.list = None;
        } else {
            self.list = Some(list);
            if list == List::Wifi {
                Self::scan_wifi(cx);
            }
        }
        cx.notify();
    }

    /// Lists what the last scan found, then again after a fresh one.
    fn scan_wifi(cx: &mut Context<Self>) {
        Self::load_wifi(cx);
        cx.spawn(async move |this, cx| {
            if cx.background_spawn(nm::scan()).await.is_ok() {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |_, cx| Self::load_wifi(cx));
            }
        })
        .detach();
    }

    fn load_wifi(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let networks = cx.background_spawn(nm::wifi_networks()).await;
            let _ = this.update(cx, |this, cx| {
                let networks = networks.unwrap_or_else(|error| {
                    eprintln!("couldn't list wi-fi networks: {error:#}");
                    Vec::new()
                });
                if networks
                    .iter()
                    .any(|n| n.active && this.pending.as_ref() == Some(&n.connection))
                {
                    this.pending = None;
                }
                this.wifi = Some(networks);
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts switching `path`, forgetting an earlier failure.
    fn start(&mut self, path: String, cx: &mut Context<Self>) {
        self.failed = None;
        self.pending = Some(path);
        cx.notify();
    }

    /// Stops showing `path` as switching, unless something else started
    /// since; a failure shows on its row for a few seconds.
    fn settle(&mut self, path: &str, failed: bool, cx: &mut Context<Self>) {
        if self.pending.as_deref() != Some(path) {
            return;
        }
        self.pending = None;
        cx.notify();
        if !failed {
            return;
        }

        self.failed = Some(path.to_owned());
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FAILED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.failed.as_ref() == Some(&path) {
                    this.failed = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The row's status text while switching, after a failure, or when on.
    fn status(
        &self,
        path: &str,
        on: bool,
        switching: &'static str,
        on_text: &'static str,
    ) -> &'static str {
        if self.pending.as_deref() == Some(path) {
            switching
        } else if self.failed.as_deref() == Some(path) {
            FAILED
        } else if on {
            on_text
        } else {
            ""
        }
    }

    fn join_wifi(&mut self, connection: String, cx: &mut Context<Self>) {
        self.start(connection.clone(), cx);

        cx.spawn(async move |this, cx| {
            let saved = connection.clone();
            let result = cx
                .background_spawn(async move { nm::activate(&saved).await })
                .await;
            if let Err(error) = result {
                eprintln!("couldn't switch wi-fi network: {error:#}");
            } else {
                // Joining finishes later: the reload once it connects settles
                // it, so still joining after this long means it failed.
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
            }
            let _ = this.update(cx, |this, cx| this.settle(&connection, true, cx));
        })
        .detach();
    }

    fn switch_device(&mut self, device: bluez::Device, cx: &mut Context<Self>) {
        self.start(device.path.clone(), cx);

        cx.spawn(async move |this, cx| {
            let path = device.path.clone();
            let connect = !device.connected;
            let result = cx
                .background_spawn(async move { bluez::set_connected(&path, connect).await })
                .await;
            if let Err(error) = &result {
                eprintln!("couldn't switch {}: {error:#}", device.name);
            }
            let _ = this.update(cx, |this, cx| {
                this.settle(&device.path, result.is_err(), cx);
            });
        })
        .detach();
    }

    /// The open list's rows, or why it has none.
    fn list(&self, list: List, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = match list {
            List::Wifi => {
                let radio = self
                    .services
                    .network
                    .read(cx)
                    .state
                    .as_ref()
                    .map(|n| n.wireless);
                match (radio, &self.wifi) {
                    (None, _) => return list_note("NetworkManager unavailable"),
                    (Some(false), _) => return list_note("Wi-Fi is off"),
                    (_, None) => return list_note("Scanning"),
                    (_, Some(networks)) if networks.is_empty() => {
                        return list_note("No saved networks in range");
                    }
                    (_, Some(networks)) => networks
                        .iter()
                        .map(|network| {
                            let status = self.status(
                                &network.connection,
                                network.active,
                                "Joining",
                                "Connected",
                            );
                            let (connection, active) = (network.connection.clone(), network.active);
                            list_row(
                                network.name.clone(),
                                Some(f32::from(network.strength) / 100.0),
                                status,
                                network.active,
                                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if !active {
                                        this.join_wifi(connection.clone(), cx);
                                    }
                                }),
                            )
                        })
                        .collect(),
                }
            }
            List::Bluetooth => {
                let bluetooth = &self.services.bluetooth.read(cx).bluetooth;
                match bluetooth.powered {
                    None => return list_note("No Bluetooth adapter"),
                    Some(false) => return list_note("Bluetooth is off"),
                    Some(true) if bluetooth.paired.is_empty() => {
                        return list_note("No paired devices");
                    }
                    Some(true) => bluetooth
                        .paired
                        .clone()
                        .into_iter()
                        .map(|device| {
                            let switching = if device.connected {
                                "Disconnecting"
                            } else {
                                "Connecting"
                            };
                            let status =
                                self.status(&device.path, device.connected, switching, "Connected");
                            // Plugin content sits under the row, inside its edge and
                            // padding, so it reads as part of that device.
                            let extras = plugins::bluetooth_device(&device, cx);
                            let edge = if device.connected { ACCENT } else { CANVAS };
                            let extras = (!extras.is_empty()).then(|| {
                                div()
                                    .px(px(12.))
                                    .pb(px(6.))
                                    .border_l_2()
                                    .border_color(rgb(edge))
                                    .children(extras)
                            });
                            div()
                                .child(list_row(
                                    device.name.clone(),
                                    None,
                                    status,
                                    device.connected,
                                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        if this.pending.as_ref() != Some(&device.path) {
                                            this.switch_device(device.clone(), cx);
                                        }
                                    }),
                                ))
                                .children(extras)
                                .into_any_element()
                        })
                        .collect(),
                }
            }
        };

        div()
            .id("list")
            .max_h(px(LIST_ROWS * LIST_ROW_HEIGHT))
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    }

    /// The open list in its own card, beside the panel.
    fn sidecar(&self, list: List, cx: &mut Context<Self>) -> AnyElement {
        let (title, kind) = match list {
            List::Wifi => ("Wi-Fi", "Saved networks"),
            List::Bluetooth => ("Bluetooth", "Paired devices"),
        };

        div()
            .absolute()
            .top(px(GAP))
            .right(px(GAP + WIDTH + GAP))
            .w(px(SIDECAR_WIDTH))
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .border_1()
            .border_color(rgb(BORDER))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(rgb(HAIRLINE))
                    .child(
                        div()
                            .font_family(SANS_FONT)
                            .text_size(px(14.))
                            .text_color(rgb(EMPHASIS))
                            .child(title),
                    )
                    .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(kind)),
            )
            .child(self.list(list, cx))
            .into_any_element()
    }

    fn refresh_caffeine(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let active = cx.background_spawn(caffeine::active()).await.ok();
            let _ = this.update(cx, |this, cx| {
                this.caffeine = active;
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the calendars fresh each time the panel opens.
    fn load_calendars(cx: &mut Context<Self>) {
        let settings = &cx.global::<Settings>().0.calendar;
        let (dir, hide) = (settings.dir(), settings.hide.clone());

        cx.spawn(async move |this, cx| {
            let events = cx
                .background_spawn(async move { calendar::load(&dir, &hide, &TimeZone::system()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.events = Some(events);
                cx.notify();
            });
        })
        .detach();
    }

    fn calendar(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = jiff::Zoned::now();
        let today = now.date();
        let local = TimeZone::system();
        let shown = today
            .first_of_month()
            .checked_add(self.month_offset.months())
            .unwrap_or(today);
        let weeks = calendar::month_weeks(shown);
        let events = self.events.as_deref().unwrap_or_default();

        let marked: HashSet<_> = match (weeks.first(), weeks.last()) {
            (Some(first), Some(last)) => events
                .iter()
                .flat_map(|event| calendar::occurrences(event, first.days[0], last.days[6], &local))
                .map(|o| o.date)
                .collect(),
            _ => HashSet::new(),
        };

        let step = |label: &'static str, delta: i32, cx: &mut Context<Self>| {
            div()
                .px(px(8.))
                .py(px(2.))
                .text_color(rgb(MUTED))
                .hover(|style| style.bg(rgb(PANEL)).text_color(rgb(EMPHASIS)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.month_offset += delta;
                        cx.notify();
                    }),
                )
                .child(label)
        };

        let header = div()
            .flex()
            .justify_between()
            .items_center()
            .mb(px(12.))
            .child(step("‹", -1, cx))
            .child(
                div()
                    .font_family(SANS_FONT)
                    .text_size(px(13.))
                    .text_color(rgb(EMPHASIS))
                    .hover(|style| style.text_color(rgb(ACCENT)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.month_offset = 0;
                            cx.notify();
                        }),
                    )
                    .child(shown.strftime("%B %Y").to_string()),
            )
            .child(step("›", 1, cx));

        let grid = month_grid(&weeks, shown, today, &marked);

        div()
            .flex()
            .flex_col()
            .child(header)
            .child(grid)
            .child(self.upcoming(events, &now, &local))
            .into_any_element()
    }

    fn upcoming(
        &self,
        events: &[calendar::Event],
        now: &jiff::Zoned,
        local: &TimeZone,
    ) -> AnyElement {
        let list = || {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .mt(px(16.))
                .pt(px(12.))
                .border_t_1()
                .border_color(rgb(HAIRLINE))
                .text_size(px(12.))
        };
        let quiet = |text: &'static str| list().child(div().text_color(rgb(MUTED)).child(text));

        if self.events.is_none() {
            return quiet("Reading calendars…").into_any_element();
        }
        let upcoming = calendar::upcoming(events, now.datetime(), 7, 6, local);
        if upcoming.is_empty() {
            return quiet("Nothing in the next 7 days").into_any_element();
        }

        let mut list = list();
        let mut day = None;
        for occurrence in upcoming {
            if day != Some(occurrence.date) {
                let first = day.is_none();
                day = Some(occurrence.date);
                list = list.child(
                    div()
                        .mt(px(if first { 0. } else { 8. }))
                        .mb(px(2.))
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .child(calendar::day_label(occurrence.date, now.date())),
                );
            }
            let time = occurrence
                .time
                .map_or_else(|| "·".to_owned(), |t| t.strftime("%H:%M").to_string());
            list = list.child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(div().w(px(44.)).text_color(rgb(MUTED)).child(time))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(SANS_FONT)
                            .text_size(px(13.))
                            .text_color(rgb(TEXT))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(occurrence.summary),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(STRONG))
                            .child(occurrence.calendar),
                    ),
            );
        }
        list.into_any_element()
    }

    fn drag_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(slider) = self.dragging else {
            return;
        };
        let cell = match slider {
            Slider::Volume => &self.volume_bounds,
            Slider::Brightness => &self.brightness_bounds,
        };
        let Some(bounds) = cell.get() else {
            return;
        };
        let fraction = slider_value(
            f32::from(x),
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
        );

        match slider {
            Slider::Volume => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let percent = (fraction * 100.0).round() as u32;
                if self.volume_preview != Some(percent) {
                    self.volume_preview = Some(percent);
                    cx.background_spawn(async move {
                        if let Err(error) = pulse::set_volume(percent) {
                            eprintln!("couldn't set volume: {error:#}");
                        }
                    })
                    .detach();
                }
            }
            Slider::Brightness => {
                let Some(backlight) = self.backlight.clone() else {
                    return;
                };
                if self
                    .brightness_preview
                    .is_some_and(|previous| (previous - fraction).abs() < 0.01)
                {
                    return;
                }
                self.brightness_preview = Some(fraction);
                cx.background_spawn(async move {
                    if let Err(error) = brightness::set(&backlight, fraction).await {
                        eprintln!("{error:#}");
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging.take().is_some() {
            self.volume_preview = None;
            if self.brightness_preview.take().is_some() {
                self.backlight = brightness::read();
            }
            cx.notify();
        }
    }

    fn run_session(&mut self, action: SessionAction, window: &mut Window, cx: &mut Context<Self>) {
        if action == SessionAction::Shutdown && !self.shutdown.press(Instant::now()) {
            cx.notify();
            return;
        }

        self.close(window, cx);
        cx.background_spawn(async move {
            if let Err(error) = session::run(action).await {
                eprintln!("session action failed: {error:#}");
            }
        })
        .detach();
    }

    fn toggle_caffeine(&mut self, cx: &mut Context<Self>) {
        let Some(on) = self.caffeine else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Err(error) = cx.background_spawn(caffeine::set(!on)).await {
                eprintln!("couldn't switch caffeine: {error:#}");
            }
            let _ = this.update(cx, |_, cx| Self::refresh_caffeine(cx));
        })
        .detach();
        self.caffeine = Some(!on);
        cx.notify();
    }

    fn tiles(&self, cx: &mut Context<Self>) -> AnyElement {
        let network = self.services.network.read(cx).state.clone();
        let wireless = network.as_ref().map(|n| n.wireless);
        let bluetooth = self.services.bluetooth.read(cx).bluetooth.clone();
        let dnd = self.toasts.read(cx).dnd();
        let caffeine = self.caffeine;
        let open = self.list;
        let divider = || div().w(px(1.)).bg(rgb(HAIRLINE));

        let wifi_tile = tile(
            Icon::Wifi,
            wifi_value(network.as_ref()),
            wireless == Some(true),
            open == Some(List::Wifi),
            true,
            cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if let Some(on) = wireless {
                    cx.background_spawn(async move {
                        if let Err(error) = nm::set_wireless(!on).await {
                            eprintln!("couldn't switch wi-fi: {error:#}");
                        }
                    })
                    .detach();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.toggle_list(List::Wifi, cx);
            }),
        );

        let bt_tile = tile(
            Icon::Bluetooth,
            bt_value(&bluetooth),
            bluetooth.powered == Some(true),
            open == Some(List::Bluetooth),
            true,
            cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if let Some(on) = bluetooth.powered {
                    cx.background_spawn(async move {
                        if let Err(error) = bluez::set_powered(!on).await {
                            eprintln!("couldn't switch bluetooth: {error:#}");
                        }
                    })
                    .detach();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.toggle_list(List::Bluetooth, cx);
            }),
        );

        let dnd_tile = tile(
            Icon::Dnd,
            if dnd { "On" } else { "Off" }.to_owned(),
            dnd,
            false,
            false,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.toasts.update(cx, Toasts::toggle_dnd);
            }),
        );

        let caffeine_tile = tile(
            Icon::Caffeine,
            match caffeine {
                Some(true) => "Awake",
                Some(false) => "Off",
                None => "--",
            }
            .to_owned(),
            caffeine == Some(true),
            false,
            false,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.toggle_caffeine(cx);
            }),
        );

        div()
            .flex()
            .border_1()
            .border_color(rgb(HAIRLINE))
            .child(wifi_tile)
            .child(divider())
            .child(bt_tile)
            .child(divider())
            .child(dnd_tile)
            .child(divider())
            .child(caffeine_tile)
            .into_any_element()
    }

    fn sliders(&self, cx: &mut Context<Self>) -> AnyElement {
        let level = self.services.volume.read(cx).level;
        let vol = self
            .volume_preview
            .or(level.map(|l| if l.muted { 0 } else { l.percent }));
        let vol_glyph = match (self.volume_preview, level) {
            (Some(percent), _) => volume::volume_icon(pulse::Volume {
                percent,
                muted: false,
            }),
            (None, Some(level)) => volume::volume_icon(level),
            (None, None) => Icon::VolumeMute,
        };
        #[allow(clippy::cast_precision_loss)]
        let volume_fill = vol.map_or(0.0, |v| v as f32 / 100.0);
        let brightness = self
            .brightness_preview
            .or(self.backlight.as_ref().map(Backlight::fraction));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .mt(px(16.))
            .child(slider_row(
                vol_glyph,
                volume_fill,
                vol.map_or("--".to_owned(), |v| format!("{v}%")),
                self.volume_bounds.clone(),
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.dragging = Some(Slider::Volume);
                    this.drag_to(event.position.x, cx);
                }),
            ))
            .child(slider_row(
                Icon::Brightness,
                brightness.unwrap_or(0.0),
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                brightness.map_or("--".to_owned(), |b| {
                    format!("{}%", (b * 100.0).round() as u32)
                }),
                self.brightness_bounds.clone(),
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if this.backlight.is_some() {
                        this.dragging = Some(Slider::Brightness);
                        this.drag_to(event.position.x, cx);
                    }
                }),
            ))
            .into_any_element()
    }

    /// The art for `url` as a dithering grid: loaded once per URL off the
    /// foreground executor, with a placeholder until (or unless) it loads.
    fn art_grid(&mut self, url: String, cx: &mut Context<Self>) -> Vec<f32> {
        if self.art.as_ref().is_none_or(|(loaded, _)| *loaded != url) {
            self.art = Some((url.clone(), None));
            if let Some(path) = art_path(&url) {
                cx.spawn(async move |this, cx| {
                    let grid = cx.background_spawn(async move { load_art(&path) }).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some((loaded, slot)) = &mut this.art
                            && *loaded == url
                        {
                            *slot = grid;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }

        self.art
            .as_ref()
            .and_then(|(_, grid)| grid.clone())
            .unwrap_or_else(placeholder_art)
    }

    fn media(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let players = self.services.media.read(cx).playing.clone();
        let ignore = cx.global::<Settings>().0.media.ignore.clone();
        let Some(player) = media::for_panel(&players, &ignore).cloned() else {
            return div()
                .text_color(rgb(MUTED))
                .text_size(px(12.))
                .child("Nothing playing")
                .into_any_element();
        };

        let art = self.art_grid(player.track.art.clone().unwrap_or_default(), cx);

        let playing = player.status == mpris::Status::Playing;
        let raw_source = player
            .player
            .trim_start_matches("org.mpris.MediaPlayer2.")
            .split('.')
            .next()
            .unwrap_or_default();
        let source = {
            let mut chars = raw_source.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        };

        div()
            .flex()
            .gap(px(16.))
            .items_center()
            .child(
                div()
                    .border_1()
                    .border_color(rgb(HAIRLINE))
                    .child(dither::grid(ART_CELLS as usize, art, 2.0)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child(format!(
                                "{} · {source}",
                                if playing { "Now playing" } else { "Paused" }
                            )),
                    )
                    .child(
                        div()
                            .font_family(SANS_FONT)
                            .text_size(px(14.))
                            .text_color(rgb(EMPHASIS))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(player.track.title.clone()),
                    )
                    .child(
                        div()
                            .font_family(SANS_FONT)
                            .text_size(px(13.))
                            .text_color(rgb(MUTED))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(player.track.artist.clone().unwrap_or_default()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .mt(px(4.))
                            .ml(px(-4.))
                            .child(media_button(
                                Icon::Prev,
                                TEXT,
                                &player,
                                Control::Previous,
                                cx,
                            ))
                            .child(media_button(
                                if playing { Icon::Pause } else { Icon::Play },
                                ACCENT,
                                &player,
                                Control::PlayPause,
                                cx,
                            ))
                            .child(media_button(Icon::Next, TEXT, &player, Control::Next, cx)),
                    ),
            )
            .into_any_element()
    }

    fn session_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let armed = self.shutdown.is_armed(Instant::now());
        let button =
            |label: &'static str, colour: u32, action: SessionAction, cx: &mut Context<Self>| {
                div()
                    .flex_1()
                    .px(px(8.))
                    .py(px(12.))
                    .flex()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(rgb(colour))
                    .hover(|style| style.bg(rgb(PANEL)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.run_session(action, window, cx);
                        }),
                    )
                    .child(label)
            };

        let shutdown = if armed {
            button("Confirm?", CANVAS, SessionAction::Shutdown, cx).bg(rgb(DANGER))
        } else {
            button("Shutdown", DANGER, SessionAction::Shutdown, cx)
        };

        div()
            .flex()
            .child(
                button("Logout", TEXT, SessionAction::Logout, cx)
                    .border_r_1()
                    .border_color(rgb(HAIRLINE)),
            )
            .child(
                button("Suspend", TEXT, SessionAction::LockAndSuspend, cx)
                    .border_r_1()
                    .border_color(rgb(HAIRLINE)),
            )
            .child(
                button("Reboot", TEXT, SessionAction::Reboot, cx)
                    .border_r_1()
                    .border_color(rgb(HAIRLINE)),
            )
            .child(shutdown)
            .into_any_element()
    }
}

/// The month grid: ISO week numbers down the side, today highlighted, days
/// with events marked by a quiet 2px pixel dot.
fn month_grid(
    weeks: &[calendar::Week],
    shown: jiff::civil::Date,
    today: jiff::civil::Date,
    marked: &HashSet<jiff::civil::Date>,
) -> AnyElement {
    let cell = || {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .py(px(4.))
    };
    let week_cell = || {
        div()
            .w(px(32.))
            .pt(px(4.))
            .pb(px(8.))
            .text_size(px(11.))
            .text_color(rgb(STRONG))
    };

    let mut grid = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .text_size(px(12.))
        .child(
            div().flex().child(week_cell()).children(
                ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                    .map(|day| cell().text_size(px(11.)).text_color(rgb(STRONG)).child(day)),
            ),
        );
    for week in weeks {
        let days = week.days.map(|day| {
            let is_today = day == today;
            let in_month = day.month() == shown.month();
            let has_events = marked.contains(&day);
            let dot_colour = if !has_events {
                if is_today { ACCENT } else { CANVAS }
            } else if is_today {
                CANVAS
            } else if in_month {
                STRONG
            } else {
                HAIRLINE
            };

            let base = cell()
                .gap(px(2.))
                .child(day.day().to_string())
                .child(div().w(px(2.)).h(px(2.)).bg(rgb(dot_colour)));

            if is_today {
                base.bg(rgb(ACCENT)).text_color(rgb(CANVAS))
            } else if in_month {
                base.text_color(rgb(TEXT))
            } else {
                base.text_color(rgb(BORDER))
            }
        });
        grid = grid.child(
            div()
                .flex()
                .items_center()
                .child(week_cell().child(format!("W{}", week.number)))
                .children(days),
        );
    }

    grid.into_any_element()
}

/// A padded panel section with a quiet hairline rule under it.
fn section() -> gpui::Div {
    div()
        .px(px(16.))
        .py(px(16.))
        .border_b_1()
        .border_color(rgb(HAIRLINE))
}

fn tile(
    glyph: Icon,
    value: String,
    on: bool,
    open: bool,
    has_list: bool,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    let background = if open {
        RAISED
    } else if on {
        PANEL
    } else {
        CANVAS
    };
    let icon_colour = if on { ACCENT } else { MUTED };
    let value_colour = if on { EMPHASIS } else { MUTED };
    let top_rule = if on { ACCENT } else { CANVAS };

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(rgb(background))
        .hover(move |style| style.bg(rgb(if open || on { RAISED } else { PANEL })))
        .on_mouse_down(MouseButton::Left, on_click)
        .child(div().h(px(2.)).w_full().bg(rgb(top_rule)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(8.))
                .py(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(icon::paint_left(glyph, icon_colour))
                        .children(has_list.then(|| {
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(if open { ACCENT } else { STRONG }))
                                .child("▾")
                        })),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(value_colour))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(value),
                ),
        )
}

/// The Wi-Fi tile's value: the network's name, or the radio's state.
fn wifi_value(network: Option<&nm::Network>) -> String {
    match network {
        Some(n) if !n.wireless => "Off".to_owned(),
        Some(nm::Network {
            link: nm::Link::Wifi { name, .. },
            ..
        }) => name.clone(),
        Some(_) => "On".to_owned(),
        None => "--".to_owned(),
    }
}

/// The Bluetooth tile's value: the connected device, a count, or the radio's state.
fn bt_value(bluetooth: &bluez::Bluetooth) -> String {
    match (bluetooth.powered, bluetooth.devices.as_slice()) {
        (None, _) => "--".to_owned(),
        (Some(false), _) => "Off".to_owned(),
        (Some(true), []) => "On".to_owned(),
        (Some(true), [one]) => one.clone(),
        (Some(true), many) => format!("{} dev", many.len()),
    }
}

/// One network or device: the current one is marked by an accent edge.
fn list_row(
    name: String,
    signal: Option<f32>,
    status: &'static str,
    current: bool,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .h(px(LIST_ROW_HEIGHT))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .border_l_2()
        .border_color(rgb(if current { ACCENT } else { CANVAS }))
        .hover(|style| style.bg(rgb(PANEL)))
        .on_mouse_down(MouseButton::Left, on_click)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(rgb(if current { EMPHASIS } else { TEXT }))
                .child(name),
        )
        .children(signal.map(dither::meter))
        .child(
            div()
                .w(px(88.))
                .flex()
                .justify_end()
                .text_size(px(11.))
                .text_color(rgb(if status == FAILED {
                    DANGER
                } else if current {
                    ACCENT
                } else {
                    MUTED
                }))
                .child(status),
        )
        .into_any_element()
}

/// The list's place when there is nothing to list.
fn list_note(note: &'static str) -> AnyElement {
    div()
        .h(px(LIST_ROW_HEIGHT))
        .flex()
        .items_center()
        .px(px(16.))
        .text_size(px(11.))
        .text_color(rgb(MUTED))
        .child(note)
        .into_any_element()
}

fn slider_row(
    glyph: Icon,
    fill: f32,
    value: String,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(icon::paint(glyph, MUTED))
        .child(
            div()
                .flex_1()
                .on_mouse_down(MouseButton::Left, on_press)
                .child(dither::slider(fill, bounds)),
        )
        .child(
            div()
                .w(px(36.))
                .flex()
                .justify_end()
                .text_color(rgb(EMPHASIS))
                .child(value),
        )
}

fn media_button(
    glyph: Icon,
    colour: u32,
    player: &Playing,
    control: Control,
    cx: &mut Context<Panel>,
) -> impl IntoElement {
    let bus_name = player.player.clone();
    div()
        .p(px(4.))
        .hover(|style| style.bg(rgb(PANEL)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let bus_name = bus_name.clone();
                cx.background_spawn(async move {
                    if let Err(error) = mpris::control(&bus_name, control).await {
                        eprintln!("media control failed: {error:#}");
                    }
                })
                .detach();
            }),
        )
        .child(icon::paint(glyph, colour))
}

fn key_hint(key: &'static str, action: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(
            div()
                .px(px(4.))
                .py(px(1.))
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(HAIRLINE))
                .text_color(rgb(MUTED))
                .child(key),
        )
        .child(action)
}

impl Render for Panel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, date) = clock::format_clock(&jiff::Zoned::now());
        let tiles = self.tiles(cx);
        let sidecar = self.list.map(|list| self.sidecar(list, cx));
        let sliders = self.sliders(cx);
        let media = self.media(cx);
        let calendar = self.calendar(cx);
        let session = self.session_row(cx);

        // The whole surface: a click outside the panel closes it.
        div()
            .size_full()
            .track_focus(&self.focus)
            .font_family(MONO_FONT)
            .text_size(px(13.))
            .text_color(rgb(TEXT))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    // The sidecar closes first, then the panel.
                    if this.list.take().is_some() {
                        cx.notify();
                    } else {
                        this.close(window, cx);
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| this.close(window, cx)),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag_to(event.position.x, cx);
                } else {
                    this.end_drag(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_drag(cx)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(GAP))
                    .right(px(GAP))
                    .w(px(WIDTH))
                    .flex()
                    .flex_col()
                    .bg(rgb(CANVAS))
                    .border_1()
                    .border_color(rgb(BORDER))
                    // Clicks inside the panel never reach the close handler.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .px(px(16.))
                            .py(px(12.))
                            .border_b_1()
                            .border_color(rgb(HAIRLINE))
                            .child(
                                div()
                                    .font_family(SANS_FONT)
                                    .text_size(px(14.))
                                    .text_color(rgb(EMPHASIS))
                                    .child("Control"),
                            )
                            .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(date)),
                    )
                    .child(section().child(tiles).child(sliders))
                    .child(section().child(media))
                    .child(section().child(calendar))
                    .child(session)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .px(px(16.))
                            .py(px(8.))
                            .border_t_1()
                            .border_color(rgb(HAIRLINE))
                            .text_size(px(11.))
                            .text_color(rgb(STRONG))
                            .child(key_hint("Esc", "Close"))
                            .child(key_hint("Mod+N", "Toggle")),
                    ),
            )
            .children(sidecar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_maps_and_clamps() {
        assert!((slider_value(150.0, 100.0, 200.0) - 0.25).abs() < 1e-6);
        assert!(slider_value(50.0, 100.0, 200.0).abs() < 1e-6);
        assert!((slider_value(900.0, 100.0, 200.0) - 1.0).abs() < 1e-6);
        assert!(slider_value(150.0, 100.0, 0.0).abs() < 1e-6);
    }

    #[test]
    fn only_local_art_is_loaded() {
        assert_eq!(
            art_path("file:///home/ivy/music/a%20b.png"),
            Some(PathBuf::from("/home/ivy/music/a b.png"))
        );
        assert_eq!(art_path("https://example.com/a.png"), None);
        assert_eq!(art_path("not a url"), None);
    }
}
