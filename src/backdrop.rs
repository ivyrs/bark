//! The wallpaper: one background layer-shell surface per display, showing a
//! dithered image rendered at the display's physical size.

use crate::config::{Source, Wallpaper};
use crate::theme::CANVAS;
use crate::wallpaper::{self, Grid, Motion};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, DisplayId, Entity, Global, ImageSource,
    IntoElement, ObjectFit, ParentElement, Pixels, Render, RenderImage, Size, Styled, StyledImage,
    Task, Window, WindowBounds, WindowKind, WindowOptions, div, img,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, rgb,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Frames in a dissolve between two wallpapers, and the time between them.
const TRANSITION_STEPS: u32 = 8;
const TRANSITION_FRAME: Duration = Duration::from_millis(125);

/// A drifting wallpaper's clock wraps after this long, so the noise
/// coordinates stay small enough for `f32` to keep its precision.
const DRIFT_WRAP: Duration = Duration::from_hours(6);

/// Time between drift frames at `steps` a second.
fn step_interval(steps: u32) -> Duration {
    Duration::from_millis(u64::from(1000 / steps.max(1)))
}

/// How long until the next drift step, `elapsed` after the loop started.
/// Steps fall on multiples of `interval`, so a step that ran late makes the
/// next one wait for its boundary instead of following straight away.
fn until_next_step(elapsed: Duration, interval: Duration) -> Duration {
    let interval = interval.max(Duration::from_millis(1));
    let late = elapsed.as_nanos() % interval.as_nanos();
    interval.saturating_sub(Duration::from_nanos(
        u64::try_from(late).unwrap_or_default(),
    ))
}

/// Minutes of drift after `elapsed` on a wallpaper, wrapping at `DRIFT_WRAP`.
fn drift_minutes(elapsed: Duration) -> f32 {
    Duration::new(
        elapsed.as_secs() % DRIFT_WRAP.as_secs(),
        elapsed.subsec_nanos(),
    )
    .as_secs_f32()
        / 60.0
}

/// Which wallpaper is current. Every backdrop renders its own output's
/// version of this generation.
pub struct WallpaperState {
    pub generation: u64,
    /// Moves to the next wallpaper every `interval`; dropping it stops it.
    timer: Option<Task<()>>,
}

impl WallpaperState {
    /// Moves every backdrop on to a new wallpaper.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.notify();
    }

    /// `next` on request: the interval starts over, so the new wallpaper
    /// lasts a full interval instead of being replaced seconds later.
    fn skip(&mut self, cx: &mut Context<Self>) {
        let interval = cx.global::<crate::Settings>().0.wallpaper.interval;
        self.set_timer(interval, cx);
        self.next(cx);
    }

    /// Takes new settings: restarts the timer and shows a new wallpaper, so
    /// the backdrops render with the new settings.
    pub fn apply(&mut self, config: &Wallpaper, cx: &mut Context<Self>) {
        self.set_timer(config.interval, cx);
        self.next(cx);
    }

    /// Runs `next` every `interval` seconds, or never when it is 0.
    fn set_timer(&mut self, interval: u64, cx: &mut Context<Self>) {
        self.timer = (interval > 0).then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(interval))
                        .await;
                    // An error means the state is gone.
                    if this.update(cx, WallpaperState::next).is_err() {
                        break;
                    }
                }
            })
        });
    }
}

/// Every open backdrop, keyed by the display it covers. `None` marks one
/// whose window is still opening.
pub struct Backdrops {
    state: Entity<WallpaperState>,
    windows: HashMap<DisplayId, Option<AnyWindowHandle>>,
}

impl Global for Backdrops {}

/// Creates the shared state; its first generation comes from the clock, so
/// each run starts with a different wallpaper.
pub fn init(cx: &mut App) {
    let generation = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let interval = cx.global::<crate::Settings>().0.wallpaper.interval;
    let state = cx.new(|cx| {
        let mut state = WallpaperState {
            generation,
            timer: None,
        };
        state.set_timer(interval, cx);
        state
    });
    cx.set_global(Backdrops {
        state,
        windows: HashMap::new(),
    });
}

/// Physical pixels covered by a `viewport` of logical pixels at `scale`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped at 0; screens are small
fn physical_size(viewport: Size<Pixels>, scale: f32) -> (u32, u32) {
    let to_physical = |logical: Pixels| (f32::from(logical) * scale).round().max(0.0) as u32;
    (to_physical(viewport.width), to_physical(viewport.height))
}

