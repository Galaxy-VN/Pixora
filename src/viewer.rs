use std::path::Path;
use std::time::{Duration, Instant};

use super::app::{BAR_TINT, DarkButtonExt, PixoraApp, SURFACE_TINT, Screen};
use super::gallery::{app_item, convert_submenu, path_items, strip_item, wallpaper_item};
use super::marks::Flag;
use super::scan::{is_editable, is_frame_source, is_video};
use super::thumbs::decode_frames;
use crate::{
    Back, Edit, MoveToRecycleBin, Next, NextFile, NextFrame, Pick, Prev, PrevFile, PrevFrame,
    Rate0, Rate1, Rate2, Rate3, Rate4, Rate5, Refresh, Reject, ToggleFullscreen, ToggleInfo,
    TogglePlayback, Unflag, ZoomFit, ZoomIn, ZoomOut,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{Disableable, Selectable};
use gpui_kit::{
    Anchor, AppContext, Bounds, Context, Div, Entity, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Point, Size, Styled, StyledImage, Window, div, image_cache,
    img, point, px, relative, rgb, rgba, size,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SetCursor;

const ROW_HEIGHT: f32 = 44.0;
const SEEK_ROW_HEIGHT: f32 = 36.0;
const INFO_PANEL_WIDTH: f32 = 300.0;
/// Idle time before a video's chrome hides itself.
const CHROME_IDLE: Duration = Duration::from_millis(3000);
/// Wait after a single click on the picture before hiding chrome; a second click cancels it.
const CLICK_HIDE_DELAY: Duration = Duration::from_millis(220);
/// Press and release within this many pixels are a click, not a pan drag.
const CLICK_SLOP: f32 = 4.0;

/// A row of `height` px clipped to `open` of its height. `anchor_bottom` slides the inner row
/// upward (top toolbar collapsing up); otherwise the inner row is anchored to the top and slides
/// down (bottom rows).
fn revealed_row(open: f32, height: f32, anchor_bottom: bool, row: Div) -> Div {
    let row = row.absolute().left_0().right_0().h(px(height));
    let row = if anchor_bottom {
        row.bottom_0()
    } else {
        row.top_0()
    };
    div()
        .relative()
        .flex_shrink_0()
        .h(px(height * open.clamp(0.0, 1.0)))
        .overflow_hidden()
        .child(row)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ChromeHeights {
    top: f32,
    strip: f32,
    seek: f32,
    tracks: f32,
    trim: f32,
}

impl ChromeHeights {
    fn total(self) -> f32 {
        self.top + self.strip + self.seek + self.tracks + self.trim
    }
}

fn chrome_heights(
    chrome_open: f32,
    tracks_open: f32,
    trim_open: f32,
    is_video: bool,
    fullscreen: bool,
) -> ChromeHeights {
    if fullscreen {
        return ChromeHeights {
            top: 0.0,
            strip: 0.0,
            seek: 0.0,
            tracks: 0.0,
            trim: 0.0,
        };
    }
    let open = chrome_open.clamp(0.0, 1.0);
    ChromeHeights {
        top: ROW_HEIGHT * open,
        strip: ROW_HEIGHT * open,
        seek: if is_video {
            SEEK_ROW_HEIGHT * open
        } else {
            0.0
        },
        tracks: if is_video {
            ROW_HEIGHT * open * tracks_open.clamp(0.0, 1.0)
        } else {
            0.0
        },
        trim: if is_video {
            ROW_HEIGHT * open * trim_open.clamp(0.0, 1.0)
        } else {
            0.0
        },
    }
}

fn within_click_slop(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    (f32::from(to.x) - f32::from(from.x)).abs() <= CLICK_SLOP
        && (f32::from(to.y) - f32::from(from.y)).abs() <= CLICK_SLOP
}

impl PixoraApp {
    fn viewing_video(&self) -> bool {
        self.images
            .get(self.current)
            .is_some_and(|path| is_video(path))
    }

    fn chrome_can_hide(&self) -> bool {
        matches!(self.screen, Screen::Viewer)
            && self.trim.is_none()
            && !self.chrome_hold
            && self.viewing_video()
    }

    /// Records activity in the video viewer: resets the idle countdown and reveals hidden chrome.
    pub(super) fn chrome_activity(&mut self, cx: &mut Context<Self>) {
        if !self.chrome_can_hide() {
            return;
        }
        self.chrome_activity_at = Instant::now();
        self.chrome_activity_gen = self.chrome_activity_gen.wrapping_add(1);
        self.chrome_click_hide = None; // dropping the Task cancels a pending click-hide
        if !self.chrome_shown {
            self.chrome_shown = true;
            cx.notify();
        }
    }

    /// A shortcut key while the controls are hidden shows only its on-screen indicator, so the
    /// viewer stays in focus; with the controls visible it resets the idle countdown as before.
    pub(super) fn key_activity(&mut self, cx: &mut Context<Self>) {
        if self.chrome_shown {
            self.chrome_activity(cx);
        }
    }

    /// Viewer entry/navigation/fullscreen toggle/leaving trim: show chrome with a fresh countdown.
    pub(super) fn reset_chrome(&mut self) {
        self.chrome_shown = true;
        self.chrome_activity_at = Instant::now();
        self.chrome_activity_gen = self.chrome_activity_gen.wrapping_add(1);
        self.chrome_click_hide = None;
        self.chrome_click_at = None;
        self.chrome_click_revealed = false;
        self.clip_click = false;
        self.clip_was_playing = None;
    }

    /// One detached watcher hides chrome after CHROME_IDLE without activity.
    fn arm_chrome_idle(&mut self, cx: &mut Context<Self>) {
        if self.chrome_idle_running || !self.chrome_shown || !self.chrome_can_hide() {
            return;
        }
        self.chrome_idle_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                let wait = this.update(cx, |this, _| {
                    (this.chrome_idle_running && this.chrome_shown && this.chrome_can_hide())
                        .then(|| CHROME_IDLE.saturating_sub(this.chrome_activity_at.elapsed()))
                });
                let Ok(Some(remaining)) = wait else { break };
                if remaining.is_zero() {
                    this.update(cx, |this, cx| {
                        if this.chrome_shown && this.chrome_can_hide() {
                            this.chrome_shown = false;
                            cx.notify();
                        }
                    })
                    .ok();
                    break;
                }
                cx.background_executor().timer(remaining).await;
            }
            this.update(cx, |this, _| this.chrome_idle_running = false)
                .ok();
        })
        .detach();
    }

    pub(crate) fn render_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let path = self.current_path();
        let name = path
            .as_ref()
            .and_then(|path| path.file_name())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let editable = path.as_ref().is_some_and(|path| is_editable(path));
        let is_video_path = path.as_ref().is_some_and(|path| is_video(path));
        let mark = path
            .as_ref()
            .map(|path| self.marks.get(path))
            .unwrap_or_default();
        let position = self
            .visible
            .iter()
            .position(|i| *i == self.current)
            .map_or_else(
                || "–".into(),
                |p| format!("{} / {}", p + 1, self.visible.len()),
            );

        let mut root = div().size_full().flex().flex_col().bg(rgba(SURFACE_TINT));

        let typing_zoom = self.zoom_input.read(cx).focus_handle(cx).is_focused(window);
        let was_held = self.chrome_hold;
        self.chrome_hold = typing_zoom;
        if was_held && !typing_zoom {
            // Blurring the zoom % box restarts the idle countdown.
            self.chrome_activity_at = Instant::now();
        }
        let chrome_mode = is_video_path && !self.fullscreen && self.trim.is_none();
        let chrome_target = !chrome_mode || self.chrome_shown;
        self.chrome_reveal.set(chrome_target);
        let chrome_open = self.chrome_reveal.sample(window, cx);
        let viewport = window.viewport_size();
        let tracks_row = is_video_path
            && self.show_tracks
            && self
                .video
                .as_ref()
                .is_some_and(|video| video.status.audio_tracks >= 2);
        self.info_reveal.set(self.show_info && chrome_target);
        let info_open = self.info_reveal.sample(window, cx);
        self.tracks_reveal.set(tracks_row);
        self.trim_reveal.set(self.trim.is_some());
        let tracks_open = self.tracks_reveal.sample(window, cx);
        let trim_open = self.trim_reveal.sample(window, cx);
        let heights = chrome_heights(
            chrome_open,
            tracks_open,
            trim_open,
            is_video_path,
            self.fullscreen,
        );
        let info_width = INFO_PANEL_WIDTH * info_open;
        let chrome_height = heights.total();
        self.arm_chrome_idle(cx);
        // The pointer goes away with the controls; Windows restores it on the next mouse message.
        if self.chrome_shown {
            self.cursor_hidden = false;
        } else if !self.cursor_hidden && self.chrome_can_hide() && window.is_window_hovered() {
            // SAFETY: a null cursor handle only hides the pointer.
            unsafe { SetCursor(std::ptr::null_mut()) };
            self.cursor_hidden = true;
        }

        if heights.top > 0.0 {
            let mut toolbar = div()
                .h(px(44.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .bg(rgba(BAR_TINT))
                .border_b(px(1.0))
                .border_color(rgb(0x27272a));
            toolbar = toolbar.child(
                Button::new("viewer-back")
                    .icon(IconName::ArrowLeft)
                    .label("Back")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.on_back(&Back, window, cx);
                    })),
            );
            toolbar = toolbar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.0))
                    .text_color(rgb(0xe4e4e7))
                    .text_size(px(13.0))
                    .truncate()
                    .child(name),
            );
            toolbar = toolbar.child(
                div()
                    .px(px(8.0))
                    .text_color(rgb(0xa1a1aa))
                    .text_size(px(12.0))
                    .child(position),
            );
            toolbar = toolbar.child(
                Button::new("toggle-info")
                    .icon(IconName::Info)
                    .tooltip("Info (i)")
                    .ghost()
                    .on_dark(cx)
                    .selected(self.show_info)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_info(cx);
                    })),
            );
            toolbar = toolbar.child(if is_video_path {
                Button::new("trim")
                    .icon(IconName::Scissors)
                    .label("Trim")
                    .ghost()
                    .on_dark(cx)
                    .disabled(self.video_duration() <= 0.0 || self.trim_task.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.begin_trim(window, cx)))
            } else {
                Button::new("edit")
                    .icon(IconName::Pencil)
                    .label("Edit")
                    .ghost()
                    .on_dark(cx)
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| this.enter_editor(cx)))
            });
            toolbar = toolbar.child(
                Button::new("fullscreen")
                    .icon(IconName::Fullscreen)
                    .tooltip("Fullscreen (F11)")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.on_toggle_fullscreen(&ToggleFullscreen, window, cx);
                    })),
            );
            let focus = self.focus.clone();
            let view = cx.entity();
            let menu_path = path.clone();
            if let Some(button) = self.update_button(cx) {
                toolbar = toolbar.child(button);
            }
            toolbar = toolbar.child(
                Button::new("viewer-settings")
                    .icon(IconName::Settings)
                    .tooltip("Settings")
                    .ghost()
                    .on_dark(cx)
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            );
            toolbar = toolbar.child(
                Button::new("viewer-more")
                    .icon(IconName::Ellipsis)
                    .tooltip("More")
                    .ghost()
                    .on_dark(cx)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                        let mut menu = menu.action_context(focus.clone());
                        if let Some(path) = &menu_path {
                            let paths = std::slice::from_ref(path);
                            menu = convert_submenu(menu, &view, paths, window, cx);
                            menu = menu.item(strip_item(&view, window, paths));
                            if !is_video(path) {
                                menu = menu.item(wallpaper_item(&view, window, path));
                            }
                            menu = menu.separator();
                            menu = path_items(menu, path).separator();
                        }
                        menu.menu("Refresh", Box::new(Refresh))
                            .separator()
                            .menu("Move to Recycle Bin…", Box::new(MoveToRecycleBin))
                    }),
            );
            root = root.child(revealed_row(chrome_open, ROW_HEIGHT, true, toolbar));
        }

        let area_size = size(
            px((f32::from(viewport.width) - info_width).max(1.0)),
            px((f32::from(viewport.height) - chrome_height).max(1.0)),
        );
        self.viewer_area = area_size;
        if is_video_path {
            self.sync_video_sliders(window, cx);
        }
        let percent = (self.effective_zoom() * 100.0).clamp(1.0, MAX_ZOOM * 100.0);
        if (self.zoom_slider.read(cx).value().start() - percent).abs() > 0.5 {
            self.zoom_slider
                .update(cx, |slider, cx| slider.set_value(percent, window, cx));
        }
        // Thumb position on the logarithmic slider (1% … MAX_ZOOM).
        let thumb_at = (percent.ln() / (MAX_ZOOM * 100.0).ln()).clamp(0.0, 1.0);
        // Never overwrite the box while the user is typing in it.
        let label = format!("{}%", percent.round() as u32);
        let input = self.zoom_input.read(cx);
        if !input.focus_handle(cx).is_focused(window) && input.value() != label.as_str() {
            self.zoom_input
                .update(cx, |input, cx| input.set_value(label, window, cx));
        }
        let enlarge = self.viewing_video();
        let fit = image_bounds(
            self.viewer_dimensions,
            area_size,
            self.zoom,
            &mut self.pan,
            enlarge,
        );
        let mut area = div().flex_1().relative().overflow_hidden();

        if let Some(path) = path {
            if is_video(&path) {
                let sliding = [
                    &self.chrome_reveal,
                    &self.info_reveal,
                    &self.tracks_reveal,
                    &self.trim_reveal,
                ]
                .iter()
                .any(|reveal| reveal.moving(cx));
                area = area
                    .child(self.render_video_surface(&path, fit, area_size, sliding, window, cx));
            } else {
                self.release_video();
                let picture = if is_frame_source(&path) {
                    self.ensure_animation(&path, cx);
                    match &self.animation {
                        Some(Ok(frames)) => {
                            img(frames.images[self.frame.min(frames.images.len() - 1)].clone())
                                .size_full()
                                .into_any_element()
                        }
                        Some(Err(_)) => "Cannot display this file".into_any_element(),
                        None => div().into_any_element(), // decoding; usually well under a second
                    }
                } else {
                    self.release_animation();
                    img(path)
                        .size_full()
                        .with_fallback(|| "Cannot display this file".into_any_element())
                        .into_any_element()
                };
                area = area.child(
                    image_cache(self.viewer_cache.clone()).size_full().child(
                        div()
                            .absolute()
                            .left(fit.origin.x)
                            .top(fit.origin.y)
                            .w(fit.size.width)
                            .h(fit.size.height)
                            .child(picture),
                    ),
                );
            }
        } else {
            area = area.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xa1a1aa))
                    .child("No photo selected"),
            );
        }

        // Wheel anchor: cursor offset from the area centre (the area sits below the toolbar,
        // left of the info panel).
        let area_top = heights.top;
        let half_width = f32::from(area_size.width) / 2.0;
        let half_height = f32::from(area_size.height) / 2.0;
        let anchor_at = move |position: Point<Pixels>| {
            point(
                position.x - px(half_width),
                position.y - px(area_top + half_height),
            )
        };
        // The picture in window coordinates: a click on it plays or pauses, one beside it works
        // the controls.
        let clip = Bounds {
            origin: point(fit.origin.x, fit.origin.y + px(area_top)),
            size: fit.size,
        };
        area = area.child(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(0.0))
                .size_full()
                .occlude()
                .on_scroll(
                    cx.listener(move |this, event: &gpui_kit::ScrollEvent, _, cx| {
                        this.chrome_activity(cx);
                        let delta = f32::from(event.delta.pixel_delta(px(16.0)).y);
                        let anchor = anchor_at(event.position);
                        // One wheel notch (16 px) is a 1.1× step; smaller trackpad deltas zoom
                        // proportionally less.
                        let factor = 1.1_f32.powf((delta.abs() / 16.0).min(1.0));
                        if delta > 0.0 {
                            this.zoom_in(factor, anchor, cx);
                        } else if delta < 0.0 {
                            this.zoom_out(factor, anchor, cx);
                        }
                    }),
                )
                .on_pinch(
                    cx.listener(move |this, event: &gpui_kit::PinchEvent, _, cx| {
                        this.chrome_activity(cx);
                        let anchor = anchor_at(event.position);
                        // `delta` is relative to the previous event; start and end events carry 0.
                        let factor = 1.0 + event.delta;
                        if factor > 1.0 {
                            this.zoom_in(factor, anchor, cx);
                        } else if factor > 0.0 && factor < 1.0 {
                            this.zoom_out(1.0 / factor, anchor, cx);
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                        // Leaves the % box (its Blur applies or reverts the typed text).
                        window.focus(&this.focus, cx);
                        let eligible = this.chrome_can_hide();
                        let revealed = eligible && !this.chrome_shown;
                        this.chrome_activity(cx);
                        if event.click_count >= 2 {
                            // The second press of the double-click that opened this file from the
                            // gallery must leave it at Fit.
                            if !this.viewer_press {
                                return;
                            }
                            this.chrome_click_at = None;
                            this.chrome_click_revealed = false;
                            this.clip_click = false;
                            if let Some(was) = this.clip_was_playing.take() {
                                this.set_video_playing(was, cx);
                            }
                            this.zoom = match this.zoom {
                                Some(_) => None,
                                None if this.effective_zoom() < 1.0 => Some(1.0),
                                None => Some((2.0 * this.effective_zoom()).min(MAX_ZOOM)),
                            };
                            if this.zoom.is_none() {
                                this.pan = point(px(0.0), px(0.0));
                            }
                            this.drag_from = None;
                            cx.notify();
                        } else {
                            this.viewer_press = true;
                            this.clip_was_playing = None;
                            this.clip_click = this.video_ready() && clip.contains(&event.position);
                            if eligible || this.clip_click {
                                this.chrome_click_at = Some(event.position);
                                this.chrome_click_revealed = revealed;
                            }
                            if this.zoom.is_some() {
                                this.drag_from = Some(event.position);
                                cx.notify();
                            }
                        }
                    }),
                )
                .on_mouse_move(
                    cx.listener(|this, event: &gpui_kit::MouseMoveEvent, _, cx| {
                        this.chrome_activity(cx);
                        if let Some(start) = this.chrome_click_at
                            && !within_click_slop(start, event.position)
                        {
                            this.chrome_click_at = None;
                            this.chrome_click_revealed = false;
                            this.clip_click = false;
                        }
                        if event.pressed_button == Some(MouseButton::Left)
                            && let Some(from) = this.drag_from
                        {
                            this.pan.x += event.position.x - from.x;
                            this.pan.y += event.position.y - from.y;
                            this.drag_from = Some(event.position);
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, event: &gpui_kit::MouseUpEvent, _, cx| {
                        this.drag_from = None;
                        if let Some(start) = this.chrome_click_at.take() {
                            let revealed = std::mem::take(&mut this.chrome_click_revealed);
                            let on_clip = std::mem::take(&mut this.clip_click);
                            if on_clip && within_click_slop(start, event.position) {
                                this.clip_was_playing = Some(this.video_playing());
                                this.toggle_video_playback(cx);
                            } else if !revealed
                                && within_click_slop(start, event.position)
                                && this.chrome_shown
                                && this.chrome_can_hide()
                            {
                                let generation = this.chrome_activity_gen;
                                this.chrome_click_hide = Some(cx.spawn(async move |this, cx| {
                                    cx.background_executor().timer(CLICK_HIDE_DELAY).await;
                                    this.update(cx, |this, cx| {
                                        if this.chrome_activity_gen == generation
                                            && this.chrome_shown
                                            && this.chrome_can_hide()
                                        {
                                            this.chrome_shown = false;
                                            cx.notify();
                                        }
                                    })
                                    .ok();
                                }));
                            }
                        }
                        cx.notify();
                    }),
                ),
        );
        let mut content = div().flex_1().flex().min_h_0().child(area);
        if info_open > 0.0 {
            content = content.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .w(px(INFO_PANEL_WIDTH * info_open))
                    .overflow_hidden()
                    .child(
                        self.render_info_panel()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0(),
                    ),
            );
        }
        root = root.child(content);
        if heights.tracks > 0.0 {
            root = root.child(revealed_row(
                chrome_open * tracks_open,
                ROW_HEIGHT,
                false,
                self.render_tracks_row(cx),
            ));
        }
        if heights.trim > 0.0 {
            let row = if self.trim.is_some() {
                self.render_trim_row(cx)
            } else {
                div()
                    .h(px(ROW_HEIGHT))
                    .bg(rgba(BAR_TINT))
                    .border_t(px(1.0))
                    .border_color(rgb(0x27272a))
            };
            root = root.child(revealed_row(
                chrome_open * trim_open,
                ROW_HEIGHT,
                false,
                row,
            ));
        }
        if heights.seek > 0.0 {
            root = root.child(revealed_row(
                chrome_open,
                SEEK_ROW_HEIGHT,
                false,
                self.render_seek_row(cx),
            ));
        }

        if heights.strip > 0.0 {
            let mut strip = div()
                .h(px(44.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(14.0))
                .bg(rgba(BAR_TINT))
                .border_t(px(1.0))
                .border_color(rgb(0x27272a));
            for rating in 1..=5 {
                strip = strip.child(
                    Button::new(format!("star-{rating}"))
                        .icon(IconName::Star)
                        .tooltip(format!("Rate {rating}"))
                        .ghost()
                        .on_dark(cx)
                        .selected(rating <= mark.stars)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_stars(rating, cx);
                        })),
                );
            }
            strip = strip.child(
                Button::new("pick")
                    .icon(IconName::Check)
                    .label("Pick")
                    .ghost()
                    .on_dark(cx)
                    .selected(mark.flag == Flag::Pick)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_flag(Flag::Pick, window, cx);
                    })),
            );
            strip = strip.child(
                Button::new("reject")
                    .icon(IconName::X)
                    .label("Reject")
                    .ghost()
                    .on_dark(cx)
                    .selected(mark.flag == Flag::Reject)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_flag(Flag::Reject, window, cx);
                    })),
            );
            strip = strip.child(div().flex_1());
            let n = self.frame_count();
            if is_video_path {
                strip = self.video_controls(strip, cx);
            } else if n > 1 {
                strip = strip
                    .child(
                        Button::new("frame-prev")
                            .icon(IconName::StepBack)
                            .tooltip("Previous frame (,)")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| this.step_frame(false, cx))),
                    )
                    .child(
                        Button::new("play-pause")
                            .icon(if self.playing {
                                IconName::Pause
                            } else {
                                IconName::Play
                            })
                            .tooltip(if self.playing {
                                "Pause (Space)"
                            } else {
                                "Play (Space)"
                            })
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_playback(cx))),
                    )
                    .child(
                        Button::new("frame-next")
                            .icon(IconName::StepForward)
                            .tooltip("Next frame (.)")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| this.step_frame(true, cx))),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .text_color(rgb(0xa1a1aa))
                            .text_size(px(12.0))
                            .child(format!("{} / {n}", self.frame + 1)),
                    );
            }
            let view = cx.entity();
            let current = percent.round() as u32;
            strip = strip
                .child(
                    Button::new("zoom-fit")
                        .icon(IconName::Maximize)
                        .tooltip("Fit (0)")
                        .ghost()
                        .on_dark(cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset_view();
                            cx.notify();
                        })),
                )
                .child(
                    Input::new(&self.zoom_input)
                        .w(px(92.0))
                        .text_color(rgb(0xe4e4e7))
                        .text_size(px(13.0))
                        .suffix(
                            Button::new("zoom-presets")
                                .icon(IconName::ChevronDown)
                                .ghost()
                                .on_dark(cx)
                                .dropdown_menu_with_anchor(
                                    Anchor::BottomLeft,
                                    move |mut menu, window, _| {
                                        for preset in ZOOM_PRESETS {
                                            menu = menu.item(
                                                app_item(
                                                    format!("{preset}%"),
                                                    &view,
                                                    window,
                                                    move |this, window, cx| {
                                                        this.set_zoom(preset as f32 / 100.0, cx);
                                                        window.focus(&this.focus, cx);
                                                    },
                                                )
                                                .checked(current == preset),
                                            );
                                        }
                                        menu
                                    },
                                ),
                        ),
                );
            // Zoom buttons and slider would only distract from a playing clip.
            if !(is_video_path && self.video_playing()) {
                strip = strip
                    .child(
                        Button::new("zoom-out")
                            .icon(IconName::ZoomOut)
                            .tooltip("Zoom out (-)")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom_out(1.25, point(px(0.0), px(0.0)), cx)
                            })),
                    )
                    .child(slider_track(&self.zoom_slider, thumb_at).w(px(80.0)))
                    .child(
                        Button::new("zoom-in")
                            .icon(IconName::ZoomIn)
                            .tooltip("Zoom in (+)")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom_in(1.25, point(px(0.0), px(0.0)), cx)
                            })),
                    );
            }
            root = root.child(revealed_row(chrome_open, ROW_HEIGHT, false, strip));
        }

        root
    }

    fn render_info_panel(&self) -> Div {
        let mut panel = div()
            .w(px(300.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(14.0))
            .bg(rgba(BAR_TINT))
            .border_l(px(1.0))
            .border_color(rgb(0x27272a))
            .child(
                div()
                    .text_color(rgb(0xfafafa))
                    .text_size(px(16.0))
                    .child("Info"),
            );
        match &self.info {
            Some((_, Ok(info))) => {
                for (label, value) in &info.rows {
                    panel = panel.child(
                        div()
                            .flex()
                            .justify_between()
                            .gap(px(12.0))
                            .text_size(px(12.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(0xa1a1aa))
                                    .child(*label),
                            )
                            .child(
                                div()
                                    .text_color(rgb(0xe4e4e7))
                                    .truncate()
                                    .child(value.clone()),
                            ),
                    );
                }
                let max = info.histogram.iter().copied().max().unwrap_or(0);
                let bars = info.histogram.into_iter().map(|count| {
                    let fraction = if max == 0 {
                        0.0
                    } else {
                        count as f32 / max as f32
                    };
                    div().flex_1().h(relative(fraction)).bg(rgb(0x60a5fa))
                });
                panel = panel.child(
                    div()
                        .mt(px(8.0))
                        .text_color(rgb(0xa1a1aa))
                        .text_size(px(12.0))
                        .child("Histogram"),
                );
                panel = panel.child(
                    div()
                        .h(px(120.0))
                        .flex()
                        .items_end()
                        .gap(px(1.0))
                        .children(bars),
                );
            }
            Some((_, Err(error))) => {
                panel = panel.child(
                    div()
                        .text_color(rgb(0xf87171))
                        .text_size(px(12.0))
                        .child(error.clone()),
                );
            }
            None => {
                panel = panel.child(
                    div()
                        .text_color(rgb(0xa1a1aa))
                        .text_size(px(12.0))
                        .child("Loading…"),
                );
            }
        }
        panel
    }

    fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        self.show_info = !self.show_info;
        if self.show_info {
            self.load_info(cx);
        }
        cx.notify();
    }

    pub(super) fn on_next(&mut self, _: &Next, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow(true, window, cx);
    }

    pub(super) fn on_prev(&mut self, _: &Prev, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow(false, window, cx);
    }

    pub(super) fn on_next_file(
        &mut self,
        _: &NextFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(true, window, cx);
    }

    pub(super) fn on_prev_file(
        &mut self,
        _: &PrevFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(false, window, cx);
    }

    /// `←`/`→` seek a video that plays; on anything else they change the file.
    fn arrow(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let seekable = self.viewing_video()
            && self
                .video
                .as_ref()
                .is_some_and(|video| video.status.error.is_none());
        if seekable {
            self.seek_by(forward, cx);
        } else {
            self.navigate(forward, window, cx);
        }
    }

    pub(super) fn on_edit(&mut self, _: &Edit, _: &mut Window, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        self.enter_editor(cx);
    }

    fn navigate(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        if let Some(index) = neighbor(&self.visible, self.current, next) {
            self.set_current(index, window, cx);
        }
    }

    pub(super) fn on_back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor_is_saving() {
            if self.trim.is_some() {
                self.trim = None;
                self.chrome_activity(cx);
                cx.notify();
                return;
            }
            return;
        }
        if matches!(&self.screen, Screen::Editor(_)) {
            self.cancel_editor(cx);
            return;
        }
        if self.fullscreen {
            self.fullscreen = false;
            window.toggle_fullscreen();
            self.reset_chrome();
        } else {
            self.show_gallery(window, cx);
        }
        cx.notify();
    }

    pub(super) fn show_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = Screen::Gallery;
        self.reset_chrome();
        self.reset_view();
        self.release_animation();
        self.release_video();
        if self.source.is_some() {
            self.title = format!("Pixora — {}", self.source_title());
        }
        window.focus(&self.focus, cx);
    }

    pub(super) fn on_toggle_fullscreen(
        &mut self,
        _: &ToggleFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fullscreen = !self.fullscreen;
        window.toggle_fullscreen();
        self.reset_chrome();
        cx.notify();
    }

    pub(super) fn on_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_in(1.25, point(px(0.0), px(0.0)), cx);
    }

    pub(super) fn on_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_out(1.25, point(px(0.0), px(0.0)), cx);
    }

    pub(super) fn on_zoom_fit(&mut self, _: &ZoomFit, _: &mut Window, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        self.reset_view();
        cx.notify();
    }

    pub(super) fn on_toggle_info(
        &mut self,
        _: &ToggleInfo,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_info(cx);
    }

    /// Frees the decoded frames, stops playback and cancels any decode in flight.
    pub(super) fn release_animation(&mut self) {
        self.animation_task = None;
        self.animation_path = None;
        self.pause();
        self.frame = 0;
        if let Some(Ok(old)) = self.animation.take() {
            for image in old.images {
                self.queue_drop_image(image);
            }
        }
    }

    fn frame_count(&self) -> usize {
        match &self.animation {
            Some(Ok(frames)) => frames.images.len(),
            _ => 0,
        }
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        if self.frame_count() < 2 {
            return;
        }
        self.playing = true;
        self.playback_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(delay)) = this.update(cx, |this, _| match &this.animation {
                    Some(Ok(frames)) => frames.delays.get(this.frame).copied(),
                    _ => None,
                }) else {
                    break;
                };
                cx.background_executor().timer(delay).await;
                let advanced = this.update(cx, |this, cx| {
                    let n = this.frame_count();
                    if n > 1 {
                        this.frame = (this.frame + 1) % n;
                        cx.notify();
                    }
                });
                if advanced.is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn pause(&mut self) {
        self.playing = false;
        self.playback_task = None;
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if self.playing {
            self.pause();
        } else {
            self.play(cx);
        }
        cx.notify();
    }

    fn step_frame(&mut self, forward: bool, cx: &mut Context<Self>) {
        let n = self.frame_count();
        if n < 2 {
            return;
        }
        self.pause();
        self.frame = if forward {
            (self.frame + 1) % n
        } else {
            (self.frame + n - 1) % n
        };
        cx.notify();
    }

    pub(super) fn on_toggle_playback(
        &mut self,
        _: &TogglePlayback,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chrome_activity(cx);
        if self.video.is_some() {
            self.toggle_video_playback(cx);
        } else {
            self.toggle_playback(cx);
        }
    }

    pub(super) fn on_next_frame(&mut self, _: &NextFrame, _: &mut Window, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        if self.video.is_some() {
            self.step_video(true, cx);
        } else {
            self.step_frame(true, cx);
        }
    }

    pub(super) fn on_prev_frame(&mut self, _: &PrevFrame, _: &mut Window, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        if self.video.is_some() {
            self.step_video(false, cx);
        } else {
            self.step_frame(false, cx);
        }
    }

    /// Starts decoding `path` once; replacing the task cancels a stale decode.
    fn ensure_animation(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.animation_path.as_deref() == Some(path) {
            return;
        }
        self.release_animation();
        self.release_video();
        self.animation_path = Some(path.to_path_buf());
        let task_path = path.to_path_buf();
        self.animation_task = Some(cx.spawn(async move |this, cx| {
            let decode_path = task_path.clone();
            let result = cx
                .background_spawn(async move { decode_frames(&decode_path) })
                .await
                .map_err(|error| error.to_string());
            this.update(cx, |this, cx| {
                if this.animation_path.as_deref() == Some(task_path.as_path()) {
                    this.frame = 0;
                    let animated = matches!(&result, Ok(frames) if frames.images.len() > 1);
                    if let Ok(frames) = &result
                        && let Some(first) = frames.images.first()
                    {
                        let size = first.size(0);
                        this.viewer_dimensions = Some((size.width.0 as u32, size.height.0 as u32));
                    }
                    this.animation = Some(result);
                    if animated && !cx.reduce_motion() {
                        this.play(cx);
                    }
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Current scale, resolving "fit" against the last rendered viewer area.
    pub(super) fn effective_zoom(&self) -> f32 {
        self.zoom.unwrap_or_else(|| {
            fit_scale(
                self.viewer_dimensions,
                self.viewer_area,
                self.viewing_video(),
            )
        })
    }

    /// Slider, preset and typed values: keeps the photo point at the view centre fixed. This is the
    /// only path below the fit scale (`zoom_to` clamps to MIN_ZOOM..=MAX_ZOOM).
    pub(super) fn set_zoom(&mut self, scale: f32, cx: &mut Context<Self>) {
        self.zoom_to(scale, point(px(0.0), px(0.0)), cx);
    }

    /// Applies a typed zoom ("150", "150%", " 37.5 % "); anything unparsable is ignored and the
    /// box re-syncs to the real zoom on the next render.
    pub(super) fn apply_zoom_text(&mut self, text: &str, cx: &mut Context<Self>) {
        match parse_percent(text) {
            Some(percent) => self.set_zoom(percent / 100.0, cx),
            None => cx.notify(),
        }
    }

    fn zoom_in(&mut self, factor: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        self.zoom_to(self.effective_zoom() * factor, anchor, cx);
    }

    fn zoom_out(&mut self, factor: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        let fit = fit_scale(
            self.viewer_dimensions,
            self.viewer_area,
            self.viewing_video(),
        );
        match zoom_out_step(self.effective_zoom(), fit, factor) {
            Some(next) if next > fit => self.zoom_to(next, anchor, cx),
            Some(_) => {
                // Reached fit: back to fit mode with the photo centred.
                self.chrome_activity(cx);
                self.reset_view();
                cx.notify();
            }
            None => {}
        }
    }

    /// Sets an absolute scale, keeping the photo point under `anchor` (offset from the area
    /// centre) fixed. `image_bounds` re-clamps the pan on the next render.
    fn zoom_to(&mut self, scale: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        let next = scale.clamp(MIN_ZOOM, MAX_ZOOM);
        let ratio = next / self.effective_zoom();
        self.pan = point(
            px(anchored_pan(
                f32::from(self.pan.x),
                f32::from(anchor.x),
                ratio,
            )),
            px(anchored_pan(
                f32::from(self.pan.y),
                f32::from(anchor.y),
                ratio,
            )),
        );
        self.zoom = Some(next);
        cx.notify();
    }

    pub(super) fn on_pick(&mut self, _: &Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.set_flag(Flag::Pick, true, Some(window), cx);
    }

    pub(super) fn on_reject(&mut self, _: &Reject, window: &mut Window, cx: &mut Context<Self>) {
        self.set_flag(Flag::Reject, true, Some(window), cx);
    }

    pub(super) fn on_unflag(&mut self, _: &Unflag, _: &mut Window, cx: &mut Context<Self>) {
        self.set_flag(Flag::None, false, None, cx);
    }

    pub(super) fn on_rate0(&mut self, _: &Rate0, _: &mut Window, cx: &mut Context<Self>) {
        self.set_stars(0, cx);
    }

    pub(super) fn on_rate1(&mut self, _: &Rate1, _: &mut Window, cx: &mut Context<Self>) {
        self.set_stars(1, cx);
    }

    pub(super) fn on_rate2(&mut self, _: &Rate2, _: &mut Window, cx: &mut Context<Self>) {
        self.set_stars(2, cx);
    }

    pub(super) fn on_rate3(&mut self, _: &Rate3, _: &mut Window, cx: &mut Context<Self>) {
        self.set_stars(3, cx);
    }

    pub(super) fn on_rate4(&mut self, _: &Rate4, _: &mut Window, cx: &mut Context<Self>) {
        self.set_stars(4, cx);
    }

    pub(super) fn on_rate5(&mut self, _: &Rate5, _: &mut Window, cx: &mut Context<Self>) {
        self.set_stars(5, cx);
    }

    fn set_stars(&mut self, stars: u8, cx: &mut Context<Self>) {
        self.chrome_activity(cx);
        if matches!(self.screen, Screen::Gallery) {
            self.mark_selection(|m| m.stars = stars.min(5), cx);
            return;
        }
        let Some(path) = self.current_path() else {
            return;
        };
        self.update_mark(&path, |m| m.stars = stars.min(5), cx);
    }

    fn set_flag(
        &mut self,
        flag: Flag,
        advance: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.chrome_activity(cx);
        if matches!(self.screen, Screen::Gallery) {
            self.mark_selection(|m| m.flag = flag, cx);
            return;
        }
        let Some(path) = self.current_path() else {
            return;
        };
        self.update_mark(&path, |m| m.flag = flag, cx);
        if advance
            && flag != Flag::None
            && let Some(window) = window
        {
            self.navigate(true, window, cx);
        }
    }

    fn toggle_flag(&mut self, flag: Flag, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .current_path()
            .map(|path| self.marks.get(&path).flag)
            .unwrap_or(Flag::None);
        let next = if current == flag { Flag::None } else { flag };
        self.set_flag(next, next != Flag::None, Some(window), cx);
    }
}

/// The stock slider has a fixed 16 px thumb in the accent colour; draw our own track and thumb and
/// keep the stock slider on top, invisible, for input. `thumb_at` is the position in 0..=1.
pub(super) fn slider_track(slider: &Entity<SliderState>, thumb_at: f32) -> Div {
    slider_span(slider, 0.0, thumb_at, &[thumb_at])
}

/// The same look for a two-thumb range slider, with the selected span filled.
pub(super) fn range_track(slider: &Entity<SliderState>, from: f32, to: f32) -> Div {
    slider_span(slider, from, to, &[from, to])
}

fn slider_span(slider: &Entity<SliderState>, fill_from: f32, fill_to: f32, thumbs: &[f32]) -> Div {
    let mut track = div()
        .relative()
        .h(px(24.0))
        .flex_none()
        .child(
            div()
                .absolute()
                .top(px(10.5))
                .left(px(0.0))
                .right(px(0.0))
                .h(px(3.0))
                .rounded_full()
                .bg(rgb(0x3f3f46)),
        )
        .child(
            div()
                .absolute()
                .top(px(10.5))
                .left(relative(fill_from))
                .w(relative(fill_to - fill_from))
                .h(px(3.0))
                .rounded_full()
                .bg(rgb(0xe4e4e7)),
        );
    for at in thumbs {
        track = track.child(
            div()
                .absolute()
                .top(px(6.0))
                .left(relative(*at))
                .ml(px(-6.0))
                .size(px(12.0))
                .p(px(2.0))
                .rounded_full()
                .bg(rgb(0xffffff))
                .child(div().size_full().rounded_full().bg(rgb(0x71717a))),
        );
    }
    track.child(
        Slider::new(slider)
            .horizontal()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .opacity(0.0),
    )
}

/// Next/previous entry in `visible` order; falls back to file order when `current` is filtered out.
fn neighbor(visible: &[usize], current: usize, next: bool) -> Option<usize> {
    match visible.iter().position(|&i| i == current) {
        Some(pos) if next => visible.get(pos + 1).copied(),
        Some(pos) => pos.checked_sub(1).map(|p| visible[p]),
        None if next => visible.iter().copied().find(|&i| i > current),
        None => visible.iter().rev().copied().find(|&i| i < current),
    }
}

/// Zoom limits as absolute scales: 1% … 800%.
pub(super) const MIN_ZOOM: f32 = 0.01;
pub(super) const MAX_ZOOM: f32 = 8.0;

/// Presets of the % dropdown, high to low.
const ZOOM_PRESETS: [u32; 12] = [800, 700, 600, 500, 400, 300, 200, 100, 75, 50, 25, 10];

/// Scale that fits the media in `area`. Photos are never upscaled; `enlarge` (video) fills the
/// area, up to MAX_ZOOM.
fn fit_scale(dimensions: Option<(u32, u32)>, area: Size<Pixels>, enlarge: bool) -> f32 {
    match dimensions {
        Some((w, h)) if w > 0 && h > 0 => (f32::from(area.width) / w as f32)
            .min(f32::from(area.height) / h as f32)
            .min(if enlarge { MAX_ZOOM } else { 1.0 }),
        _ => 1.0,
    }
}

/// One zoom-out step (wheel, `-` button/key): never below fit. Scales already at or under fit
/// (reachable only via slider, preset or typed value) stay put.
fn zoom_out_step(current: f32, fit: f32, factor: f32) -> Option<f32> {
    (current > fit).then(|| (current / factor).max(fit))
}

/// Pan (one axis, offset of the photo centre from the area centre) that keeps the photo point
/// under `anchor` (cursor offset from the area centre) fixed when the scale changes by `ratio`.
fn anchored_pan(pan: f32, anchor: f32, ratio: f32) -> f32 {
    anchor - (anchor - pan) * ratio
}

fn parse_percent(text: &str) -> Option<f32> {
    text.trim()
        .trim_end_matches('%')
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|p| p.is_finite() && *p > 0.0)
}

/// Photo rectangle inside the viewer area. Clamps `pan` so a zoomed photo slides up to its edges
/// but never past them, and an axis that fits inside the area stays centred (like Windows Photos).
fn image_bounds(
    dimensions: Option<(u32, u32)>,
    area: Size<Pixels>,
    zoom: Option<f32>,
    pan: &mut gpui_kit::Point<Pixels>,
    enlarge: bool,
) -> Bounds<Pixels> {
    let area_width = f32::from(area.width);
    let area_height = f32::from(area.height);
    let (width, height) = if let Some((image_width, image_height)) = dimensions {
        let scale = zoom.unwrap_or_else(|| fit_scale(dimensions, area, enlarge));
        (image_width as f32 * scale, image_height as f32 * scale)
    } else {
        let scale = zoom.unwrap_or(1.0);
        (area_width * scale, area_height * scale)
    };
    let limit_x = ((width - area_width) / 2.0).max(0.0);
    let limit_y = ((height - area_height) / 2.0).max(0.0);
    pan.x = px(f32::from(pan.x).clamp(-limit_x, limit_x));
    pan.y = px(f32::from(pan.y).clamp(-limit_y, limit_y));
    Bounds {
        origin: point(
            px((area_width - width) / 2.0 + f32::from(pan.x)),
            px((area_height - height) / 2.0 + f32::from(pan.y)),
        ),
        size: size(px(width), px(height)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_enlarges_only_when_asked() {
        let area = size(px(1280.0), px(720.0));
        assert_eq!(fit_scale(Some((640, 360)), area, false), 1.0);
        assert_eq!(fit_scale(Some((640, 360)), area, true), 2.0);
        let huge = size(px(4000.0), px(2000.0));
        assert_eq!(fit_scale(Some((100, 50)), huge, true), MAX_ZOOM);
    }

    #[test]
    fn chrome_heights_follow_openness() {
        assert_eq!(
            chrome_heights(1.0, 1.0, 0.0, true, false),
            ChromeHeights {
                top: ROW_HEIGHT,
                strip: ROW_HEIGHT,
                seek: SEEK_ROW_HEIGHT,
                tracks: ROW_HEIGHT,
                trim: 0.0,
            }
        );
        assert_eq!(chrome_heights(0.0, 1.0, 1.0, true, false).total(), 0.0);
        assert_eq!(
            chrome_heights(0.5, 1.0, 1.0, true, false).total(),
            (ROW_HEIGHT * 4.0 + SEEK_ROW_HEIGHT) * 0.5
        );
        assert_eq!(
            chrome_heights(1.0, 1.0, 1.0, false, false).total(),
            ROW_HEIGHT * 2.0
        );
        assert_eq!(chrome_heights(1.0, 1.0, 1.0, true, true).total(), 0.0);
    }

    #[test]
    fn within_click_slop_accepts_small_jitter() {
        let start = point(px(10.0), px(10.0));
        assert!(within_click_slop(start, point(px(14.0), px(6.0))));
        assert!(!within_click_slop(start, point(px(14.1), px(10.0))));
        assert!(!within_click_slop(start, point(px(10.0), px(5.9))));
    }

    #[test]
    fn zoom_out_stops_at_fit() {
        assert_eq!(zoom_out_step(2.0, 0.5, 1.25), Some(1.6));
        assert_eq!(zoom_out_step(0.55, 0.5, 1.25), Some(0.5));
        assert_eq!(zoom_out_step(0.5, 0.5, 1.1), None);
        assert_eq!(zoom_out_step(0.05, 0.5, 1.1), None);
    }

    #[test]
    fn anchored_pan_keeps_cursor_point_fixed() {
        assert_eq!(anchored_pan(0.0, 100.0, 2.0), -100.0);
        assert_eq!(anchored_pan(30.0, 0.0, 2.0), 60.0);
    }

    #[test]
    fn parse_percent_accepts_plain_and_suffixed() {
        assert_eq!(parse_percent("150"), Some(150.0));
        assert_eq!(parse_percent(" 37.5 % "), Some(37.5));
        for bad in ["abc", "0", "-5", "inf"] {
            assert_eq!(parse_percent(bad), None, "{bad}");
        }
    }

    #[test]
    fn neighbor_follows_visible_order() {
        assert_eq!(neighbor(&[5, 2, 9], 2, true), Some(9));
        assert_eq!(neighbor(&[5, 2, 9], 2, false), Some(5));
        assert_eq!(neighbor(&[5, 2, 9], 9, true), None);
        assert_eq!(neighbor(&[1, 4], 3, true), Some(4));
    }

    #[test]
    fn fit_does_not_upscale_small_images() {
        let bounds = image_bounds(
            Some((100, 50)),
            size(px(1000.0), px(800.0)),
            None,
            &mut point(px(0.0), px(0.0)),
            false,
        );
        assert_eq!(f32::from(bounds.size.width), 100.0);
        assert_eq!(f32::from(bounds.size.height), 50.0);
        assert_eq!(f32::from(bounds.origin.x), 450.0);
        assert_eq!(f32::from(bounds.origin.y), 375.0);
    }

    #[test]
    fn pan_stops_at_photo_edges_and_keeps_small_axis_centred() {
        // 1000x500 photo zoomed 2x -> 2000x1000 inside a 1000x800 area
        let mut pan = point(px(900.0), px(-500.0));
        let bounds = image_bounds(
            Some((1000, 500)),
            size(px(1000.0), px(800.0)),
            Some(2.0),
            &mut pan,
            false,
        );
        assert_eq!((f32::from(pan.x), f32::from(pan.y)), (500.0, -100.0));
        assert_eq!(f32::from(bounds.origin.x), 0.0);
        assert_eq!(f32::from(bounds.origin.y + bounds.size.height), 800.0);

        // 1.2x zoom: 1200x600, height fits so vertical pan snaps back to centre
        let mut pan = point(px(0.0), px(150.0));
        let bounds = image_bounds(
            Some((1000, 500)),
            size(px(1000.0), px(800.0)),
            Some(1.2),
            &mut pan,
            false,
        );
        assert_eq!(f32::from(pan.y), 0.0);
        assert_eq!(f32::from(bounds.origin.y), 100.0);
    }

    #[test]
    fn image_bounds_uses_absolute_scale() {
        let bounds = image_bounds(
            Some((4000, 2000)),
            size(px(1000.0), px(800.0)),
            None,
            &mut point(px(0.0), px(0.0)),
            false,
        );
        assert_eq!(
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            (1000.0, 500.0)
        );
        let bounds = image_bounds(
            Some((4000, 2000)),
            size(px(1000.0), px(800.0)),
            Some(1.0),
            &mut point(px(0.0), px(0.0)),
            false,
        );
        assert_eq!(
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            (4000.0, 2000.0)
        );
        let bounds = image_bounds(
            Some((4000, 2000)),
            size(px(1000.0), px(800.0)),
            Some(0.1),
            &mut point(px(0.0), px(0.0)),
            false,
        );
        assert_eq!(
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            (400.0, 200.0)
        );
        assert_eq!(
            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
            (300.0, 300.0)
        );
    }
}
