use crate::Settings;
use crate::dither;
use crate::niri_state::NiriState;
use crate::notifyd::{self, CloseReason, Daemon, Event, Expire, Notification, Urgency};
use crate::outputs;
use crate::theme::{ACCENT, BORDER, CANVAS, DANGER, EMPHASIS, MONO_FONT, MUTED, SANS_FONT, TEXT};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, DisplayId, Entity, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, Size, Styled, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, rgb,
};
use std::time::{Duration, Instant};

const WIDTH: f32 = 380.0;
const HEIGHT: f32 = 92.0;
const GAP: f32 = 8.0;

/// How many toasts show at once; the rest wait.
pub const VISIBLE: usize = 3;

pub struct Toast {
    pub note: Notification,
    /// `None` never expires.
    pub timeout: Option<Duration>,
    pub arrived: Instant,
    /// When it became visible; its timer runs from here.
    pub shown_at: Option<Instant>,
}

/// Toasts, newest first.
#[derive(Default)]
pub struct Stack {
    toasts: Vec<Toast>,
}

impl Stack {
    /// Adds a toast, or updates the live toast with the same id in place and
    /// restarts its timer.
    pub fn show(&mut self, note: Notification, timeout: Option<Duration>, now: Instant) {
        if let Some(toast) = self.toasts.iter_mut().find(|t| t.note.id == note.id) {
            toast.note = note;
            toast.timeout = timeout;
            toast.shown_at = None;
            return;
        }

        self.toasts.insert(
            0,
            Toast {
                note,
                timeout,
                arrived: now,
                shown_at: None,
            },
        );
    }

    pub fn close(&mut self, id: u32) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|toast| toast.note.id != id);
        self.toasts.len() != before
    }

    /// Starts the timers of newly visible toasts and removes visible toasts
    /// whose time is up, returning their ids.
    pub fn tick(&mut self, now: Instant) -> Vec<u32> {
        let visible = self.toasts.len().min(VISIBLE);
        for toast in &mut self.toasts[..visible] {
            toast.shown_at.get_or_insert(now);
        }
        // A toast pushed back into the queue gets a full timeout when it
        // shows again, rather than vanishing unseen.
        for toast in &mut self.toasts[visible..] {
            toast.shown_at = None;
        }

        let mut expired = Vec::new();
        let mut index = 0;
        self.toasts.retain(|toast| {
            let is_visible = index < visible;
            index += 1;

            let due = match (toast.shown_at, toast.timeout) {
                (Some(shown), Some(timeout)) => now >= shown + timeout,
                _ => false,
            };

            if is_visible && due {
                expired.push(toast.note.id);
                false
            } else {
                true
            }
        });

        expired
    }

    pub fn visible(&self) -> &[Toast] {
        &self.toasts[..self.toasts.len().min(VISIBLE)]
    }

    pub fn is_empty(&self) -> bool {
        self.toasts.is_empty()
    }
}

/// The toast's timeout: the app's, none, or Bark's configured default.
fn resolve(expire: Expire, default_secs: u64) -> Option<Duration> {
    match expire {
        Expire::Default => Some(Duration::from_secs(default_secs)),
        Expire::Never => None,
        Expire::After(timeout) => Some(timeout),
    }
}

/// Whether do-not-disturb drops this notification (critical ones get
/// through).
fn suppressed(dnd: bool, urgency: Urgency) -> bool {
    dnd && urgency != Urgency::Critical
}

/// `NOW`, `2M`, `2H`.
fn age_label(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    match secs {
        0..60 => "NOW".to_owned(),
        60..3600 => format!("{}M", secs / 60),
        _ => format!("{}H", secs / 3600),
    }
}

/// Share of the timeout left, `1.0` (full) to `0.0`; always full for toasts
/// that never expire or haven't been shown yet.
fn remaining(toast: &Toast, now: Instant) -> f32 {
    let (Some(shown), Some(timeout)) = (toast.shown_at, toast.timeout) else {
        return 1.0;
    };

    if timeout.is_zero() {
        return 0.0;
    }

    let elapsed = now.saturating_duration_since(shown);
    (1.0 - elapsed.as_secs_f32() / timeout.as_secs_f32()).clamp(0.0, 1.0)
}

/// Height of the window holding `count` toasts.
#[allow(clippy::cast_precision_loss)] // at most `VISIBLE`
fn stack_height(count: usize) -> f32 {
    let count = count.max(1) as f32;
    count * HEIGHT + (count - 1.0) * GAP
}

enum Slot {
    Closed,
    Opening,
    Open(AnyWindowHandle),
}