/// A cell of `cell` logical pixels, in physical pixels. Never zero.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // cells are small and positive
#[allow(clippy::cast_precision_loss)]
fn cell_px(cell: u32, scale: f32) -> u32 {
    ((cell as f32 * scale).round() as u32).max(1)
}

fn options(display: DisplayId) -> WindowOptions {
    WindowOptions {
        titlebar: None,
        // A size of 0 lets the compositor stretch the surface between the
        // anchors, which here are all four edges.
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: Size::new(px(0.), px(0.)),
        })),
        display_id: Some(display),
        app_id: Some("rs.ivy.bark".to_owned()),
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "bark-wallpaper".to_owned(),
            layer: Layer::Background,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            // gpui passes this straight to `set_exclusive_zone`. -1 asks the
            // compositor to ignore other surfaces' zones, so the backdrop
            // spans the whole output instead of shrinking below the bar.
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Opens the backdrop on `display`, unless the wallpaper is turned off.
pub fn open(display: DisplayId, output: Option<String>, cx: &mut App) {
    if cx.global::<crate::Settings>().0.wallpaper.source == Source::None {
        return;
    }
    let backdrops = cx.global_mut::<Backdrops>();
    if backdrops.windows.contains_key(&display) {
        return;
    }
    backdrops.windows.insert(display, None);
    let state = backdrops.state.clone();

    let window = cx.open_window(options(display), |_, cx| {
        cx.new(|cx| Backdrop::new(state, output, cx))
    });

    cx.spawn(async move |cx| match window.await {
        Ok(handle) => cx.update(|cx| {
            let handle = AnyWindowHandle::from(handle);
            match cx.global_mut::<Backdrops>().windows.get_mut(&display) {
                Some(slot) => *slot = Some(handle),
                // The display went away while the window was opening.
                None => crate::remove_window(handle, "wallpaper", cx),
            }
        }),
        Err(error) => cx.update(|cx| {
            eprintln!("couldn't open a wallpaper on display {display:?}: {error:#}");
            cx.global_mut::<Backdrops>().windows.remove(&display);
        }),
    })
    .detach();
}

/// Closes the backdrop on `display`, if there is one.
pub fn close(display: DisplayId, cx: &mut App) {
    if let Some(Some(handle)) = cx.global_mut::<Backdrops>().windows.remove(&display) {
        crate::remove_window(handle, "wallpaper", cx);
    }
}

/// Closes every backdrop.
pub fn close_all(cx: &mut App) {
    let displays: Vec<_> = cx.global::<Backdrops>().windows.keys().copied().collect();
    for display in displays {
        close(display, cx);
    }
}

/// Moves every backdrop on to a new wallpaper.
pub fn next(cx: &mut App) {
    let state = cx.global::<Backdrops>().state.clone();
    state.update(cx, WallpaperState::skip);
}

/// Applies changed settings: restarts the timer and re-renders every backdrop.
pub fn apply(config: &Wallpaper, cx: &mut App) {
    let state = cx.global::<Backdrops>().state.clone();
    state.update(cx, |state, cx| state.apply(config, cx));
}

/// What an image was rendered for: physical width, height, physical cell
/// size and generation.
type Key = (u32, u32, u32, u64);

struct Backdrop {
    output: Option<String>,
    state: Entity<WallpaperState>,
    /// The dithered cells of the frame on screen, kept for transitions.
    grid: Option<Grid>,
    image: Option<Arc<RenderImage>>,
    /// What `image` is (heading) for. During a transition `image` is a frame
    /// on the way to it.
    rendered: Option<Key>,
    /// What is rendering, or finished rendering, and the task doing it.
    /// Dropping the task cancels the render.
    rendering: Option<(Key, Task<()>)>,
    /// The dissolve in progress. Dropping it cancels it.
    transition: Option<Task<()>>,
    /// The loop that moves the wallpaper on screen, if it drifts. Dropping
    /// it cancels it; `show` does, and the end of the dissolve starts it.
    drift: Option<Task<()>>,
}

impl Backdrop {
    fn new(state: Entity<WallpaperState>, output: Option<String>, cx: &mut Context<Self>) -> Self {
        // A new generation re-renders.
        cx.observe(&state, |_, _, cx| cx.notify()).detach();

        Self {
            output,
            state,
            grid: None,
            image: None,
            rendered: None,
            rendering: None,
            transition: None,
            drift: None,
        }
    }

