use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{WindowExt, notification::Notification};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, PromptLevel, Render, RenderImage, RetainAllImageCache,
    SharedString, Styled, Task, Window, div, point, px, rgb,
};

use crate::conversion::{Target, convert};
use crate::editor::EditSession;
use crate::gallery::ThumbSize;
use crate::info::{PhotoInfo, read_info};
use crate::marks::{Flag, Mark, Marks, store_path};
use crate::scan::{SortKey, is_image, recycle_file, scan_folder, sort_images};
use crate::thumbs::{Frames, decode_thumbnail, read_dimensions};
use crate::{MoveToRecycleBin, Refresh};

struct ConvertToast;

/// Dark tints over the Acrylic-blurred window: low enough that what is behind shows through,
/// high enough that text and photos stay readable.
pub(super) const SURFACE_TINT: u32 = 0x09090b59;
pub(super) const BAR_TINT: u32 = 0x18181b80;

pub(super) trait DarkButtonExt: Sized {
    fn on_dark(self, cx: &App) -> Self;
}

impl DarkButtonExt for Button {
    fn on_dark(self, cx: &App) -> Self {
        self.custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(0xe4e4e7).into())
                .hover(rgb(0x3f3f46).into())
                .active(rgb(0x52525b).into()),
        )
    }
}

pub enum Screen {
    Gallery,
    Viewer,
    Editor(EditSession),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Picked,
    Rejected,
    Unflagged,
}

#[derive(Clone)]
pub enum ThumbState {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

pub struct PixoraApp {
    pub(super) folder: Option<PathBuf>,
    pub(super) subdirs: Vec<PathBuf>,
    pub(super) images: Vec<PathBuf>,
    pub(super) visible: Vec<usize>,
    pub(super) filter: Filter,
    pub(super) sort_key: SortKey,
    pub(super) sort_descending: bool,
    pub(super) thumb_size: ThumbSize,
    pub(super) marks: Marks,
    pub(super) screen: Screen,
    pub(super) current: usize,
    pub(super) thumbs: HashMap<PathBuf, ThumbState>,
    thumb_requests: HashMap<PathBuf, u64>,
    next_thumb_request: u64,
    thumb_order: VecDeque<PathBuf>,
    thumb_queue: VecDeque<PathBuf>,
    thumbs_in_flight: usize,
    thumb_generation: u64,
    pub(super) zoom: f32,
    pub(super) pan: Point<Pixels>,
    pub(super) drag_from: Option<Point<Pixels>>,
    pub(super) viewer_cache: Entity<RetainAllImageCache>,
    pub(super) viewer_dimensions: Option<(u32, u32)>,
    viewer_cache_dirty: bool,
    pub(super) animation_path: Option<PathBuf>,
    pub(super) animation: Option<Result<Frames, String>>,
    pub(super) animation_task: Option<Task<()>>,
    pub(super) frame: usize,
    pub(super) playing: bool,
    pub(super) playback_task: Option<Task<()>>,
    pub(super) focus: FocusHandle,
    pub(super) fullscreen: bool,
    pub(super) show_info: bool,
    pub(super) info: Option<(PathBuf, Result<PhotoInfo, String>)>,
    pub(super) editor_generation: u64,
    pending_dropped_images: Vec<Arc<RenderImage>>,
    pending_notifications: Vec<Notification>,
    pub(super) title: String,
    last_title: String,
}

impl PixoraApp {
    pub fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut app = Self {
            folder: None,
            subdirs: Vec::new(),
            images: Vec::new(),
            visible: Vec::new(),
            filter: Filter::All,
            sort_key: SortKey::Name,
            sort_descending: false,
            thumb_size: ThumbSize::Medium,
            marks: Marks::load(store_path()),
            screen: Screen::Gallery,
            current: 0,
            thumbs: HashMap::new(),
            thumb_requests: HashMap::new(),
            next_thumb_request: 0,
            thumb_order: VecDeque::new(),
            thumb_queue: VecDeque::new(),
            thumbs_in_flight: 0,
            thumb_generation: 0,
            zoom: 1.0,
            pan: point(px(0.0), px(0.0)),
            drag_from: None,
            viewer_cache: RetainAllImageCache::new(cx),
            viewer_cache_dirty: false,
            animation_path: None,
            animation: None,
            animation_task: None,
            frame: 0,
            playing: false,
            playback_task: None,
            viewer_dimensions: None,
            editor_generation: 0,
            focus: cx.focus_handle(),
            fullscreen: false,
            show_info: false,
            info: None,
            pending_dropped_images: Vec::new(),
            pending_notifications: Vec::new(),
            title: "Pixora".into(),
            last_title: String::new(),
        };

