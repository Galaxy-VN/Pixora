//! Viewer side of video playback: the player's state, its controls, frame grabs and trimming.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::{Disableable, Selectable};
use gpui_kit::{
    AppContext, Bounds, Context, Div, ParentElement, Pixels, RenderImage, SharedString, Size,
    Styled, Window, div, img, point, px, rgb, rgba, size,
};
use image::RgbaImage;

use crate::app::{
    BAR_TINT, DarkButtonExt, JobToast, PixoraApp, ThumbState, file_name, progress_toast,
    short_error,
};
use crate::scan::unique_path;
use crate::video::{Player, PlayerSettings, PlayerStatus, VideoView, format_time};
use crate::viewer::{range_track, slider_track};
use crate::{SetTrimEnd, SetTrimStart, ToggleMute, VolumeDown, VolumeUp};

/// Shortest clip the trim UI and the encoder accept, in seconds.
const MIN_CLIP: f64 = 0.1;
/// Seconds one arrow press moves a video.
const SEEK_STEP: f64 = 5.0;
/// Presses closer together than this add up, and the total stays on screen this long.
const SEEK_BURST: Duration = Duration::from_millis(800);
/// Fastest accepted repeat, so holding the key does not race to the end.
const SEEK_REPEAT: Duration = Duration::from_millis(100);
/// Percent one `↑` / `↓` press changes the volume by.
const VOLUME_STEP: f64 = 5.0;
/// The volume is saved once it has stopped changing for this long.
const VOLUME_SAVE_DELAY: Duration = Duration::from_millis(300);

/// The volume (0..=1) after one arrow press, kept on whole percents.
fn step_volume(volume: f64, up: bool) -> f64 {
    let step = if up { VOLUME_STEP } else { -VOLUME_STEP };
    ((volume * 100.0).round() + step).clamp(0.0, 100.0) / 100.0
}

/// The label shown over the picture while keys change the position or the volume.
fn pill(text: String) -> Div {
    div()
        .px(px(14.0))
        .py(px(8.0))
        .rounded_full()
        .bg(rgba(0x000000b3))
        .text_color(rgb(0xffffff))
        .text_size(px(16.0))
        .child(text)
}

/// Arrow presses that are adding up into one jump.
pub(super) struct SeekBurst {
    /// Signed seconds shown on screen.
    total: f64,
    /// Where the player was last asked to go.
    target: f64,
    at: Instant,
}

/// The burst after one more press, or `None` when the press comes too soon to count.
fn next_burst(
    last: Option<&SeekBurst>,
    forward: bool,
    position: f64,
    duration: f64,
    now: Instant,
) -> Option<SeekBurst> {
    let step = if forward { SEEK_STEP } else { -SEEK_STEP };
    let active = last.filter(|last| now.saturating_duration_since(last.at) < SEEK_BURST);
    let same_way = active.filter(|last| (last.total > 0.0) == forward);
    if same_way.is_some_and(|last| now.saturating_duration_since(last.at) < SEEK_REPEAT) {
        return None;
    }
    // Stops short of the end, so seeking forward never ends or loops the clip.
    let target =
        (active.map_or(position, |last| last.target) + step).clamp(0.0, (duration - 0.1).max(0.0));
    Some(SeekBurst {
        total: same_way.map_or(0.0, |last| last.total) + step,
        target,
        at: now,
    })
}

pub(super) struct VideoState {
    pub(super) path: PathBuf,
    player: Player,
    frame: Option<Arc<RenderImage>>,
    pub(super) status: PlayerStatus,
    view: Option<VideoView>,
    /// Playhead at the last redraw, so position changes alone redraw only 10 times a second.
    shown_position: f64,
    /// When the window last looked for a frame, to note redraw stalls in the video log.
    last_poll: Instant,
}

pub(super) struct TrimRange {
    pub(super) start: f64,
    pub(super) end: f64,
    pub(super) remove_audio: bool,
}