    /// Whether a drift frame for `key` may be rendered and shown: what is on
    /// screen is `key`'s wallpaper and no other render is under way.
    fn can_drift(&self, key: Key) -> bool {
        self.rendered == Some(key) && !self.render_in_flight()
    }

    /// Whether a render for something other than what is on screen is
    /// running or waiting to be shown.
    fn render_in_flight(&self) -> bool {
        self.rendering
            .as_ref()
            .is_some_and(|(key, _)| self.rendered != Some(*key))
    }

    /// Starts rendering `key` on the background executor, replacing (and so
    /// cancelling) any render already running.
    fn render_in_background(
        &mut self,
        key: Key,
        scale: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let settings = cx.global::<crate::Settings>().0.wallpaper.clone();
        let output = self.output.clone();
        let (width, height, _, generation) = key;
        let task = cx.background_spawn({
            let settings = settings.clone();
            async move {
                render_frame(
                    &settings,
                    output.as_deref(),
                    generation,
                    width,
                    height,
                    scale,
                    Motion::STILL,
                )
            }
        });

        let task = cx.spawn_in(window, async move |this, cx| {
            let (grid, image) = task.await;
            // An error means the window is gone: nothing to show.
            this.update_in(cx, |this, window, cx| {
                this.show(key, grid, image, &settings, scale, window, cx);
            })
            .ok();
        });
        self.rendering = Some((key, task));
    }

    /// Shows a rendered wallpaper: a dissolve from what is on screen when it
    /// has the same size, otherwise a plain swap.
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        key: Key,
        grid: Grid,
        image: Arc<RenderImage>,
        settings: &Wallpaper,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_size = self
            .rendered
            .is_some_and(|(width, height, ..)| (width, height) == (key.0, key.1));
        let old = self
            .grid
            .clone()
            .filter(|old| same_size && (old.cols, old.rows) == (grid.cols, grid.rows));

        self.rendered = Some(key);
        // Whatever was dissolving or drifting is superseded; its frame stays
        // up until the first new one.
        self.transition = None;
        self.drift = None;

        if let Some(old) = old {
            self.dissolve(old, grid, image, settings, scale, key, window, cx);
        } else {
            self.set_frame(grid, image, window, cx);
            self.start_drift(key, settings, scale, window, cx);
        }
    }

    /// Starts moving the wallpaper on screen (rendered for `key`), replacing
    /// any loop already running. Photos and `drift = 0` stay still.
    ///
    /// The loop never queues frames: a step is skipped while a new render is
    /// in flight, and the next one waits for the previous frame.
    fn start_drift(
        &mut self,
        key: Key,
        settings: &Wallpaper,
        scale: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.drift = None;
        if !matches!(settings.source, Source::Blobs | Source::Flow) || settings.drift <= 0.0 {
            return;
        }

        let settings = settings.clone();
        let output = self.output.clone();
        let interval = step_interval(settings.steps);
        let (width, height, _, generation) = key;
        // The wallpaper on screen is minute 0.
        let started = Instant::now();

        self.drift = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(until_next_step(started.elapsed(), interval))
                    .await;
                // Not while a new wallpaper is on its way: it will start from
                // what is on screen.
                let Ok(idle) = this.update_in(cx, |this, _, _| this.can_drift(key)) else {
                    return;
                };
                if !idle {
                    continue;
                }

                let motion = Motion::at(
                    drift_minutes(started.elapsed()),
                    settings.drift,
                    settings.morph,
                );
                let (grid, image) = cx
                    .background_executor()
                    .spawn({
                        let (settings, output) = (settings.clone(), output.clone());
                        async move {
                            render_frame(
                                &settings,
                                output.as_deref(),
                                generation,
                                width,
                                height,
                                scale,
                                motion,
                            )
                        }
                    })
                    .await;
                let shown = this.update_in(cx, |this, window, cx| {
                    // A render may have started while this frame was made.
                    if this.can_drift(key) {
                        this.set_frame(grid, image, window, cx);
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
        }));
    }

    /// Puts `image` (showing `grid`) on screen and drops the image it
    /// replaces.
    fn set_frame(
        &mut self,
        grid: Grid,
        image: Arc<RenderImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.grid = Some(grid);
        if let Some(old) = self.image.replace(image) {
            // Still on screen until the next frame; gpui defers the drop
            // until the atlas no longer needs it.
            window.drop_image(old).ok();
        }
        cx.notify();
    }

    /// Plays the dissolve from `old` to `new`, a frame every
    /// `TRANSITION_FRAME`. `image` is `new`, already rendered.
    #[allow(clippy::too_many_arguments)]
    fn dissolve(
        &mut self,
        old: Grid,
        new: Grid,
        image: Arc<RenderImage>,
        settings: &Wallpaper,
        scale: f32,
        key: Key,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let colours = wallpaper::palette(settings.palette);
        let cell = cell_px(settings.cell, scale);
        let (width, height, ..) = key;
        let settings = settings.clone();

        self.transition = Some(cx.spawn_in(window, async move |this, cx| {
            let frames = cx
                .background_executor()
                .spawn({
                    let new = new.clone();
                    async move {
                        let mut frames = wallpaper::transition(&old, &new, TRANSITION_STEPS);
                        // The last frame is `new`, which is already rendered.
                        frames.pop();
                        frames
                    }
                })
                .await;
            for frame in frames {
                cx.background_executor().timer(TRANSITION_FRAME).await;
                let (frame, image) = cx
                    .background_executor()
                    .spawn(async move {
                        let pixels = wallpaper::pixels(&frame, cell, width, height, colours);
                        let image = Arc::new(RenderImage::new([image::Frame::new(pixels)]));
                        (frame, image)
                    })
                    .await;
                let shown = this.update_in(cx, |this, window, cx| {
                    this.set_frame(frame, image, window, cx);
                });
                if shown.is_err() {
                    return;
                }
            }

            cx.background_executor().timer(TRANSITION_FRAME).await;
            this.update_in(cx, |this, window, cx| {
                this.set_frame(new, image, window, cx);
                this.start_drift(key, &settings, scale, window, cx);
            })
            .ok();
        }));
    }
}