/// The notification daemon's toasts. Owns the toast window while any toast
/// is showing.
pub struct Toasts {
    stack: Stack,
    state: Entity<NiriState>,
    daemon: Option<Daemon>,
    window: Slot,
    ticking: bool,
    dnd: bool,
}

impl Toasts {
    pub fn new(state: Entity<NiriState>, cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        cx.spawn(async move |this, cx| {
            let served = cx
                .background_spawn(async move { notifyd::serve(sender).await })
                .await;

            match served {
                Ok(daemon) => {
                    let _ = this.update(cx, |this, _| this.daemon = Some(daemon));
                }
                Err(error) => {
                    eprintln!(
                        "notifications are off: {error} (is another notification daemon running?)"
                    );
                    return;
                }
            }

            while let Some(event) = receiver.next().await {
                if this.update(cx, |this, cx| this.handle(event, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();

        Self {
            stack: Stack::default(),
            state,
            daemon: None,
            window: Slot::Closed,
            ticking: false,
            dnd: false,
        }
    }

    fn handle(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Show(note) => {
                if suppressed(self.dnd, note.urgency) {
                    self.report_closed(note.id, CloseReason::Expired, cx);
                    return;
                }

                let default = cx.global::<Settings>().0.notifications.timeout;
                let timeout = resolve(note.expire, default);
                self.stack.show(note, timeout, Instant::now());
            }
            Event::Close(id) => {
                if self.stack.close(id) {
                    self.report_closed(id, CloseReason::Closed, cx);
                }
            }
        }

        self.sync(cx);
    }

    pub fn dnd(&self) -> bool {
        self.dnd
    }

    pub fn toggle_dnd(&mut self, cx: &mut Context<Self>) {
        self.dnd = !self.dnd;
        cx.notify();
    }

    /// `bark msg dismiss`: close the newest toast without running its action.
    pub fn dismiss_newest(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.stack.visible().first().map(|toast| toast.note.id) {
            self.dismiss(id, false, cx);
        }
    }

    /// `bark msg dismiss-all`.
    pub fn dismiss_all(&mut self, cx: &mut Context<Self>) {
        while let Some(id) = self.stack.visible().first().map(|toast| toast.note.id) {
            self.dismiss(id, false, cx);
        }
    }

    /// Close a toast as dismissed, running its default action first when
    /// asked (a click) and it has one.
    fn dismiss(&mut self, id: u32, run_default: bool, cx: &mut Context<Self>) {
        let has_default = run_default
            && self
                .stack
                .visible()
                .iter()
                .any(|toast| toast.note.id == id && toast.note.has_default);

        if !self.stack.close(id) {
            return;
        }

        if has_default && let Some(daemon) = self.daemon.clone() {
            cx.background_spawn(async move { daemon.invoked(id).await })
                .detach();
        }

        self.report_closed(id, CloseReason::Dismissed, cx);
        self.sync(cx);
    }

    fn report_closed(&self, id: u32, reason: CloseReason, cx: &mut Context<Self>) {
        if let Some(daemon) = self.daemon.clone() {
            cx.background_spawn(async move { daemon.closed(id, reason).await })
                .detach();
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        for id in self.stack.tick(Instant::now()) {
            self.report_closed(id, CloseReason::Expired, cx);
        }
        self.sync(cx);
    }

    /// Makes the window match the stack: open, sized to fit, or gone.
    fn sync(&mut self, cx: &mut Context<Self>) {
        cx.notify();

        if self.stack.is_empty() {
            if let Slot::Open(handle) = std::mem::replace(&mut self.window, Slot::Closed) {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            return;
        }

        match self.window {
            Slot::Closed => self.open_window(cx),
            Slot::Opening => {}
            Slot::Open(handle) => {
                let height = stack_height(self.stack.visible().len());
                let _ = handle.update(cx, |_, window, _| {
                    window.resize(Size::new(px(WIDTH), px(height)));
                });
            }
        }

        self.start_ticking(cx);
    }

    fn start_ticking(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;

        cx.spawn(async move |this, cx| {
            loop {
                // Fast enough for a smooth countdown strip; slow when nothing
                // is counting down.
                let counting = this
                    .read_with(cx, |this, _| {
                        this.stack
                            .visible()
                            .iter()
                            .any(|toast| toast.timeout.is_some())
                    })
                    .unwrap_or(false);
                let interval = if counting { 100 } else { 1000 };

                cx.background_executor()
                    .timer(Duration::from_millis(interval))
                    .await;

                let more = this.update(cx, |this, cx| {
                    this.tick(cx);
                    if this.stack.is_empty() {
                        this.ticking = false;
                    }
                    this.ticking
                });

                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn open_window(&mut self, cx: &mut Context<Self>) {
        self.window = Slot::Opening;

        let options = WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: Size::new(px(WIDTH), px(stack_height(self.stack.visible().len()))),
            })),
            display_id: focused_display(&self.state, cx),
            app_id: Some("rs.ivy.bark".to_owned()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "bark-toasts".to_owned(),
                // Above fullscreen windows; without an exclusive zone the
                // compositor still keeps it clear of the bar's.
                layer: Layer::Overlay,
                anchor: Anchor::TOP | Anchor::RIGHT,
                margin: Some((px(GAP), px(GAP), px(0.), px(0.))),
                keyboard_interactivity: KeyboardInteractivity::None,
                ..Default::default()
            }),
            ..Default::default()
        };

        let toasts = cx.entity();
        let window = cx.open_window(options, |_, cx| cx.new(|cx| ToastList::new(toasts, cx)));

        cx.spawn(async move |this, cx| {
            let opened = window.await;
            let _ = this.update(cx, |this, cx| match opened {
                Ok(handle) => {
                    this.window = Slot::Open(handle.into());
                    this.sync(cx);
                }
                Err(error) => {
                    eprintln!("couldn't open the notification window: {error:#}");
                    this.window = Slot::Closed;
                }
            });
        })
        .detach();
    }
}

/// The display niri's focused workspace is on, if it can be matched.
fn focused_display(state: &Entity<NiriState>, cx: &App) -> Option<DisplayId> {
    let snapshot = state.read(cx).snapshot()?;
    let output = snapshot
        .workspaces
        .iter()
        .find(|ws| ws.is_focused)?
        .output
        .as_deref()?;
    let wanted = outputs::output_uuid(output);

    cx.displays()
        .into_iter()
        .find(|display| display.uuid().ok() == Some(wanted))
        .map(|display| display.id())
}

/// The toast window's root view.
struct ToastList {
    toasts: Entity<Toasts>,
}

impl ToastList {
    fn new(toasts: Entity<Toasts>, cx: &mut Context<Self>) -> Self {
        cx.observe(&toasts, |_, _, cx| cx.notify()).detach();
        Self { toasts }
    }
}

impl Render for ToastList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let toasts = self.toasts.clone();

        div().flex().flex_col().gap(px(GAP)).children(
            self.toasts
                .read(cx)
                .stack
                .visible()
                .iter()
                .map(|toast| card(toast, now, toasts.clone())),
        )
    }
}

fn card(toast: &Toast, now: Instant, toasts: Entity<Toasts>) -> impl IntoElement {
    let id = toast.note.id;
    let rule = if toast.note.urgency == Urgency::Critical {
        DANGER
    } else {
        ACCENT
    };

    div()
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .flex()
        .bg(rgb(CANVAS))
        .border_1()
        .border_color(rgb(BORDER))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            toasts.update(cx, |toasts, cx| toasts.dismiss(id, true, cx));
        })
        .child(div().w(px(2.)).h_full().bg(rgb(rule)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px(px(12.))
                        .pt(px(8.))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .font_family(MONO_FONT)
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .child(
                                    div()
                                        .text_color(rgb(rule))
                                        .child(toast.note.app.to_uppercase()),
                                )
                                .child(div().text_color(rgb(MUTED)).child(age_label(
                                    now.saturating_duration_since(toast.arrived),
                                ))),
                        )
                        .child(
                            div()
                                .font_family(SANS_FONT)
                                .text_size(px(14.))
                                .line_height(px(18.))
                                .text_color(rgb(EMPHASIS))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(toast.note.summary.clone()),
                        )
                        .child(
                            div()
                                .font_family(SANS_FONT)
                                .text_size(px(13.))
                                .line_height(px(17.))
                                .text_color(rgb(TEXT))
                                .line_clamp(2)
                                .child(toast.note.body.clone()),
                        ),
                )
                .child(dither::strip(remaining(toast, now))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifyd::Urgency;

    fn note(id: u32, timeout: Option<u64>) -> (Notification, Option<Duration>) {
        let timeout = timeout.map(Duration::from_secs);
        let note = Notification {
            id,
            app: "test".to_owned(),
            summary: format!("summary {id}"),
            body: String::new(),
            has_default: false,
            urgency: Urgency::Normal,
            expire: timeout.map_or(Expire::Never, Expire::After),
        };
        (note, timeout)
    }

    fn show(stack: &mut Stack, (note, timeout): (Notification, Option<Duration>), now: Instant) {
        stack.show(note, timeout, now);
    }

    fn ids(stack: &Stack) -> Vec<u32> {
        stack.visible().iter().map(|toast| toast.note.id).collect()
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn newest_first() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(5)), t0);
        show(&mut stack, note(2, Some(5)), t0);
        assert_eq!(ids(&stack), vec![2, 1]);
    }