        if let Some(path) = start {
            let path = path.canonicalize().unwrap_or(path);
            if path.is_file() {
                let parent = path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf();
                app.open_folder(parent, Some(path), cx);
            } else {
                app.open_folder(path, None, cx);
            }
        } else if let Some(profile) = std::env::var_os("USERPROFILE") {
            let pictures = PathBuf::from(profile).join("Pictures");
            if pictures.is_dir() {
                app.open_folder(pictures, None, cx);
            }
        }

        window.focus(&app.focus, cx);
        app
    }

    pub fn open_folder(&mut self, dir: PathBuf, select: Option<PathBuf>, cx: &mut Context<Self>) {
        let dir = dir.canonicalize().unwrap_or(dir);
        let (subdirs, images) = match scan_folder(&dir) {
            Ok(scanned) => scanned,
            Err(error) => {
                self.notify(Notification::error(format!("Cannot open folder: {error}")));
                cx.notify();
                return;
            }
        };

        self.clear_thumbs();
        self.viewer_cache_dirty = true;
        self.release_animation();
        self.folder = Some(dir.clone());
        self.subdirs = subdirs;
        self.images = images;
        sort_images(&mut self.images, self.sort_key, self.sort_descending);
        self.recompute_visible();

        let selected = select
            .as_ref()
            .and_then(|file| self.images.iter().position(|candidate| candidate == file));
        self.current = selected.unwrap_or(0);
        self.refresh_viewer_dimensions();
        self.screen = if selected.is_some() {
            Screen::Viewer
        } else {
            Screen::Gallery
        };
        if select.is_some() && selected.is_none() {
            self.notify(Notification::error(
                "Selected file is not a supported photo in this folder",
            ));
        }

        let name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.title = format!("Pixora — {name}");
        if selected.is_some()
            && let Some(path) = self.current_path()
        {
            self.title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        self.reset_view();
        if self.show_info {
            self.load_info(cx);
        }
        cx.notify();
    }

    pub fn recompute_visible(&mut self) {
        self.visible = self
            .images
            .iter()
            .enumerate()
            .filter(|(_, path)| match self.filter {
                Filter::All => true,
                Filter::Picked => self.marks.get(path).flag == Flag::Pick,
                Filter::Rejected => self.marks.get(path).flag == Flag::Reject,
                Filter::Unflagged => self.marks.get(path).flag == Flag::None,
            })
            .map(|(index, _)| index)
            .collect();
    }

    pub fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| this.open_folder(path, None, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn current_path(&self) -> Option<PathBuf> {
        self.images.get(self.current).cloned()
    }

    pub(super) fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = point(px(0.0), px(0.0));
        self.drag_from = None;
    }

    fn refresh_viewer_dimensions(&mut self) {
        self.viewer_dimensions = self
            .current_path()
            .and_then(|path| read_dimensions(&path).ok());
    }

    pub(super) fn notify(&mut self, note: Notification) {
        self.pending_notifications.push(note);
    }

    fn clear_thumbs(&mut self) {
        self.thumb_generation = self.thumb_generation.wrapping_add(1);
        self.thumbs_in_flight = 0;
        self.thumb_order.clear();
        self.thumb_queue.clear();
        self.thumb_requests.clear();
        for (_, state) in self.thumbs.drain() {
            if let ThumbState::Ready(image) = state {
                self.pending_dropped_images.push(image);
            }
        }
    }

    pub(super) fn request_thumb(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.thumbs.contains_key(&path) {
            return;
        }
        self.thumbs.insert(path.clone(), ThumbState::Loading);
        let request = self.next_thumb_request;
        self.next_thumb_request = self.next_thumb_request.wrapping_add(1);
        self.thumb_requests.insert(path.clone(), request);
        self.thumb_order.push_back(path.clone());
        self.thumb_queue.push_back(path);
        self.pump_thumbs(cx);
    }

    fn pump_thumbs(&mut self, cx: &mut Context<Self>) {
        while self.thumbs_in_flight < 4 {
            let Some(path) = self.thumb_queue.pop_front() else {
                break;
            };
            let Some(request) = self.thumb_requests.get(&path).copied() else {
                continue;
            };
            let generation = self.thumb_generation;
            let task_path = path.clone();
            self.thumbs_in_flight += 1;
            cx.spawn(
                async move |this: gpui_kit::WeakEntity<Self>, cx: &mut gpui_kit::AsyncApp| {
                    let result = cx
                        .background_spawn(async move { decode_thumbnail(&task_path) })
                        .await;
                    this.update(cx, |this, cx| {
                        if this.thumb_generation != generation {
                            return;
                        }
                        this.thumbs_in_flight = this.thumbs_in_flight.saturating_sub(1);
                        if this.thumb_requests.get(&path) == Some(&request) {
                            let state = match result {
                                Ok(image) => ThumbState::Ready(image),
                                Err(_) => ThumbState::Failed,
                            };
                            if let Some(ThumbState::Ready(old)) = this.thumbs.insert(path, state) {
                                this.pending_dropped_images.push(old);
                            }
                        }
                        this.evict_thumbs();
                        this.pump_thumbs(cx);
                        cx.notify();
                    })
                    .ok();
                },
            )
            .detach();
        }
    }

    fn evict_thumbs(&mut self) {
        // shortcut: FIFO in-memory cache only, add disk thumbnail cache if large folders feel slow
        while self.thumb_order.len() > 600 {
            let Some(path) = self.thumb_order.pop_front() else {
                break;
            };
            self.thumb_requests.remove(&path);
            if let Some(ThumbState::Ready(image)) = self.thumbs.remove(&path) {
                self.pending_dropped_images.push(image);
            }
        }
    }

    pub(super) fn open_viewer(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.screen = Screen::Viewer;
        self.set_current(index, window, cx);
    }

    pub(super) fn set_current(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.current = index;
        self.reset_view();
        self.refresh_viewer_dimensions();
        if let Some(path) = self.current_path() {
            self.title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        if self.show_info {
            self.load_info(cx);
        }
        self.viewer_cache
            .update(cx, |cache, cx| cache.clear(window, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn load_info(&mut self, cx: &mut Context<Self>) {
        self.info = None;
        let Some(path) = self.current_path() else {
            return;
        };
        let task_path = path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { read_info(&task_path) })
                .await
                .map_err(|error| error.to_string());
            this.update(cx, |this, cx| {
                if this.show_info && this.current_path().as_ref() == Some(&path) {
                    this.info = Some((path, result));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn queue_drop_image(&mut self, image: Arc<RenderImage>) {
        self.pending_dropped_images.push(image);
    }

    fn flush_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for note in std::mem::take(&mut self.pending_notifications) {
            window.push_notification(note, cx);
        }
        for image in std::mem::take(&mut self.pending_dropped_images) {
            cx.drop_image(image, Some(window));
        }
        if self.viewer_cache_dirty {
            self.viewer_cache
                .update(cx, |cache, cx| cache.clear(window, cx));
            self.viewer_cache_dirty = false;
        }
        if self.title != self.last_title {
            window.set_window_title(&self.title);
            self.last_title = self.title.clone();
        }
    }

    pub(super) fn update_mark(
        &mut self,
        path: &Path,
        edit: impl FnOnce(&mut Mark),
        cx: &mut Context<Self>,
    ) {
        let mut mark = self.marks.get(path);
        edit(&mut mark);
        if let Err(error) = self.marks.set(path, mark) {
            self.notify(Notification::error(format!(
                "Could not save rating: {error}"
            )));
        }
        self.recompute_visible();
        cx.notify();
    }

    pub(super) fn set_sort(&mut self, key: SortKey, descending: bool, cx: &mut Context<Self>) {
        let current = self.current_path();
        self.sort_key = key;
        self.sort_descending = descending;
        sort_images(&mut self.images, key, descending);
        self.recompute_visible();
        self.current = current
            .and_then(|path| self.images.iter().position(|p| *p == path))
            .unwrap_or(0);
        cx.notify();
    }

    pub(super) fn start_conversion(
        &mut self,
        path: PathBuf,
        target: Target,
        scale: u32,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // One toast per conversion: "Converting…" is replaced in place by the result.
        let toast = SharedString::from(format!("convert:{}:{target:?}:{scale}", path.display()));
        self.notify(
            Notification::info(format!("Converting \"{name}\" to {}…", target.label()))
                .id1::<ConvertToast>(toast.clone())
                .autohide(false),
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { convert(&path, target, scale) })
                .await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(out) => {
                        if is_image(&out) && this.folder.as_deref() == out.parent() {
                            this.images.push(out.clone());
                            this.set_sort(this.sort_key, this.sort_descending, cx);
                        }
                        this.notify(
                            Notification::success(format!(
                                "Saved \"{}\"",
                                out.file_name().unwrap_or_default().to_string_lossy()
                            ))
                            .id1::<ConvertToast>(toast),
                        );
                    }
                    Err(error) => this.notify(
                        Notification::error(format!("Could not convert \"{name}\": {error:#}"))
                            .id1::<ConvertToast>(toast),
                    ),
                }

                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Drops `path` from the in-memory list after it left the folder.
    fn remove_image(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.images.iter().position(|p| p == path) else {
            return;
        };
        let viewing = matches!(self.screen, Screen::Viewer) && self.current == index;
        let next = successor_after_removal(&self.visible, index);
        self.images.remove(index);
        self.thumb_requests.remove(path);
        self.thumb_order.retain(|p| p != path);
        if let Some(ThumbState::Ready(image)) = self.thumbs.remove(path) {
            self.pending_dropped_images.push(image);
        }
        self.recompute_visible();
        if viewing {
            match next {
                Some(i) => self.set_current(i, window, cx),
                None => self.show_gallery(window, cx),
            }
        } else if self.current > index {
            self.current -= 1;
        }
        self.current = self.current.min(self.images.len().saturating_sub(1));
        cx.notify();
    }

    pub(super) fn prompt_recycle(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let receiver = window.prompt(
            PromptLevel::Warning,
            &format!("Move \"{name}\" to the Recycle Bin?"),
            Some("You can restore it from the Recycle Bin."),
            &["Move to Recycle Bin", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(0) = receiver.await {
                this.update_in(cx, |this, window, cx| this.recycle(path, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn recycle(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        match recycle_file(Path::new(&display_path(&path))) {
            Ok(()) => {
                self.remove_image(&path, window, cx);
                self.notify(Notification::success(format!(
                    "Moved \"{name}\" to the Recycle Bin"
                )));
            }
            Err(error) => self.notify(Notification::error(format!(
                "Could not move \"{name}\" to the Recycle Bin: {error}"
            ))),
        }
        cx.notify();
    }

    pub(super) fn on_refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        match self.screen {
            Screen::Gallery => self.open_folder(folder, None, cx),
            Screen::Viewer => self.open_folder(folder, self.current_path(), cx),
            Screen::Editor(_) => {}
        }
    }

    pub(super) fn on_move_to_recycle_bin(
        &mut self,
        _: &MoveToRecycleBin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.screen, Screen::Viewer)
            && let Some(path) = self.current_path()
        {
            self.prompt_recycle(path, window, cx);
        }
    }
}
pub(super) fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{rest}");
    }
    text.strip_prefix("\\\\?\\").unwrap_or(&text).to_owned()
}

/// Visible index to show after `removed` disappears from `images`, already shifted for the removal.
fn successor_after_removal(visible: &[usize], removed: usize) -> Option<usize> {
    visible
        .iter()
        .copied()
        .find(|&i| i > removed)
        .map(|i| i - 1)
        .or_else(|| visible.iter().rev().copied().find(|&i| i < removed))
}

impl Focusable for PixoraApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PixoraApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.flush_pending(window, cx);
        let content = match self.screen {
            Screen::Gallery => self.render_gallery(window, cx),
            Screen::Viewer => self.render_viewer(window, cx),
            Screen::Editor(_) => self.render_editor(window, cx),
        };
        let context = match self.screen {
            Screen::Gallery => "Gallery",
            Screen::Viewer => "Viewer",
            Screen::Editor(_) => "Editor",
        };
        div()
            .id("pixora")
            .size_full()
            .key_context(context)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_next))
            .on_action(cx.listener(Self::on_prev))
            .on_action(cx.listener(Self::on_back))
            .on_action(cx.listener(Self::on_edit))
            .on_action(cx.listener(Self::on_toggle_fullscreen))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_fit))
            .on_action(cx.listener(Self::on_toggle_info))
            .on_action(cx.listener(Self::on_pick))
            .on_action(cx.listener(Self::on_reject))
            .on_action(cx.listener(Self::on_unflag))
            .on_action(cx.listener(Self::on_rate0))
            .on_action(cx.listener(Self::on_rate1))
            .on_action(cx.listener(Self::on_rate2))
            .on_action(cx.listener(Self::on_rate3))
            .on_action(cx.listener(Self::on_rate4))
            .on_action(cx.listener(Self::on_rate5))
            .on_action(cx.listener(Self::on_toggle_playback))
            .on_action(cx.listener(Self::on_next_frame))
            .on_action(cx.listener(Self::on_prev_frame))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::on_move_to_recycle_bin))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::{display_path, successor_after_removal};
    use std::path::Path;

    #[test]
    fn display_path_hides_windows_verbatim_prefix() {
        assert_eq!(
            display_path(Path::new(r"\\?\D:\pixora-test")),
            r"D:\pixora-test"
        );
        assert_eq!(
            display_path(Path::new(r"\\?\UNC\server\share\photos")),
            r"\\server\share\photos"
        );
    }

    #[test]
    fn successor_after_removal_prefers_next_then_previous() {
        assert_eq!(successor_after_removal(&[0, 2, 5], 2), Some(4));
        assert_eq!(successor_after_removal(&[0, 2, 5], 5), Some(2));
        assert_eq!(successor_after_removal(&[3], 3), None);
    }
}