/// The part of the video that is on screen: the picture's rectangle clipped to the viewer area,
/// and the crop and pixel size to ask the player for. Never asks for more pixels than the source
/// region holds, because GPUI upscales a zoomed-in frame for free.
pub(super) fn visible_view(
    fit: Bounds<Pixels>,
    area: Size<Pixels>,
    scale: f32,
    native: (u32, u32),
) -> Option<(Bounds<Pixels>, VideoView)> {
    let (left, top) = (f32::from(fit.origin.x), f32::from(fit.origin.y));
    let (width, height) = (f32::from(fit.size.width), f32::from(fit.size.height));
    let (right, bottom) = (left + width, top + height);
    let (visible_left, visible_top) = (left.max(0.0), top.max(0.0));
    let visible_right = right.min(f32::from(area.width));
    let visible_bottom = bottom.min(f32::from(area.height));
    let (visible_width, visible_height) =
        (visible_right - visible_left, visible_bottom - visible_top);
    if visible_width < 1.0 || visible_height < 1.0 || width <= 0.0 || height <= 0.0 {
        return None;
    }
    // Rounding can put an edge a hair outside the video, which Media Foundation rejects.
    let src = [
        (visible_left - left) / width,
        (visible_top - top) / height,
        (visible_right - left) / width,
        (visible_bottom - top) / height,
    ]
    .map(|edge| edge.clamp(0.0, 1.0));
    let pixels = |visible: f32, from: f32, to: f32, native: u32| {
        (visible * scale)
            .round()
            .min(((to - from) * native as f32).round())
            .max(2.0) as u32
    };
    let bounds = Bounds {
        origin: point(px(visible_left), px(visible_top)),
        size: size(px(visible_width), px(visible_height)),
    };
    Some((
        bounds,
        VideoView {
            src,
            width: pixels(visible_width, src[0], src[2], native.0),
            height: pixels(visible_height, src[1], src[3], native.1),
        },
    ))
}

pub(super) fn frame_file_stem(stem: &str, seconds: f64) -> String {
    let total = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{stem}_frame_{:02}-{:02}-{:03}",
        total / 60_000,
        total / 1000 % 60,
        total % 1000
    )
}

impl PixoraApp {
    pub(super) fn ensure_video(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.video.as_ref().is_some_and(|video| video.path == path) {
            return;
        }
        self.release_video();
        self.release_animation();
        let player = Player::open(
            path.to_path_buf(),
            PlayerSettings {
                autoplay: !cx.reduce_motion(),
                volume: self.settings.video_volume,
                muted: self.video_muted,
                looping: self.video_loop,
                track_gains: (0..self.track_mix.len())
                    .map(|track| self.track_gain(track))
                    .collect(),
            },
        );
        self.video = Some(VideoState {
            path: path.to_path_buf(),
            player,
            frame: None,
            status: PlayerStatus::default(),
            view: None,
            shown_position: 0.0,
            last_poll: Instant::now(),
        });
    }