    #[test]
    fn at_most_three_visible() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        for id in 1..=5 {
            show(&mut stack, note(id, Some(5)), t0);
        }
        assert_eq!(ids(&stack), vec![5, 4, 3]);
    }

    #[test]
    fn queued_toasts_do_not_expire() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        for id in 1..=4 {
            show(&mut stack, note(id, Some(5)), t0);
        }
        stack.tick(t0);

        // The three visible expire; the queued one only now becomes visible.
        let mut expired = stack.tick(t0 + secs(6));
        expired.sort_unstable();
        assert_eq!(expired, vec![2, 3, 4]);
        assert_eq!(ids(&stack), vec![1]);

        stack.tick(t0 + secs(6));
        assert_eq!(stack.tick(t0 + secs(10)), Vec::<u32>::new());
        assert_eq!(stack.tick(t0 + secs(12)), vec![1]);
    }

    #[test]
    fn toast_pushed_back_into_the_queue_restarts_its_timer() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(5)), t0);
        stack.tick(t0);

        // Three newer toasts push 1 out of view at t0 + 1s.
        for id in 2..=4 {
            show(&mut stack, note(id, Some(5)), t0 + secs(1));
        }
        stack.tick(t0 + secs(1));
        assert_eq!(ids(&stack), vec![4, 3, 2]);

        // They expire at t0 + 6s; 1 comes back and gets a full five seconds.
        let mut expired = stack.tick(t0 + secs(6));
        expired.sort_unstable();
        assert_eq!(expired, vec![2, 3, 4]);
        stack.tick(t0 + secs(6));
        assert_eq!(stack.tick(t0 + secs(10)), Vec::<u32>::new());
        assert_eq!(stack.tick(t0 + secs(11)), vec![1]);
    }

    #[test]
    fn visible_toast_expires_after_timeout() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(5)), t0);
        stack.tick(t0);
        assert_eq!(stack.tick(t0 + secs(4)), Vec::<u32>::new());
        assert_eq!(stack.tick(t0 + secs(5)), vec![1]);
        assert!(stack.is_empty());
    }

    #[test]
    fn replace_updates_in_place_and_restarts() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(5)), t0);
        show(&mut stack, note(2, Some(5)), t0);
        stack.tick(t0);

        let (mut updated, timeout) = note(1, Some(5));
        updated.summary = "changed".to_owned();
        stack.show(updated, timeout, t0 + secs(4));
        stack.tick(t0 + secs(4));

        assert_eq!(ids(&stack), vec![2, 1]);
        assert_eq!(stack.visible()[1].note.summary, "changed");
        assert_eq!(stack.tick(t0 + secs(6)), vec![2]);
        assert_eq!(stack.tick(t0 + secs(9)), vec![1]);
    }

    #[test]
    fn replacing_a_gone_toast_adds_it() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(5)), t0);
        stack.close(1);
        show(&mut stack, note(1, Some(5)), t0);
        assert_eq!(ids(&stack), vec![1]);
    }

    #[test]
    fn never_expiring_stays() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, None), t0);
        stack.tick(t0);
        assert_eq!(stack.tick(t0 + secs(3600)), Vec::<u32>::new());
        assert_eq!(ids(&stack), vec![1]);
    }

    #[test]
    fn close_removes() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(5)), t0);
        assert!(stack.close(1));
        assert!(!stack.close(1));
        assert!(stack.is_empty());
    }

    #[test]
    fn default_uses_configured_timeout() {
        assert_eq!(resolve(Expire::Default, 8), Some(secs(8)));
        assert_eq!(resolve(Expire::After(secs(2)), 8), Some(secs(2)));
    }

    #[test]
    fn never_is_none() {
        assert_eq!(resolve(Expire::Never, 8), None);
    }

    #[test]
    fn dnd_drops_all_but_critical() {
        assert!(suppressed(true, Urgency::Normal));
        assert!(suppressed(true, Urgency::Low));
        assert!(!suppressed(true, Urgency::Critical));
        assert!(!suppressed(false, Urgency::Normal));
    }

    #[test]
    fn age_labels() {
        assert_eq!(age_label(secs(10)), "NOW");
        assert_eq!(age_label(secs(125)), "2M");
        assert_eq!(age_label(secs(2 * 3600 + 5)), "2H");
    }

    #[test]
    fn remaining_runs_down() {
        let t0 = Instant::now();
        let mut stack = Stack::default();
        show(&mut stack, note(1, Some(10)), t0);
        stack.tick(t0);
        let toast = &stack.visible()[0];
        assert!((remaining(toast, t0 + secs(5)) - 0.5).abs() < 1e-6);
        assert!((remaining(toast, t0 + secs(20))).abs() < 1e-6);
    }
}