impl Render for Backdrop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let (width, height) = physical_size(window.viewport_size(), scale);
        let cell = cell_px(cx.global::<crate::Settings>().0.wallpaper.cell, scale);
        let key = (width, height, cell, self.state.read(cx).generation);

        if self.rendered == Some(key) {
            // Back to what is on screen (or heading there), e.g. after a
            // resize and back: whatever is rendering is stale.
            self.rendering = None;
        } else if self.rendering.as_ref().map(|(wanted, _)| *wanted) != Some(key)
            // gpui clamps a layer-shell surface to 1x1 until the compositor
            // configures it, and draws it once like that. Rendering a
            // wallpaper for that would be a waste, so wait for a size that
            // holds at least one cell.
            && width >= cell
            && height >= cell
        {
            self.render_in_background(key, scale, window, cx);
        }

        // The image has the window's physical size, and `RenderImage` is
        // laid out at scale 1.0, so stretching it over the window's logical
        // size maps one image pixel to one device pixel.
        div()
            .size_full()
            .bg(rgb(CANVAS))
            .children(self.image.clone().map(|image| {
                img(ImageSource::Render(image))
                    .size_full()
                    .object_fit(ObjectFit::Fill)
            }))
    }
}

/// The field for a photo picked by `seed` from the configured directory.
fn photo_field(
    settings: &Wallpaper,
    seed: u64,
    cols: usize,
    rows: usize,
) -> Result<Vec<f32>, String> {
    let directory = settings
        .directory()
        .ok_or("no directory is set for the photos source")?;
    let photos = wallpaper::photos_in(&directory);
    let count = u64::try_from(photos.len()).unwrap_or(u64::MAX);
    let path = usize::try_from(seed % count.max(1))
        .ok()
        .and_then(|index| photos.get(index))
        .ok_or_else(|| format!("no pictures in {}", directory.display()))?;

    let picture =
        wallpaper::load_picture(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(wallpaper::photo(&picture, cols, rows))
}

/// `generate`, with the pixels ready for gpui.
fn render_frame(
    settings: &Wallpaper,
    output: Option<&str>,
    generation: u64,
    width: u32,
    height: u32,
    scale: f32,
    motion: Motion,
) -> (Grid, Arc<RenderImage>) {
    let (grid, image) = generate(settings, output, generation, width, height, scale, motion);
    (grid, Arc::new(RenderImage::new([image::Frame::new(image)])))
}

/// Renders one wallpaper: the dithered cells and their pixels (BGRA).
fn generate(
    settings: &Wallpaper,
    output: Option<&str>,
    generation: u64,
    width: u32,
    height: u32,
    scale: f32,
    motion: Motion,
) -> (Grid, image::RgbaImage) {
    let cell = cell_px(settings.cell, scale);
    let (cols, rows) = wallpaper::grid_size(width, height, cell);
    let seed = wallpaper::seed_for(generation, output.unwrap_or(""));

    let photos = (settings.source == Source::Photos)
        .then(|| photo_field(settings, seed, cols, rows))
        .and_then(|field| match field {
            Ok(field) => Some(field),
            Err(why) => {
                eprintln!("wallpaper: {why}; using flow lines instead");
                None
            }
        });
    let mut field = photos.unwrap_or_else(|| match settings.source {
        Source::Blobs => wallpaper::blobs(seed, cols, rows, settings.scale, motion),
        _ => wallpaper::flow(seed, cols, rows, settings.scale, motion),
    });

    wallpaper::tone(&mut field, settings.brightness, settings.contrast);
    let colours = wallpaper::palette(settings.palette);
    let grid = wallpaper::dither(&field, cols, rows, colours.len());
    let image = wallpaper::pixels(&grid, cell, width, height, colours);
    (grid, image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn physical_size_rounds() {
        assert_eq!(physical_size(size(px(1920.), px(1080.)), 1.0), (1920, 1080));
        assert_eq!(physical_size(size(px(1536.), px(864.)), 1.25), (1920, 1080));
        assert_eq!(physical_size(size(px(1280.4), px(720.)), 1.5), (1921, 1080));
    }

    #[test]
    fn cell_px_rounds_and_floors_at_one() {
        assert_eq!(cell_px(6, 1.0), 6);
        assert_eq!(cell_px(6, 1.25), 8);
        assert_eq!(cell_px(6, 2.0), 12);
        assert_eq!(cell_px(0, 1.0), 1);
    }

    #[test]
    fn step_interval_matches_steps() {
        assert_eq!(step_interval(6), Duration::from_millis(166));
        assert_eq!(step_interval(1), Duration::from_millis(1000));
        assert_eq!(step_interval(0), Duration::from_millis(1000));
    }

    #[test]
    fn late_steps_wait_for_the_next_boundary() {
        let interval = Duration::from_millis(100);
        let wait = |ms| until_next_step(Duration::from_millis(ms), interval);

        assert_eq!(wait(0), Duration::from_millis(100));
        assert_eq!(wait(30), Duration::from_millis(70));
        // A step that ran 50 ms late still lands on the 200 ms boundary.
        assert_eq!(wait(150), Duration::from_millis(50));
        // One that missed a whole step skips it.
        assert_eq!(wait(250), Duration::from_millis(50));
        assert_eq!(wait(300), Duration::from_millis(100));
    }

    #[test]
    fn drift_minutes_wraps_at_six_hours() {
        assert!(drift_minutes(Duration::ZERO).abs() < 1e-6);
        assert!((drift_minutes(Duration::from_secs(90)) - 1.5).abs() < 1e-6);
        let wrapped = Duration::from_mins(6 * 60 + 1);
        assert!((drift_minutes(wrapped) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn generate_fills_the_requested_size() {
        let settings = Wallpaper::default();
        let (grid, image) = generate(&settings, Some("DP-1"), 1, 100, 50, 1.0, Motion::STILL);

        assert_eq!((image.width(), image.height()), (100, 50));
        assert_eq!((grid.cols, grid.rows), (25, 13));
        assert_eq!(grid.cells.len(), 25 * 13);
    }

    #[test]
    fn generate_differs_per_output_and_generation() {
        let settings = Wallpaper::default();
        let render = |output, generation| {
            generate(&settings, output, generation, 200, 100, 1.0, Motion::STILL).0
        };

        assert_eq!(render(Some("DP-1"), 1), render(Some("DP-1"), 1));
        assert_ne!(render(Some("DP-1"), 1), render(Some("eDP-1"), 1));
        assert_ne!(render(Some("DP-1"), 1), render(Some("DP-1"), 2));
    }

    #[test]
    fn photos_without_pictures_fall_back_to_flow() {
        let flow = Wallpaper::default();
        let photos = Wallpaper {
            source: Source::Photos,
            directory: Some("/nonexistent/bark/photos".to_owned()),
            ..Wallpaper::default()
        };

        assert!(photo_field(&photos, 1, 10, 10).is_err());
        assert_eq!(
            generate(&photos, None, 1, 100, 50, 1.0, Motion::STILL).0,
            generate(&flow, None, 1, 100, 50, 1.0, Motion::STILL).0
        );
    }
}