    /// Looks for a new video frame on every display refresh, just before the window draws.
    fn arm_video_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_poll || self.video.is_none() {
            return;
        }
        self.video_poll = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.video_poll = false;
            this.poll_video(cx);
            this.arm_video_poll(window, cx);
        });
    }

    /// Stops the player and frees its picture. The player winds down in the background.
    pub(super) fn release_video(&mut self) {
        self.drop_video(false);
    }

    /// Like `release_video`, but returns only once the file is closed.
    pub(super) fn close_video(&mut self) {
        self.drop_video(true);
    }

    fn drop_video(&mut self, wait: bool) {
        self.trim = None;
        self.seek_burst = None;
        self.volume_shown = None;
        if let Some(state) = self.video.take() {
            if let Some(frame) = state.frame {
                self.queue_drop_image(frame);
            }
            if wait {
                state.player.close();
            }
        }
    }

    fn poll_video(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        if self
            .seek_burst
            .as_ref()
            .is_some_and(|burst| burst.at.elapsed() >= SEEK_BURST)
        {
            self.seek_burst = None;
            changed = true;
        }
        if self
            .volume_shown
            .is_some_and(|at| at.elapsed() >= SEEK_BURST)
        {
            self.volume_shown = None;
            changed = true;
        }
        let Some(state) = self.video.as_mut() else {
            return;
        };
        let idle = state.last_poll.elapsed();
        state.last_poll = Instant::now();
        let playing = state.status.loaded && !state.status.paused && !state.status.ended;
        if playing && idle >= Duration::from_millis(500) {
            let idle = idle.as_millis();
            crate::video::log_line(&format!("window was not redrawn for {idle} ms"));
        }
        let mut dropped = None;
        if let Some(frame) = state.player.take_frame()
            && let Some(rgba) = RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
        {
            // The player hands over BGRA, which is what RenderImage stores.
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]));
            dropped = state.frame.replace(image);
            changed = true;
        }
        let status = state.player.status();
        if status != state.status {
            let still = PlayerStatus {
                position: state.status.position,
                ..status.clone()
            };
            changed |=
                still != state.status || (status.position - state.shown_position).abs() >= 0.1;
            state.status = status.clone();
        }
        if changed {
            state.shown_position = status.position;
        }
        let grab = state.player.take_grab();
        if let Some(old) = dropped {
            self.queue_drop_image(old);
        }
        if status.loaded && status.width > 0 && self.viewer_dimensions.is_none() {
            self.viewer_dimensions = Some((status.width, status.height));
            changed = true;
        }
        match grab {
            Some(Ok(path)) => {
                self.add_saved(&path, cx);
                self.notify(Notification::success(format!(
                    "Saved \"{}\"",
                    file_name(&path)
                )));
                changed = true;
            }
            Some(Err(error)) => {
                self.notify(
                    Notification::error(short_error(&error.to_string()))
                        .title("Could not save the frame"),
                );
                changed = true;
            }
            None => {}
        }
        if changed {
            cx.notify();
        }
    }

    /// Lists a file the app just wrote next to the photos it is showing.
    fn add_saved(&mut self, out: &Path, cx: &mut Context<Self>) {
        if self.folder() == out.parent() && !self.images.iter().any(|path| path == out) {
            self.images.push(out.to_path_buf());
            self.facets = None;
            self.set_sort(self.sort_key, self.sort_descending, cx);
        }
    }

    pub(super) fn video_duration(&self) -> f64 {
        self.video
            .as_ref()
            .map_or(0.0, |video| video.status.duration)
    }

    pub(super) fn seek_fraction(&mut self, fraction: f32) {
        self.seek_hold = Some(Instant::now());
        if let Some(video) = &self.video {
            video
                .player
                .seek(f64::from(fraction.clamp(0.0, 1.0)) * video.status.duration);
        }
    }

    /// Jumps 5 s; quick presses add up.
    pub(super) fn seek_by(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(video) = &self.video else {
            return;
        };
        let (position, duration) = (video.status.position, video.status.duration);
        if duration <= 0.0 {
            return;
        }
        self.chrome_activity(cx);
        let Some(burst) = next_burst(
            self.seek_burst.as_ref(),
            forward,
            position,
            duration,
            Instant::now(),
        ) else {
            return;
        };
        if let Some(video) = &self.video {
            video.player.seek(burst.target);
        }
        self.seek_burst = Some(burst);
        cx.notify();
    }

    pub(super) fn set_video_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        // Whole percents, so the settings file holds 0.35 rather than the f32's 0.3499999940.
        let volume = (f64::from(volume.clamp(0.0, 1.0)) * 100.0).round() / 100.0;
        if let Some(video) = &self.video {
            video.player.set_volume(volume);
        }
        if volume != self.settings.video_volume {
            self.settings.video_volume = volume;
            // Replacing the task cancels the earlier one, so a drag writes the file once.
            self.volume_save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(VOLUME_SAVE_DELAY).await;
                this.update(cx, |this, _| this.flush_volume()).ok();
            }));
        }
        cx.notify();
    }

    /// Writes a volume change that is still waiting to be saved.
    pub(super) fn flush_volume(&mut self) {
        if self.volume_save.take().is_some() {
            self.save_settings();
        }
    }

    pub(super) fn on_volume_up(&mut self, _: &VolumeUp, _: &mut Window, cx: &mut Context<Self>) {
        self.nudge_volume(true, cx);
    }

    pub(super) fn on_volume_down(
        &mut self,
        _: &VolumeDown,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge_volume(false, cx);
    }

    fn nudge_volume(&mut self, up: bool, cx: &mut Context<Self>) {
        if !self.video_ready() {
            return;
        }
        let volume = step_volume(self.settings.video_volume, up);
        self.set_video_volume(volume as f32, cx);
        self.volume_shown = Some(Instant::now());
    }

    fn track_gain(&self, track: usize) -> f64 {
        self.track_mix.get(track).map_or(
            1.0,
            |&(volume, muted)| {
                if muted { 0.0 } else { f64::from(volume) }
            },
        )
    }

    /// Changes one audio track's volume or mute and tells the player.
    fn mix_track(
        &mut self,
        track: usize,
        change: impl FnOnce(&mut (f32, bool)),
        cx: &mut Context<Self>,
    ) {
        self.chrome_activity(cx);
        if self.track_mix.len() <= track {
            self.track_mix.resize(track + 1, (1.0, false));
        }
        change(&mut self.track_mix[track]);
        if let Some(video) = &self.video {
            video.player.set_track_volume(track, self.track_gain(track));
        }
        cx.notify();
    }

    pub(super) fn toggle_video_playback(&mut self, cx: &mut Context<Self>) {
        let play = self
            .video
            .as_ref()
            .is_some_and(|video| video.status.paused || video.status.ended);
        self.set_video_playing(play, cx);
    }

    pub(super) fn set_video_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        if let Some(video) = &self.video {
            if playing {
                video.player.play();
            } else {
                video.player.pause();
            }
        }
        cx.notify();
    }

    /// A video is open and its picture can be played.
    pub(super) fn video_ready(&self) -> bool {
        self.video
            .as_ref()
            .is_some_and(|video| video.status.loaded && video.status.error.is_none())
    }

    pub(super) fn step_video(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(video) = &self.video {
            video.player.step(forward);
        }
        cx.notify();
    }

    pub(super) fn on_toggle_mute(
        &mut self,
        _: &ToggleMute,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chrome_activity(cx);
        self.toggle_mute(cx);
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.video_muted = !self.video_muted;
        if let Some(video) = &self.video {
            video.player.set_muted(self.video_muted);
        }
        cx.notify();
    }

    fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        self.video_loop = !self.video_loop;
        if let Some(video) = &self.video {
            video.player.set_looping(self.video_loop);
        }
        cx.notify();
    }

    fn save_frame(&mut self) {
        let Some(video) = &self.video else {
            return;
        };
        let stem = video.path.file_stem().unwrap_or_default().to_string_lossy();
        let dir = video.path.parent().unwrap_or_else(|| Path::new("."));
        let name = frame_file_stem(&stem, video.status.position);
        video.player.grab(unique_path(dir, &name, "png"));
    }

    // ---- trim ----

    pub(super) fn begin_trim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let duration = self.video_duration();
        if duration <= 0.0 {
            return;
        }
        self.chrome_activity(cx);
        self.trim = Some(TrimRange {
            start: 0.0,
            end: duration,
            remove_audio: false,
        });
        self.trim_slider
            .update(cx, |slider, cx| slider.set_value((0.0, 1000.0), window, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn trim_slider_moved(&mut self, from: f32, to: f32, cx: &mut Context<Self>) {
        let (Some(trim), Some(video)) = (self.trim.as_mut(), self.video.as_ref()) else {
            return;
        };
        let duration = video.status.duration;
        let start = f64::from(from) / 1000.0 * duration;
        let end = f64::from(to) / 1000.0 * duration;
        let start_moved = (start - trim.start).abs() > (end - trim.end).abs();
        trim.start = start;
        trim.end = end;
        video.player.seek(if start_moved { start } else { end });
        cx.notify();
    }

    /// Sets one end of the clip to the playhead and moves the slider to match.
    fn mark_trim(&mut self, start_side: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        let (Some(trim), Some(video)) = (self.trim.as_mut(), self.video.as_ref()) else {
            return;
        };
        let (position, duration) = (video.status.position, video.status.duration);
        if start_side {
            trim.start = position.min(trim.end - MIN_CLIP).max(0.0);
        } else {
            trim.end = position.max(trim.start + MIN_CLIP).min(duration);
        }
        let range = (
            (trim.start / duration * 1000.0) as f32,
            (trim.end / duration * 1000.0) as f32,
        );
        self.trim_slider
            .update(cx, |slider, cx| slider.set_value(range, window, cx));
        cx.notify();
    }

    pub(super) fn on_set_trim_start(
        &mut self,
        _: &SetTrimStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mark_trim(true, window, cx);
    }

    pub(super) fn on_set_trim_end(
        &mut self,
        _: &SetTrimEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mark_trim(false, window, cx);
    }

    fn export_trim(&mut self, cx: &mut Context<Self>) {
        let (Some(trim), Some(video)) = (self.trim.take(), self.video.as_ref()) else {
            return;
        };
        let source = video.path.clone();
        self.chrome_activity(cx);
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let dir = source.parent().unwrap_or_else(|| Path::new("."));
        let output = unique_path(dir, &format!("{stem}_trimmed"), "mp4");
        let name = file_name(&output);
        let toast = SharedString::from(format!("job:{}", self.next_job));
        self.next_job += 1;

        let progress = Arc::new(AtomicU32::new(0));
        let done = Arc::new(AtomicBool::new(false));
        self.trim_task = Some(cx.spawn(async move |this, cx| {
            let export = {
                let (progress, done, output) = (progress.clone(), done.clone(), output.clone());
                cx.background_spawn(async move {
                    let result = crate::trim::export(
                        &source,
                        &output,
                        trim.start,
                        trim.end,
                        trim.remove_audio,
                        &progress,
                    );
                    done.store(true, Ordering::Release);
                    result
                })
            };
            while !done.load(Ordering::Acquire) {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let percent = progress.load(Ordering::Relaxed) / 10;
                let note = progress_toast(
                    format!("Exporting \"{name}\""),
                    Some(percent as f32 / 100.0),
                    format!("{percent}%"),
                )
                .id1::<JobToast>(toast.clone());
                if this
                    .update(cx, |this, cx| {
                        this.notify(note);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = export.await;
            this.update(cx, |this, cx| {
                this.trim_task = None;
                let note = match result {
                    Ok(clip) => {
                        this.add_saved(&clip.path, cx);
                        let suffix = if clip.audio_dropped {
                            " (an audio track in an unsupported format was left out)"
                        } else {
                            ""
                        };
                        Notification::success(format!("Saved \"{name}\"{suffix}"))
                    }
                    Err(error) => Notification::error(short_error(&format!("{error:#}")))
                        .title("Could not export the clip"),
                };
                this.notify(note.id1::<JobToast>(toast));
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    // ---- rendering ----

    /// The picture layer of the viewer area. Video sits at the visible part of its rectangle only,
    /// so a zoomed 4K video still costs one window-sized frame.
    pub(super) fn render_video_surface(
        &mut self,
        path: &Path,
        fit: Bounds<Pixels>,
        area: Size<Pixels>,
        sliding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.ensure_video(path, cx);
        self.arm_video_poll(window, cx);
        let scale = window.scale_factor();
        let mut layer = div().absolute().left(px(0.0)).top(px(0.0)).size_full();
        let Some(video) = self.video.as_mut() else {
            return layer;
        };
        if let Some(error) = &video.status.error {
            return layer
                .flex()
                .items_center()
                .justify_center()
                .px(px(24.0))
                .text_center()
                .text_color(rgb(0xa1a1aa))
                .child(error.clone());
        }
        let visible = self
            .viewer_dimensions
            .and_then(|native| visible_view(fit, area, scale, native));
        if let Some((bounds, view)) = visible {
            // A sliding panel changes the size every frame; stretch the last picture until it
            // settles instead of building new textures each time. A new crop still goes out.
            let resize_only = video.view.is_some_and(|sent| sent.src == view.src);
            if video.view != Some(view) && !(sliding && resize_only) {
                video.player.set_view(view);
                video.view = Some(view);
            }
            let picture = match (&video.frame, self.thumbs.get(path)) {
                (Some(frame), _) => Some((frame.clone(), bounds)),
                (None, Some(ThumbState::Ready(thumb))) => Some((thumb.clone(), fit)),
                _ => None,
            };
            if let Some((image, at)) = picture {
                layer = layer.child(
                    div()
                        .absolute()
                        .left(at.origin.x)
                        .top(at.origin.y)
                        .w(at.size.width)
                        .h(at.size.height)
                        .child(img(image).size_full()),
                );
            }
        }
        if let Some(burst) = &self.seek_burst {
            let inset = area.width * 0.12;
            let side = div()
                .absolute()
                .top(px(0.0))
                .bottom(px(0.0))
                .flex()
                .items_center();
            let (side, sign) = if burst.total > 0.0 {
                (side.right(inset), "+")
            } else {
                (side.left(inset), "−")
            };
            layer = layer.child(side.child(pill(format!("{sign}{:.0} s", burst.total.abs()))));
        }
        if self.volume_shown.is_some() {
            let percent = self.settings.video_volume * 100.0;
            let muted = if self.video_muted { " (muted)" } else { "" };
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .top(area.height * 0.08)
                    .flex()
                    .justify_center()
                    .child(pill(format!("Volume {percent:.0}%{muted}"))),
            );
        }
        layer
    }

    /// Keeps the seek slider on the playhead unless the user is dragging it.
    pub(super) fn sync_video_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(video) = &self.video else {
            return;
        };
        let held = self
            .seek_hold
            .is_some_and(|at| at.elapsed() < Duration::from_millis(400));
        let duration = video.status.duration;
        if !held && duration > 0.0 {
            let target = (video.status.position / duration * 1000.0).clamp(0.0, 1000.0) as f32;
            if (self.seek_slider.read(cx).value().start() - target).abs() > 0.5 {
                self.seek_slider
                    .update(cx, |slider, cx| slider.set_value(target, window, cx));
            }
        }
        let volume = self.settings.video_volume as f32 * 100.0;
        if (self.volume_slider.read(cx).value().start() - volume).abs() > 0.5 {
            self.volume_slider
                .update(cx, |slider, cx| slider.set_value(volume, window, cx));
        }
        let tracks = video.status.audio_tracks;
        while self.track_sliders.len() < tracks {
            let track = self.track_sliders.len();
            let volume = self.track_mix.get(track).map_or(1.0, |mix| mix.0) * 100.0;
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.0)
                    .max(100.0)
                    .step(1.0)
                    .default_value(volume)
            });
            let subscription = cx.subscribe_in(
                &slider,
                window,
                move |this, _, event: &SliderEvent, window, cx| {
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    let volume = (value.start() / 100.0).clamp(0.0, 1.0);
                    this.mix_track(track, |mix| mix.0 = volume, cx);
                    if matches!(event, SliderEvent::Release(_)) {
                        window.focus(&this.focus, cx);
                    }
                },
            );
            self.track_sliders.push((slider, subscription));
        }
    }

    pub(super) fn render_seek_row(&self, cx: &mut Context<Self>) -> Div {
        let (position, duration) = self.video.as_ref().map_or((0.0, 0.0), |video| {
            (video.status.position, video.status.duration)
        });
        let thumb_at = (self.seek_slider.read(cx).value().start() / 1000.0).clamp(0.0, 1.0);
        let time = |seconds: f64| {
            div()
                .w(px(52.0))
                .flex_none()
                .text_color(rgb(0xa1a1aa))
                .text_size(px(12.0))
                .child(format_time(seconds))
        };
        div()
            .h(px(36.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(14.0))
            .bg(rgba(BAR_TINT))
            .border_t(px(1.0))
            .border_color(rgb(0x27272a))
            .child(time(position))
            .child(slider_track(&self.seek_slider, thumb_at).flex_1().min_w_0())
            .child(time(duration).text_right())
    }

    /// One mute button and volume slider per audio track.
    pub(super) fn render_tracks_row(&self, cx: &mut Context<Self>) -> Div {
        let tracks = self
            .video
            .as_ref()
            .map_or(0, |video| video.status.audio_tracks);
        let mut row = div()
            .h(px(44.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(16.0))
            .px(px(14.0))
            .bg(rgba(BAR_TINT))
            .border_t(px(1.0))
            .border_color(rgb(0x27272a));
        for (track, (slider, _)) in self.track_sliders.iter().enumerate().take(tracks) {
            let muted = self.track_mix.get(track).is_some_and(|mix| mix.1);
            let volume_at = (slider.read(cx).value().start() / 100.0).clamp(0.0, 1.0);
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Button::new(("track-mute", track))
                            .icon(if muted {
                                IconName::VolumeX
                            } else {
                                IconName::Volume2
                            })
                            .tooltip(if muted { "Unmute track" } else { "Mute track" })
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.mix_track(track, |mix| mix.1 = !mix.1, cx);
                                window.focus(&this.focus, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_color(rgb(0xe4e4e7))
                            .text_size(px(12.0))
                            .child(format!("Track {}", track + 1)),
                    )
                    .child(slider_track(slider, volume_at).w(px(96.0))),
            );
        }
        row
    }

    pub(super) fn render_trim_row(&self, cx: &mut Context<Self>) -> Div {
        let duration = self.video_duration().max(0.001);
        let (start, end, remove_audio) = self.trim.as_ref().map_or((0.0, 0.0, false), |trim| {
            (trim.start, trim.end, trim.remove_audio)
        });
        let has_audio = self
            .video
            .as_ref()
            .is_some_and(|video| video.status.has_audio);
        let mut row = div()
            .h(px(44.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(14.0))
            .bg(rgba(BAR_TINT))
            .border_t(px(1.0))
            .border_color(rgb(0x27272a))
            .child(
                Button::new("trim-start")
                    .label("Start")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.mark_trim(true, window, cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .child(
                div()
                    .text_color(rgb(0xe4e4e7))
                    .text_size(px(12.0))
                    .child(format_time(start)),
            )
            .child(
                range_track(
                    &self.trim_slider,
                    (start / duration) as f32,
                    (end / duration) as f32,
                )
                .flex_1()
                .min_w_0(),
            )
            .child(
                div()
                    .text_color(rgb(0xe4e4e7))
                    .text_size(px(12.0))
                    .child(format_time(end)),
            )
            .child(
                Button::new("trim-end")
                    .label("End")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.mark_trim(false, window, cx);
                        window.focus(&this.focus, cx);
                    })),
            );
        if has_audio {
            row = row.child(
                Button::new("remove-audio")
                    .icon(IconName::VolumeX)
                    .label("Remove audio")
                    .ghost()
                    .on_dark(cx)
                    .selected(remove_audio)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(trim) = this.trim.as_mut() {
                            trim.remove_audio = !trim.remove_audio;
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    })),
            );
        }
        row.child(
            Button::new("trim-export")
                .label("Export")
                .primary()
                .disabled(end - start < MIN_CLIP)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.export_trim(cx);
                    window.focus(&this.focus, cx);
                })),
        )
        .child(
            Button::new("trim-cancel")
                .label("Cancel")
                .ghost()
                .on_dark(cx)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.trim = None;
                    this.chrome_activity(cx);
                    window.focus(&this.focus, cx);
                    cx.notify();
                })),
        )
    }

    /// Transport, volume, loop and frame-grab buttons that take the place of the animation controls.
    /// The clip is running: not paused and not at its end.
    pub(super) fn video_playing(&self) -> bool {
        self.video
            .as_ref()
            .is_some_and(|video| !video.status.paused && !video.status.ended)
    }

    pub(super) fn video_controls(&self, strip: Div, cx: &mut Context<Self>) -> Div {
        let playing = self.video_playing();
        let volume_at = (self.volume_slider.read(cx).value().start() / 100.0).clamp(0.0, 1.0);
        let mut strip = strip
            .child(
                Button::new("frame-prev")
                    .icon(IconName::StepBack)
                    .tooltip("Previous frame (,)")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_video(false, cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .child(
                Button::new("play-pause")
                    .icon(if playing {
                        IconName::Pause
                    } else {
                        IconName::Play
                    })
                    .tooltip(if playing {
                        "Pause (Space)"
                    } else {
                        "Play (Space)"
                    })
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_video_playback(cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .child(
                Button::new("frame-next")
                    .icon(IconName::StepForward)
                    .tooltip("Next frame (.)")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_video(true, cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .child(
                Button::new("mute")
                    .icon(if self.video_muted {
                        IconName::VolumeX
                    } else {
                        IconName::Volume2
                    })
                    .tooltip(if self.video_muted {
                        "Unmute (M)"
                    } else {
                        "Mute (M)"
                    })
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_mute(cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .child(slider_track(&self.volume_slider, volume_at).w(px(72.0)));
        if self
            .video
            .as_ref()
            .is_some_and(|video| video.status.audio_tracks >= 2)
        {
            strip = strip.child(
                Button::new("audio-tracks")
                    .icon(IconName::AudioLines)
                    .tooltip("Audio tracks")
                    .ghost()
                    .on_dark(cx)
                    .selected(self.show_tracks)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_tracks = !this.show_tracks;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    })),
            );
        }
        strip
            .child(
                Button::new("loop")
                    .icon(IconName::Repeat)
                    .tooltip("Loop")
                    .ghost()
                    .on_dark(cx)
                    .selected(self.video_loop)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_loop(cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .child(
                Button::new("save-frame")
                    .icon(IconName::Camera)
                    .tooltip("Save frame as PNG")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_frame();
                        window.focus(&this.focus, cx);
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    #[test]
    fn whole_video_visible_asks_for_screen_pixels() {
        let (visible, view) = visible_view(
            bounds(100.0, 50.0, 400.0, 225.0),
            size(px(600.0), px(325.0)),
            1.0,
            (3840, 2160),
        )
        .unwrap();
        assert_eq!(view.src, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!((view.width, view.height), (400, 225));
        assert_eq!(visible, bounds(100.0, 50.0, 400.0, 225.0));
    }

    #[test]
    fn zoomed_video_crops_and_caps_at_native_pixels() {
        let (visible, view) = visible_view(
            bounds(-1500.0, -800.0, 3600.0, 2025.0),
            size(px(600.0), px(325.0)),
            2.0,
            (3840, 2160),
        )
        .unwrap();
        let expected = [0.4167, 0.395, 0.5833, 0.5556];
        for (got, want) in view.src.iter().zip(expected) {
            assert!((got - want).abs() < 0.001, "{:?}", view.src);
        }
        assert_eq!((view.width, view.height), (640, 347));
        assert_eq!(visible, bounds(0.0, 0.0, 600.0, 325.0));
    }

    #[test]
    fn crop_never_leaves_the_video() {
        // A real letterbox whose right edge rounds past the picture: (left + width - left) / width
        // is 1.0000001, which Media Foundation rejects, freezing the picture.
        let (_, view) = visible_view(
            bounds(207.22223, 0.0, 1379.5555, 776.0),
            size(px(1794.0), px(776.0)),
            1.0,
            (1920, 1080),
        )
        .unwrap();
        assert_eq!(view.src, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn video_outside_the_area_is_not_requested() {
        let view = visible_view(
            bounds(700.0, 0.0, 400.0, 225.0),
            size(px(600.0), px(325.0)),
            1.0,
            (1920, 1080),
        );
        assert!(view.is_none());
    }

    #[test]
    fn volume_steps_stay_in_range() {
        assert_eq!(step_volume(0.5, true), 0.55);
        assert_eq!(step_volume(0.98, true), 1.0);
        assert_eq!(step_volume(0.03, false), 0.0);
        let full = (0..20).fold(0.0, |volume, _| step_volume(volume, true));
        assert_eq!(full, 1.0);
    }

    #[test]
    fn frame_names_carry_the_timestamp() {
        assert_eq!(frame_file_stem("clip", 83.45), "clip_frame_01-23-450");
        assert_eq!(frame_file_stem("clip", 3725.0), "clip_frame_62-05-000");
    }

    #[test]
    fn arrow_presses_add_up() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let press = |last: Option<&SeekBurst>, forward, ms| {
            next_burst(last, forward, 10.0, 60.0, at(ms)).unwrap()
        };
        let first = press(None, true, 0);
        let second = press(Some(&first), true, 200);
        let third = press(Some(&second), true, 400);
        assert_eq!((third.target, third.total), (25.0, 15.0));
        // Held key: a repeat this soon is ignored.
        assert!(next_burst(Some(&third), true, 10.0, 60.0, at(450)).is_none());
        let back = press(Some(&third), false, 450);
        assert_eq!((back.target, back.total), (20.0, -5.0));
        // A pause starts again from the playhead.
        let later = press(Some(&third), true, 1400);
        assert_eq!((later.target, later.total), (15.0, 5.0));
        let low = next_burst(None, false, 2.0, 60.0, start).unwrap();
        assert_eq!(low.target, 0.0);
        let high = next_burst(None, true, 59.0, 60.0, start).unwrap();
        assert_eq!(high.target, 59.9);
    }
}
