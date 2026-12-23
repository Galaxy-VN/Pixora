use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::{Progress, ProgressCircle};
use gpui_kit::component::slider::{SliderEvent, SliderScale, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, WindowExt, notification::Notification};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, PromptLevel, Render, RenderImage,
    RetainAllImageCache, SharedString, Size, StatefulInteractiveElement, Styled, Subscription,
    Task, Window, div, point, px, rgb, size,
};

use crate::albums::Albums;
use crate::catalog::{Criterion, MetaFilter, PhotoMeta, fingerprint, group_duplicates, read_meta};
use crate::conversion::{Target, convert};
use crate::editor::EditSession;
use crate::gallery::ThumbSize;
use crate::info::{PhotoInfo, read_info};
use crate::marks::{Flag, Mark, Marks, store_path};
use crate::motion::Reveal;
use crate::scan::{SortKey, is_image, is_video, recycle_file, scan_folder, sort_images};
use crate::settings::{self, Channel, Settings};
use crate::thumbs::{Frames, decode_thumbnail, read_dimensions};
use crate::update::{CheckOutcome, Status};
use crate::video_viewer::{SeekBurst, TrimRange, VideoState};
use crate::{MoveToRecycleBin, Refresh};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

pub(super) struct JobToast;

/// File work that runs on one photo or a whole selection.
#[derive(Clone, Copy)]
pub(super) enum Job {
    Convert(Target, u32),
    StripMetadata,
}

impl Job {
    fn run(self, path: &Path) -> anyhow::Result<PathBuf> {
        match self {
            Self::Convert(target, scale) => convert(path, target, scale),
            Self::StripMetadata => crate::metadata::strip_metadata(path),
        }
    }

    fn start_text(self, paths: &[PathBuf]) -> String {
        let name = file_name(&paths[0]);
        match (self, paths.len()) {
            (Self::Convert(target, _), 1) => format!("Converting \"{name}\" to {}", target.label()),
            (Self::Convert(target, _), n) => {
                format!("Converting {n} photos to {}", target.label())
            }
            (Self::StripMetadata, 1) => format!("Removing metadata from \"{name}\""),
            (Self::StripMetadata, n) => format!("Removing metadata from {n} photos"),
        }
    }

    /// What went wrong for one file: a headline and the reason.
    fn failure(self, name: &str, error: &str) -> (String, String) {
        let headline = match self {
            Self::Convert(..) => format!("Could not convert \"{name}\""),
            Self::StripMetadata => format!("Could not remove metadata from \"{name}\""),
        };
        (headline, short_error(error))
    }
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The error chain `anyhow` prints with `{:#}`, without the repeats its layers often add, and
/// cut to a length a toast can show.
pub(super) fn short_error(error: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in error.split(": ") {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    let text = parts.join(": ");
    match text.char_indices().nth(140) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
}

/// Toasts are opaque dark cards matching the viewer chrome. The stock popover follows the system
/// theme, which is a bright white card over the dark gallery.
fn toast_style(note: Notification) -> Notification {
    note.bg(rgb(0x1c1c1f))
        .border_color(rgb(0x3f3f46))
        .text_color(rgb(0xe4e4e7))
}

/// A toast that stays up while work runs: `fraction` fills the bar, `None` shows a moving one.
pub(super) fn progress_toast(
    title: impl Into<SharedString>,
    fraction: Option<f32>,
    label: String,
) -> Notification {
    let label = SharedString::from(label);
    Notification::info(title)
        .autohide(false)
        .content(move |_, _, _| {
            let bar = Progress::new("toast-progress")
                .xsmall()
                .color(rgb(0x60a5fa))
                .loading(fraction.is_none())
                .value(fraction.unwrap_or(0.0) * 100.0)
                .flex_1();
            let mut row = div()
                .mt(px(8.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(bar);
            if !label.is_empty() {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(rgb(0xa1a1aa))
                        .child(label.clone()),
                );
            }
            row.into_any_element()
        })
}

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
    Duplicates,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Smart {
    Picked,
    FourStars,
    FiveStars,
}

impl Smart {
    pub const ALL: [Smart; 3] = [Self::Picked, Self::FourStars, Self::FiveStars];

    pub fn label(self) -> &'static str {
        match self {
            Self::Picked => "Picked",
            Self::FourStars => "4 stars and up",
            Self::FiveStars => "5 stars",
        }
    }

    pub fn matches(self, mark: Mark) -> bool {
        match self {
            Self::Picked => mark.flag == Flag::Pick,
            Self::FourStars => mark.stars >= 4,
            Self::FiveStars => mark.stars == 5,
        }
    }

    pub(super) fn empty_text(self) -> &'static str {
        match self {
            Self::Picked => "No picked photos yet",
            Self::FourStars => "No photos rated 4 stars or higher",
            Self::FiveStars => "No 5-star photos",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    Folder(PathBuf),
    Smart(Smart),
    Album(String),
}

pub(super) type Facets = Vec<(Criterion, Vec<(String, usize)>)>;

#[derive(Clone)]
pub enum ThumbState {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

#[derive(Clone, Debug)]
pub(super) enum UpdateState {
    Downloading {
        version: String,
        downloaded: Arc<AtomicU64>,
        total: u64,
    },
    Ready(String),
    NeedsAdmin(String),
}

impl UpdateState {
    fn from_status(status: Status) -> Self {
        match status {
            Status::Ready(version) => Self::Ready(version),
            Status::NeedsAdmin(version) => Self::NeedsAdmin(version),
        }
    }

    fn version(&self) -> &str {
        match self {
            Self::Downloading { version, .. }
            | Self::Ready(version)
            | Self::NeedsAdmin(version) => version,
        }
    }

    fn download_fraction(&self) -> Option<f32> {
        let Self::Downloading {
            downloaded, total, ..
        } = self
        else {
            return None;
        };
        if *total == 0 {
            return Some(0.0);
        }
        Some((downloaded.load(Ordering::Relaxed) as f32 / *total as f32).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum UpdateNotice {
    UpToDate(String),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateTrigger {
    Startup,
    Automatic,
    Manual,
    Settings,
}

pub struct PixoraApp {
    pub(super) source: Option<Source>,
    pub(super) albums: Albums,
    pub(super) places: Vec<(&'static str, IconName, PathBuf)>,
    pub(super) tree_root: Option<PathBuf>,
    pub(super) tree_open: HashSet<PathBuf>,
    pub(super) tree_children: HashMap<PathBuf, Vec<PathBuf>>,
    pub(super) sidebar_closed: HashSet<&'static str>,
    /// Slide values (0 closed, 1 open) for the panels that open and close.
    pub(super) sidebar_reveal: Reveal,
    pub(super) selection_reveal: Reveal,
    pub(super) info_reveal: Reveal,
    pub(super) tracks_reveal: Reveal,
    pub(super) trim_reveal: Reveal,
    /// Chrome visibility for the video viewer: target, animated openness and idle/click state.
    pub(super) chrome_shown: bool,
    pub(super) chrome_reveal: Reveal,
    pub(super) chrome_activity_at: Instant,
    pub(super) chrome_activity_gen: u64,
    pub(super) chrome_idle_running: bool,
    /// The zoom % box has keyboard focus; chrome must stay visible while typing.
    pub(super) chrome_hold: bool,
    pub(super) chrome_click_hide: Option<Task<()>>,
    pub(super) chrome_click_at: Option<Point<Pixels>>,
    pub(super) chrome_click_revealed: bool,
    /// The current press landed on the video picture, so releasing it plays or pauses.
    pub(super) clip_click: bool,
    /// Whether the clip played before the last click on it, so a double-click can restore that.
    pub(super) clip_was_playing: Option<bool>,
    pub(super) facets: Option<Facets>,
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
    /// None fits the window; Some(s) draws s logical pixels per image pixel (1.0 = 100%).
    pub(super) zoom: Option<f32>,
    pub(super) viewer_area: Size<Pixels>,
    pub(super) zoom_slider: Entity<SliderState>,
    _zoom_subscription: Subscription,
    pub(super) zoom_input: Entity<InputState>,
    _zoom_input_subscription: Subscription,
    pub(super) video: Option<VideoState>,
    /// Waits for the volume to settle before writing it to the settings file.
    pub(super) volume_save: Option<Task<()>>,
    /// When the arrow keys last changed the volume, which shows its value for a moment.
    pub(super) volume_shown: Option<std::time::Instant>,
    pub(super) video_muted: bool,
    pub(super) video_loop: bool,
    /// A frame callback that polls the player is pending.
    pub(super) video_poll: bool,
    pub(super) seek_burst: Option<SeekBurst>,
    /// The picture was pressed since it was opened, so a double-click may zoom it.
    pub(super) viewer_press: bool,
    /// The pointer was hidden together with the video's controls.
    pub(super) cursor_hidden: bool,
    /// Volume (0..=1) and mute of each audio track; kept across videos for the session.
    pub(super) track_mix: Vec<(f32, bool)>,
    pub(super) show_tracks: bool,
    pub(super) track_sliders: Vec<(Entity<SliderState>, Subscription)>,
    pub(super) seek_slider: Entity<SliderState>,
    _seek_subscription: Subscription,
    pub(super) seek_hold: Option<std::time::Instant>,
    pub(super) volume_slider: Entity<SliderState>,
    _volume_subscription: Subscription,
    pub(super) trim_slider: Entity<SliderState>,
    _trim_subscription: Subscription,
    pub(super) trim: Option<TrimRange>,
    pub(super) trim_task: Option<Task<()>>,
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
    pub(super) selected: HashSet<PathBuf>,
    pub(super) select_anchor: Option<PathBuf>,
    pub(super) next_job: u64,
    pub(super) meta: HashMap<PathBuf, PhotoMeta>,
    pub(super) meta_loading: bool,
    meta_task: Option<Task<()>>,
    pub(super) meta_filter: MetaFilter,
    pub(super) duplicates: Option<Vec<Vec<PathBuf>>>,
    pub(super) duplicate_group: HashMap<PathBuf, usize>,
    pub(super) duplicate_progress: Option<(usize, usize)>,
    duplicate_task: Option<Task<()>>,
    pub(super) settings: Settings,
    pub(super) update: Option<UpdateState>,
    pub(super) update_checking: bool,
    pub(super) update_notice: Option<UpdateNotice>,
    update_task: Option<Task<()>>,
    update_timer: Option<Task<()>>,
    install_task: Option<Task<()>>,
}

impl PixoraApp {
    pub fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let zoom_slider = cx.new(|_| {
            SliderState::new()
                .min(1.0)
                .max(800.0)
                .step(1.0)
                .scale(SliderScale::Logarithmic)
                .default_value(100.0)
        });
        let zoom_subscription = cx.subscribe_in(
            &zoom_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| match event {
                SliderEvent::Change(value) => this.set_zoom(value.start() / 100.0, cx),
                SliderEvent::Release(value) => {
                    this.set_zoom(value.start() / 100.0, cx);
                    window.focus(&this.focus, cx);
                }
            },
        );
        let zoom_input = cx.new(|cx| InputState::new(window, cx).default_value("100%"));
        let zoom_input_subscription = cx.subscribe_in(
            &zoom_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = input.read(cx).value();
                    this.apply_zoom_text(&text, cx);
                    window.focus(&this.focus, cx); // hand keys back to the viewer
                }
                InputEvent::Blur => {
                    let text = input.read(cx).value();
                    this.apply_zoom_text(&text, cx);
                }
                _ => {}
            },
        );
        let seek_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1000.0)
                .step(0.1)
                .default_value(0.0)
        });
        let seek_subscription = cx.subscribe_in(
            &seek_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| match event {
                SliderEvent::Change(value) => {
                    this.chrome_activity(cx);
                    this.seek_fraction(value.start() / 1000.0);
                }
                SliderEvent::Release(value) => {
                    this.chrome_activity(cx);
                    this.seek_fraction(value.start() / 1000.0);
                    window.focus(&this.focus, cx);
                }
            },
        );
        let volume_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(100.0)
                .step(1.0)
                .default_value(100.0)
        });
        let volume_subscription = cx.subscribe_in(
            &volume_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| match event {
                SliderEvent::Change(value) => this.set_video_volume(value.start() / 100.0, cx),
                SliderEvent::Release(value) => {
                    this.set_video_volume(value.start() / 100.0, cx);
                    window.focus(&this.focus, cx);
                }
            },
        );
        let trim_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1000.0)
                .step(0.1)
                .default_value((0.0, 1000.0))
        });
        let trim_subscription = cx.subscribe_in(
            &trim_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| match event {
                SliderEvent::Change(value) => {
                    this.trim_slider_moved(value.start(), value.end(), cx)
                }
                SliderEvent::Release(value) => {
                    this.trim_slider_moved(value.start(), value.end(), cx);
                    window.focus(&this.focus, cx);
                }
            },
        );
        let places = [
            ("Pictures", IconName::Image, dirs::picture_dir()),
            ("Videos", IconName::Video, dirs::video_dir()),
            ("Desktop", IconName::Monitor, dirs::desktop_dir()),
            ("Downloads", IconName::Download, dirs::download_dir()),
        ]
        .into_iter()
        .filter_map(|(label, icon, dir)| {
            let dir = dir?;
            dir.is_dir()
                .then(|| (label, icon, dir.canonicalize().unwrap_or(dir)))
        })
        .collect();
        let mut app = Self {
            source: None,
            albums: Albums::load(crate::albums::store_path()),
            places,
            tree_root: None,
            tree_open: HashSet::new(),
            tree_children: HashMap::new(),
            sidebar_closed: HashSet::new(),
            sidebar_reveal: Reveal::new(false),
            selection_reveal: Reveal::new(false),
            info_reveal: Reveal::new(false),
            tracks_reveal: Reveal::new(false),
            trim_reveal: Reveal::new(false),
            chrome_shown: true,
            chrome_reveal: Reveal::new(true),
            chrome_activity_at: Instant::now(),
            chrome_activity_gen: 0,
            chrome_idle_running: false,
            chrome_hold: false,
            chrome_click_hide: None,
            chrome_click_at: None,
            chrome_click_revealed: false,
            clip_click: false,
            clip_was_playing: None,
            facets: None,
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
            zoom: None,
            viewer_area: size(px(1.0), px(1.0)),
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
            selected: HashSet::new(),
            select_anchor: None,
            next_job: 0,
            meta: HashMap::new(),
            meta_loading: false,
            meta_task: None,
            meta_filter: MetaFilter::default(),
            duplicates: None,
            duplicate_group: HashMap::new(),
            duplicate_progress: None,
            duplicate_task: None,
            zoom_slider,
            _zoom_subscription: zoom_subscription,
            zoom_input,
            _zoom_input_subscription: zoom_input_subscription,
            video: None,
            volume_save: None,
            volume_shown: None,
            video_muted: false,
            video_loop: false,
            video_poll: false,
            seek_burst: None,
            viewer_press: false,
            cursor_hidden: false,
            track_mix: Vec::new(),
            show_tracks: false,
            track_sliders: Vec::new(),
            seek_slider,
            _seek_subscription: seek_subscription,
            seek_hold: None,
            volume_slider,
            _volume_subscription: volume_subscription,
            trim_slider,
            _trim_subscription: trim_subscription,
            trim: None,
            trim_task: None,
            settings: settings::load(),
            update: None,
            update_checking: false,
            update_notice: None,
            update_task: None,
            update_timer: None,
            install_task: None,
        };
        app.sidebar_reveal = Reveal::new(app.settings.sidebar);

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
        } else {
            app.open_default(cx);
        }

        window.focus(&app.focus, cx);
        app.start_update_check(UpdateTrigger::Startup, cx);
        let view = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |app, _| app.flush_volume()).ok();
            if view.upgrade().is_some_and(|v| {
                let v = v.read(cx);
                matches!(v.update, Some(UpdateState::NeedsAdmin(_))) && v.install_task.is_none()
            }) {
                match crate::update::install_on_exit() {
                    Ok(pid) => {
                        // SAFETY: only grants foreground rights to the update prompt.
                        unsafe { AllowSetForegroundWindow(pid) };
                    }
                    Err(error) => eprintln!("update: {error}"),
                }
            }
            true
        });
        app
    }

    pub fn open_folder(&mut self, dir: PathBuf, select: Option<PathBuf>, cx: &mut Context<Self>) {
        self.open_source_inner(Source::Folder(dir), select, true, cx);
    }

    pub(super) fn folder(&self) -> Option<&Path> {
        match self.source.as_ref() {
            Some(Source::Folder(dir)) => Some(dir.as_path()),
            _ => None,
        }
    }

    pub(super) fn source_title(&self) -> String {
        match self.source.as_ref() {
            Some(Source::Folder(dir)) => dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| display_path(dir)),
            Some(Source::Smart(smart)) => smart.label().to_owned(),
            Some(Source::Album(name)) => name.clone(),
            None => "Pixora".to_owned(),
        }
    }

    pub(super) fn open_default(&mut self, cx: &mut Context<Self>) {
        let dir = dirs::picture_dir().filter(|dir| dir.is_dir());
        if let Some(dir) = dir {
            self.open_source_inner(Source::Folder(dir), None, false, cx);
        } else {
            self.source = None;
            self.images.clear();
            self.subdirs.clear();
            self.visible.clear();
            self.facets = None;
            self.title = "Pixora".into();
            cx.notify();
        }
    }

    fn refresh_tree(&mut self) {
        let paths: Vec<PathBuf> = self.tree_open.iter().cloned().collect();
        self.tree_children = paths
            .into_iter()
            .map(|dir| {
                let children = scan_folder(&dir)
                    .map(|(subdirs, _)| subdirs)
                    .unwrap_or_default();
                (dir, children)
            })
            .collect();
    }

    pub fn open_source(&mut self, source: Source, select: Option<PathBuf>, cx: &mut Context<Self>) {
        self.open_source_inner(source, select, true, cx);
    }

    fn open_source_inner(
        &mut self,
        source: Source,
        select: Option<PathBuf>,
        track_visit: bool,
        cx: &mut Context<Self>,
    ) {
        let (source, subdirs, images) = match source {
            Source::Folder(dir) => {
                let dir = dir.canonicalize().unwrap_or(dir);
                match scan_folder(&dir) {
                    Ok((subdirs, images)) => (Source::Folder(dir), subdirs, images),
                    Err(error) => {
                        self.notify(Notification::error(format!("Cannot open folder: {error}")));
                        cx.notify();
                        return;
                    }
                }
            }
            Source::Smart(smart) => (
                Source::Smart(smart),
                Vec::new(),
                existing_media(self.marks.matching(|mark| smart.matches(mark))),
            ),
            Source::Album(name) => {
                let Some(album) = self.albums.get(&name) else {
                    self.notify(Notification::error(format!("Album \"{name}\" not found")));
                    cx.notify();
                    return;
                };
                let images = existing_media(album.paths.clone());
                (Source::Album(name), Vec::new(), images)
            }
        };

        // Refresh and move-rejected reopen the same source and must keep the user's filters and selection.
        let same_source = self.source.as_ref() == Some(&source);
        if !same_source {
            self.selected.clear();
            self.select_anchor = None;
            self.meta_filter = MetaFilter::default();
            if self.filter == Filter::Duplicates {
                self.filter = Filter::All;
            }
        }
        self.duplicates = None;
        self.duplicate_group.clear();
        self.duplicate_progress = None;
        self.duplicate_task = None;
        self.clear_thumbs();
        self.viewer_cache_dirty = true;
        self.release_animation();
        self.release_video();
        if let Source::Folder(dir) = &source {
            if !same_source
                && track_visit
                && settings::visit(
                    &mut self.settings.recent_folders,
                    &mut self.settings.folder_visits,
                    dir,
                )
            {
                self.save_settings();
            }
            if self
                .tree_root
                .as_ref()
                .is_none_or(|root| !dir.starts_with(root))
            {
                self.tree_root = Some(dir.clone());
                self.tree_open.clear();
            }
            if let Some(root) = &self.tree_root {
                let mut path = dir.clone();
                while path.starts_with(root) {
                    self.tree_open.insert(path.clone());
                    if &path == root {
                        break;
                    }
                    match path.parent() {
                        Some(parent) => path = parent.to_path_buf(),
                        None => break,
                    }
                }
            }
            self.tree_children.insert(dir.clone(), subdirs.clone());
        }
        self.source = Some(source);
        self.facets = None;
        self.subdirs = subdirs;
        self.images = images;
        sort_images(&mut self.images, self.sort_key, self.sort_descending);
        if same_source {
            let present: HashSet<&PathBuf> = self.images.iter().collect();
            self.selected.retain(|path| present.contains(path));
        }
        self.start_meta_scan(cx);
        if self.filter == Filter::Duplicates {
            self.ensure_duplicates(cx);
        }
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

        self.title = format!("Pixora — {}", self.source_title());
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
        self.reset_chrome();
        if self.show_info {
            self.load_info(cx);
        }
        cx.notify();
    }

    pub(super) fn add_to_album(&mut self, name: &str, paths: &[PathBuf], cx: &mut Context<Self>) {
        match self.albums.add(name, paths) {
            Ok(0) => self.notify(Notification::info(format!("Already in \"{name}\""))),
            Ok(1) if paths.len() == 1 => self.notify(Notification::success(format!(
                "Added \"{}\" to \"{name}\"",
                file_name(&paths[0])
            ))),
            Ok(n) => self.notify(Notification::success(format!(
                "Added {n} photos to \"{name}\""
            ))),
            Err(error) => self.notify(Notification::error(format!(
                "Could not save album: {}",
                short_error(&error.to_string())
            ))),
        }
        cx.notify();
    }

    pub(super) fn remove_from_album(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Source::Album(name)) = self.source.clone() else {
            return;
        };
        match self.albums.remove(&name, &paths) {
            Ok(()) => {
                for path in paths {
                    self.remove_image(&path, window, cx);
                }
            }
            Err(error) => self.notify(Notification::error(format!(
                "Could not save album: {}",
                short_error(&error.to_string())
            ))),
        }
        cx.notify();
    }

    pub(super) fn prompt_album_name(
        &mut self,
        rename: Option<String>,
        add: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Album name")
                .default_value(rename.clone().unwrap_or_default())
        });
        let view = cx.entity();
        let title = match &rename {
            Some(old) => format!("Rename album \"{old}\""),
            None => "New album".to_owned(),
        };
        let ok_label = if rename.is_some() { "Rename" } else { "Create" };
        let dialog_input = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let text = rgb(0xe4e4e7);
            let cancel = Button::new("album-cancel")
                .label("Cancel")
                .ghost()
                .on_dark(cx)
                .on_click(|_, window, cx| window.close_dialog(cx));
            let ok = Button::new("album-ok").label(ok_label).primary().on_click({
                let view = view.clone();
                let input = dialog_input.clone();
                let rename = rename.clone();
                let add = add.clone();
                move |_, window, cx| {
                    let text = input.read(cx).value().to_string();
                    let done = view.update(cx, |this, cx| {
                        this.submit_album_name(rename.as_deref(), &text, &add, cx)
                    });
                    if done {
                        window.close_dialog(cx);
                    }
                }
            });
            let confirm_view = view.clone();
            let confirm_input = dialog_input.clone();
            let confirm_rename = rename.clone();
            let confirm_add = add.clone();
            dialog
                .title(title.clone())
                .w(px(400.0))
                .bg(rgb(0x1c1c1f))
                .border_color(rgb(0x3f3f46))
                .text_color(text)
                .close_button(false)
                .on_ok(move |_, _, cx| {
                    let text = confirm_input.read(cx).value().to_string();
                    confirm_view.update(cx, |this, cx| {
                        this.submit_album_name(confirm_rename.as_deref(), &text, &confirm_add, cx)
                    })
                })
                .child(Input::new(&dialog_input).text_color(rgb(0xe4e4e7)))
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(cancel)
                        .child(ok),
                )
        });
        input.update(cx, |state, cx| state.focus(window, cx));
    }

    fn submit_album_name(
        &mut self,
        rename: Option<&str>,
        text: &str,
        add: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> bool {
        match rename {
            Some(old) => match self.albums.rename(old, text) {
                Ok(()) => {
                    if self.source == Some(Source::Album(old.to_owned())) {
                        self.source = Some(Source::Album(text.trim().to_owned()));
                        self.title = format!("Pixora — {}", self.source_title());
                    }
                    cx.notify();
                    true
                }
                Err(error) => {
                    self.notify(Notification::error(error.to_string()));
                    cx.notify();
                    false
                }
            },
            None => match self.albums.create(text) {
                Ok(()) => {
                    if !add.is_empty() {
                        self.add_to_album(text.trim(), add, cx);
                    }
                    cx.notify();
                    true
                }
                Err(error) => {
                    self.notify(Notification::error(error.to_string()));
                    cx.notify();
                    false
                }
            },
        }
    }

    pub(super) fn prompt_delete_album(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = window.prompt(
            PromptLevel::Warning,
            &format!("Delete album \"{name}\"?"),
            Some("The photos stay where they are."),
            &["Delete", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if let Ok(0) = receiver.await {
                this.update(cx, |this, cx| match this.albums.delete(&name) {
                    Ok(()) => {
                        if this.source == Some(Source::Album(name.clone())) {
                            this.open_default(cx);
                        }
                        cx.notify();
                    }
                    Err(error) => {
                        this.notify(Notification::error(error.to_string()));
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn recompute_visible(&mut self) {
        let keep = |path: &PathBuf| self.meta_filter.matches(path, self.meta.get(path));
        let visible = if self.filter == Filter::Duplicates {
            let index: HashMap<&Path, usize> = self
                .images
                .iter()
                .enumerate()
                .map(|(i, path)| (path.as_path(), i))
                .collect();
            let mut visible = Vec::new();
            for group in self.duplicates.as_deref().unwrap_or_default() {
                let members: Vec<usize> = group
                    .iter()
                    .filter_map(|path| index.get(path.as_path()).copied())
                    .filter(|&i| keep(&self.images[i]))
                    .collect();
                if members.len() >= 2 {
                    visible.extend(members);
                }
            }
            visible
        } else {
            self.images
                .iter()
                .enumerate()
                .filter(|(_, path)| {
                    keep(path)
                        && match self.filter {
                            Filter::All | Filter::Duplicates => true,
                            Filter::Picked => self.marks.get(path).flag == Flag::Pick,
                            Filter::Rejected => self.marks.get(path).flag == Flag::Reject,
                            Filter::Unflagged => self.marks.get(path).flag == Flag::None,
                        }
                })
                .map(|(index, _)| index)
                .collect()
        };
        self.visible = visible;
    }

    /// Re-filters after the user changed a filter; hidden photos leave the selection so batch
    /// actions only touch what is on screen.
    pub(super) fn apply_filters(&mut self) {
        self.recompute_visible();
        let shown: HashSet<&PathBuf> = self.visible.iter().map(|&i| &self.images[i]).collect();
        self.selected.retain(|path| shown.contains(path));
        if self
            .select_anchor
            .as_ref()
            .is_some_and(|anchor| !shown.contains(anchor))
        {
            self.select_anchor = None;
        }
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
        self.zoom = None;
        self.pan = point(px(0.0), px(0.0));
        self.drag_from = None;
    }

    fn refresh_viewer_dimensions(&mut self) {
        // A video reports its size once the player has loaded it, which keeps Media Foundation
        // off the UI thread.
        self.viewer_dimensions = self
            .current_path()
            .filter(|path| !is_video(path))
            .and_then(|path| read_dimensions(&path).ok());
    }

    pub(super) fn notify(&mut self, note: Notification) {
        self.pending_notifications.push(note);
    }

    /// Runs one update check/download flow. Startup and Automatic honour the throttle;
    /// Manual and Settings bypass it. Manual works even when automatic updates are off.
    fn start_update_check(&mut self, trigger: UpdateTrigger, cx: &mut Context<Self>) {
        if self.update_task.is_some() {
            return;
        }
        if trigger != UpdateTrigger::Automatic {
            self.update_timer = None;
        }
        if trigger == UpdateTrigger::Manual {
            self.update_notice = None;
        }
        let settings = self.settings.clone();
        let startup = trigger == UpdateTrigger::Startup;
        let check_network = matches!(trigger, UpdateTrigger::Manual | UpdateTrigger::Settings)
            || settings.auto_update;
        let throttle = matches!(trigger, UpdateTrigger::Startup | UpdateTrigger::Automatic);
        self.update_checking = true;
        cx.notify();

        self.update_task = Some(cx.spawn(async move |this, cx| {
            let channel = settings.update_channel;
            let include_pending = !(startup && !settings.auto_update);
            let installed = cx
                .background_spawn(async move {
                    if startup {
                        crate::update::clean_up();
                    }
                    crate::update::installed_status(channel, include_pending)
                })
                .await;
            if let Some(status) = installed {
                this.update(cx, |this, cx| {
                    this.update = Some(UpdateState::from_status(status));
                    this.update_checking = false;
                    this.update_task = None;
                    this.update_timer = None;
                    cx.notify();
                })
                .ok();
                return;
            }
            if !check_network {
                this.update(cx, |this, cx| {
                    this.update_checking = false;
                    this.update_task = None;
                    cx.notify();
                })
                .ok();
                return;
            }

            let check_settings = settings.clone();
            let result = cx
                .background_spawn(async move { crate::update::check(&check_settings, throttle) })
                .await;
            match result {
                Ok(CheckOutcome::Available(release)) => {
                    let downloaded = Arc::new(AtomicU64::new(0));
                    let total = release.size;
                    let version = release.version.clone();
                    let shown = this.update(cx, |this, cx| {
                        this.update = Some(UpdateState::Downloading {
                            version,
                            downloaded: downloaded.clone(),
                            total,
                        });
                        this.update_notice = None;
                        this.update_checking = false;
                        cx.notify();
                    });
                    if shown.is_err() {
                        return;
                    }

                    let done = Arc::new(AtomicBool::new(false));
                    let download = {
                        let downloaded = downloaded.clone();
                        let done = done.clone();
                        let channel = settings.update_channel;
                        cx.background_spawn(async move {
                            let result =
                                crate::update::download_install(&release, channel, &downloaded);
                            done.store(true, Ordering::Release);
                            result
                        })
                    };
                    while !done.load(Ordering::Acquire) {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                    let result = download.await;
                    this.update(cx, |this, cx| {
                        this.update_task = None;
                        this.update_checking = false;
                        let delay = match result {
                            Ok(Some(status)) => {
                                this.update = Some(UpdateState::from_status(status));
                                this.update_notice = None;
                                None
                            }
                            Ok(None) => {
                                this.update = None;
                                this.update_notice = Some(UpdateNotice::Error(
                                    "Another Pixora window is downloading the update. Try again shortly."
                                        .into(),
                                ));
                                Some(crate::update::RETRY_EVERY)
                            }
                            Err(error) => {
                                this.update = None;
                                let message = format!(
                                    "Could not download the update: {}",
                                    short_error(&format!("{error:#}"))
                                );
                                this.update_notice = Some(UpdateNotice::Error(message.clone()));
                                this.notify(Notification::error(message));
                                Some(crate::update::RETRY_EVERY)
                            }
                        };
                        if let Some(delay) = delay
                            && this.settings.auto_update
                        {
                            this.schedule_update_timer(delay, cx);
                        }
                        cx.notify();
                    })
                    .ok();
                }
                Ok(CheckOutcome::UpToDate) => {
                    this.update(cx, |this, cx| {
                        this.update_task = None;
                        this.update_checking = false;
                        this.update = None;
                        this.update_notice = Some(UpdateNotice::UpToDate(
                            env!("CARGO_PKG_VERSION").into(),
                        ));
                        if this.settings.auto_update {
                            this.schedule_update_timer(crate::update::CHECK_EVERY, cx);
                        }
                        cx.notify();
                    })
                    .ok();
                }
                Ok(CheckOutcome::Throttled(remaining)) => {
                    this.update(cx, |this, cx| {
                        this.update_task = None;
                        this.update_checking = false;
                        if this.settings.auto_update {
                            this.schedule_update_timer(remaining, cx);
                        }
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => {
                    this.update(cx, |this, cx| {
                        this.update_task = None;
                        this.update_checking = false;
                        this.update_notice = Some(UpdateNotice::Error(format!(
                            "Could not check for updates: {}",
                            short_error(&format!("{error:#}"))
                        )));
                        if this.settings.auto_update {
                            this.schedule_update_timer(crate::update::RETRY_EVERY, cx);
                        }
                        cx.notify();
                    })
                    .ok();
                }
            }
        }));
    }

    fn schedule_update_timer(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.update_timer = None;
        self.update_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                this.update_timer = None;
                if this.settings.auto_update && this.update.is_none() {
                    this.start_update_check(UpdateTrigger::Automatic, cx);
                }
            })
            .ok();
        }));
    }

    pub(super) fn save_settings(&mut self) {
        if let Err(error) = self.settings.save() {
            self.notify(Notification::error(format!(
                "Could not save settings: {}",
                short_error(&error.to_string())
            )));
        }
    }

    fn set_auto_update(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.auto_update = on;
        self.save_settings();
        self.update_timer = None;
        self.update_notice = None;
        if on {
            self.start_update_check(UpdateTrigger::Settings, cx);
        } else if matches!(self.update, Some(UpdateState::NeedsAdmin(_))) {
            // `Ready` stays: that swap already happened.
            self.update = None;
        }
        cx.notify();
    }

    fn set_update_channel(&mut self, channel: Channel, cx: &mut Context<Self>) {
        if self.settings.update_channel == channel
            || self.update_checking
            || matches!(self.update, Some(UpdateState::Downloading { .. }))
        {
            return;
        }
        self.settings.update_channel = channel;
        self.save_settings();
        self.update_notice = None;
        if matches!(self.update, Some(UpdateState::NeedsAdmin(_))) {
            self.update = None;
        }
        if self.settings.auto_update {
            self.update_timer = None;
            self.start_update_check(UpdateTrigger::Settings, cx);
        }
        cx.notify();
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const AUTO_HINT: &str = "Downloads in the background, installs when you close Pixora.";
        const CHANNEL_HINT: &str = "Pre-release also installs alpha, beta and rc builds.";
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (settings, busy, status) = {
                let app = view.read(cx);
                (
                    app.settings.clone(),
                    app.update_checking
                        || matches!(app.update, Some(UpdateState::Downloading { .. })),
                    app.update_status_text(),
                )
            };
            let toggle = view.clone();
            let check = view.clone();
            let text = rgb(0xe4e4e7);
            let muted = rgb(0xa1a1aa);
            let enabled = settings.auto_update;
            // Explicit colours: the theme's own are for a light, opaque window.
            let segment = |id: &'static str, label: &'static str, channel: Channel| {
                let selected = settings.update_channel == channel;
                let pick = view.clone();
                div()
                    .id(id)
                    .px(px(12.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if selected { text } else { muted })
                    .bg(if selected {
                        rgb(0x3f3f46)
                    } else {
                        rgb(0x27272a)
                    })
                    .child(label)
                    .on_click(move |_, window, cx| {
                        if enabled && !busy {
                            pick.update(cx, |this, cx| this.set_update_channel(channel, cx));
                            window.refresh();
                        }
                    })
            };
            // A setting row: label with a small subtitle on the left, the control on the right.
            let row = |label: &'static str, hint: String, control: gpui_kit::AnyElement| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
                            .child(div().text_xs().text_color(muted).child(hint)),
                    )
                    .child(div().flex_none().child(control))
            };
            let divider = || div().h(px(1.0)).bg(rgb(0x2f2f35));
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(row(
                    "Update automatically",
                    AUTO_HINT.into(),
                    Switch::new("auto-update")
                        .accessibility_label("Update automatically")
                        .checked(settings.auto_update)
                        .color(rgb(0x60a5fa))
                        .on_click(move |on, window, cx| {
                            toggle.update(cx, |this, cx| this.set_auto_update(*on, cx));
                            window.refresh();
                        })
                        .into_any_element(),
                ))
                .child(divider())
                .child(row(
                    "Update channel",
                    CHANNEL_HINT.into(),
                    div()
                        .flex()
                        .p(px(2.0))
                        .gap(px(2.0))
                        .rounded(px(8.0))
                        .bg(rgb(0x27272a))
                        .opacity(if enabled && !busy { 1.0 } else { 0.5 })
                        .child(segment("channel-stable", "Stable", Channel::Stable))
                        .child(segment("channel-pre", "Pre-release", Channel::PreRelease))
                        .into_any_element(),
                ))
                .child(divider())
                .child(row(
                    "Updates",
                    status,
                    Button::new("check-updates")
                        .label("Check for updates")
                        .outline()
                        .on_dark(cx)
                        .loading(busy)
                        .on_click(move |_, window, cx| {
                            check.update(cx, |this, cx| {
                                this.start_update_check(UpdateTrigger::Manual, cx);
                            });
                            window.refresh();
                        })
                        .into_any_element(),
                ));
            let done = Button::new("settings-done")
                .label("Done")
                .ghost()
                .on_dark(cx)
                .on_click(|_, window, cx| window.close_dialog(cx));
            dialog
                .title("Settings")
                .w(px(480.0))
                // The theme background is transparent (Acrylic window); paint the toast's card.
                .bg(rgb(0x1c1c1f))
                .border_color(rgb(0x3f3f46))
                .text_color(text)
                .close_button(false)
                .child(body)
                .footer(done)
        });
    }

    fn restart_args(&self) -> Vec<String> {
        // Reopen what is on screen: the photo in the viewer, else the folder.
        let target = if matches!(self.screen, Screen::Viewer) {
            self.current_path()
        } else {
            self.folder().map(Path::to_path_buf)
        };
        target
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    }

    fn install_and_restart(&mut self, cx: &mut Context<Self>) {
        if self.install_task.is_some() {
            return;
        }
        let args = self.restart_args();
        self.install_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async { crate::update::install_elevated() })
                .await;
            this.update(cx, |this, cx| {
                this.install_task = None;
                match result {
                    Ok(()) => match crate::update::restart(&args) {
                        Ok(()) => cx.quit(),
                        Err(e) => {
                            this.notify(Notification::error(format!(
                                "Could not restart: {}",
                                short_error(&e.to_string())
                            )));
                        }
                    },
                    Err(e) if crate::update::declined(&e) => {
                        this.notify(Notification::warning(
                            "Pixora was not updated: administrator approval was declined.",
                        ));
                    }
                    Err(e) => {
                        this.notify(Notification::error(format!(
                            "Could not install the update: {}",
                            short_error(&e.to_string())
                        )));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn update_status_text(&self) -> String {
        if self.update_checking {
            return "Checking for updates…".into();
        }
        if let Some(update) = &self.update {
            return match update {
                UpdateState::Downloading { version, .. } => {
                    let percent =
                        (update.download_fraction().unwrap_or(0.0) * 100.0).round() as u32;
                    format!("Downloading Pixora {version}… {percent}%")
                }
                UpdateState::Ready(version) => {
                    format!("Pixora {version} is ready. Restart to update.")
                }
                UpdateState::NeedsAdmin(version) => format!(
                    "Pixora {version} is ready. Restart to update (administrator approval needed)."
                ),
            };
        }
        match &self.update_notice {
            Some(UpdateNotice::UpToDate(version)) => format!("Pixora {version} is up to date."),
            Some(UpdateNotice::Error(message)) => message.clone(),
            None => format!("Pixora {}", env!("CARGO_PKG_VERSION")),
        }
    }

    /// "Restart to update" once a newer exe is in place or waits for administrator approval.
    pub(super) fn update_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let state = self.update.as_ref()?;
        Some(match state {
            UpdateState::Downloading { total, .. } => {
                let version = state.version();
                let fraction = state.download_fraction().unwrap_or(0.0);
                let ring = ProgressCircle::new("update-progress")
                    .value(fraction * 100.0)
                    .loading(*total == 0)
                    .color(rgb(0x60a5fa))
                    .accessibility_label(format!(
                        "Downloading Pixora {version}: {:.0}%",
                        fraction * 100.0
                    ));
                Button::new("update")
                    .icon(ring)
                    .label("Restart to update")
                    .primary()
                    .disabled(true)
                    .tooltip(format!(
                        "Downloading Pixora {version} — {:.0}%",
                        fraction * 100.0
                    ))
            }
            UpdateState::Ready(_) => Button::new("update")
                .icon(IconName::RefreshCw)
                .label("Restart to update")
                .primary()
                .on_click(cx.listener(|this, _, _, cx| {
                    let args = this.restart_args();
                    match crate::update::restart(&args) {
                        Ok(()) => cx.quit(),
                        Err(error) => {
                            this.notify(Notification::error(format!(
                                "Could not restart: {}",
                                short_error(&error.to_string())
                            )));
                            cx.notify();
                        }
                    }
                })),
            UpdateState::NeedsAdmin(_) => Button::new("update")
                .icon(IconName::RefreshCw)
                .label("Restart to update")
                .primary()
                .loading(self.install_task.is_some())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.install_and_restart(cx);
                })),
        })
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
        self.viewer_press = false;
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
        self.reset_chrome();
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
            window.push_notification(toast_style(note), cx);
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

    /// Selected photos in folder order.
    pub(super) fn selected_paths(&self) -> Vec<PathBuf> {
        self.images
            .iter()
            .filter(|path| self.selected.contains(*path))
            .cloned()
            .collect()
    }

    /// Applies `edit` to every selected photo's mark; stops at the first save error.
    pub(super) fn mark_selection(&mut self, edit: impl Fn(&mut Mark), cx: &mut Context<Self>) {
        for path in self.selected_paths() {
            let mut mark = self.marks.get(&path);
            edit(&mut mark);
            if let Err(error) = self.marks.set(&path, mark) {
                self.notify(Notification::error(format!(
                    "Could not save rating: {error}"
                )));
                break;
            }
        }
        self.recompute_visible();
        cx.notify();
    }

    /// Reading metadata is header-only and cheap, so it runs on every folder open.
    fn start_meta_scan(&mut self, cx: &mut Context<Self>) {
        self.meta.clear();
        self.meta_loading = true;
        let paths = self.images.clone();
        self.meta_task = Some(cx.spawn(async move |this, cx| {
            let meta = cx
                .background_spawn(async move {
                    paths
                        .into_iter()
                        .map(|p| {
                            let m = read_meta(&p);
                            (p, m)
                        })
                        .collect::<HashMap<_, _>>()
                })
                .await;
            this.update(cx, |this, cx| {
                this.meta = meta;
                this.meta_loading = false;
                this.facets = None;
                this.recompute_visible();
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn ensure_duplicates(&mut self, cx: &mut Context<Self>) {
        if self.duplicates.is_some() || self.duplicate_task.is_some() {
            return;
        }
        let paths: Vec<PathBuf> = self
            .images
            .iter()
            .filter(|p| !is_video(p))
            .cloned()
            .collect();
        let total = paths.len();
        self.duplicate_progress = Some((0, total));
        // Four full decodes at once bound memory; each 24 MP photo is about 72 MB.
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .min(4);
        // shortcut: fingerprints are recomputed on every rescan, cache by (path, mtime, size) if large folders feel slow
        self.duplicate_task = Some(cx.spawn(async move |this, cx| {
            let mut prints = Vec::with_capacity(total);
            let mut done = 0;
            for batch in paths.chunks(workers * 8) {
                let tasks: Vec<_> = batch
                    .chunks(8)
                    .map(|chunk| {
                        let chunk = chunk.to_vec();
                        cx.background_spawn(async move {
                            chunk
                                .into_iter()
                                .filter_map(|p| fingerprint(&p).ok().map(|f| (p, f)))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                for task in tasks {
                    prints.extend(task.await);
                }
                done += batch.len();
                if this
                    .update(cx, |this, cx| {
                        this.duplicate_progress = Some((done, total));
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let groups = cx
                .background_spawn(async move { group_duplicates(&prints) })
                .await;
            this.update(cx, |this, cx| {
                this.duplicate_group = groups
                    .iter()
                    .enumerate()
                    .flat_map(|(i, g)| g.iter().map(move |p| (p.clone(), i + 1)))
                    .collect();
                this.duplicates = Some(groups);
                this.duplicate_progress = None;
                this.duplicate_task = None;
                this.recompute_visible();
                cx.notify();
            })
            .ok();
        }));
    }

    /// Renders `path` to the desktop background off the UI thread and reports the result.
    pub(super) fn set_wallpaper(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { crate::wallpaper::set(&path) })
                .await;
            this.update(cx, |this, cx| {
                this.notify(match result {
                    Ok(()) => Notification::success("Desktop background updated"),
                    Err(error) => {
                        Notification::error(format!("Could not set desktop background: {error:#}"))
                    }
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Rejects every duplicate except the best copy of each group (Picked copies are always kept).
    pub(super) fn reject_duplicates(&mut self, cx: &mut Context<Self>) {
        let present: HashSet<&PathBuf> = self.images.iter().collect();
        let groups: Vec<Vec<PathBuf>> = self
            .duplicates
            .iter()
            .flatten()
            .map(|group| {
                group
                    .iter()
                    .filter(|path| present.contains(path))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .filter(|group| group.len() >= 2)
            .collect();
        let mut rejected = 0;
        'groups: for group in groups {
            for path in duplicates_to_reject(&group, |path| self.marks.get(path).flag) {
                let mut mark = self.marks.get(path);
                mark.flag = Flag::Reject;
                if let Err(error) = self.marks.set(path, mark) {
                    self.notify(Notification::error(format!(
                        "Could not save rating: {error}"
                    )));
                    rejected = 0;
                    break 'groups;
                }
                rejected += 1;
            }
        }
        if rejected > 0 {
            self.notify(Notification::success(format!(
                "Rejected {rejected} duplicates. Use “Move rejected to _rejected…” to move them."
            )));
        } else if self.duplicates.is_some() {
            self.notify(Notification::info("No duplicates to reject"));
        }
        self.recompute_visible();
        cx.notify();
    }

    pub(super) fn start_job(&mut self, paths: Vec<PathBuf>, job: Job, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        let title = job.start_text(&paths);
        // One toast per job: the progress card turns into the result in place.
        let toast = SharedString::from(format!("job:{}", self.next_job));
        self.next_job += 1;
        let finished = Arc::new(AtomicUsize::new(0));
        cx.spawn(async move |this, cx| {
            let work = {
                let finished = finished.clone();
                cx.background_spawn(async move {
                    let mut saved: Vec<PathBuf> = Vec::new();
                    let mut failed: Vec<(String, String)> = Vec::new();
                    for path in paths {
                        let name = file_name(&path);
                        match job.run(&path) {
                            Ok(out) => saved.push(out),
                            Err(error) => failed.push((name, format!("{error:#}"))),
                        }
                        finished.fetch_add(1, Ordering::Relaxed);
                    }
                    (saved, failed)
                })
            };
            // A job that ends within one poll never shows a progress card, so quick batches do not
            // flash a toast that is gone before it can be read.
            while finished.load(Ordering::Relaxed) < n {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let done = finished.load(Ordering::Relaxed);
                if done >= n {
                    break;
                }
                let note = if n > 1 {
                    progress_toast(
                        title.clone(),
                        Some(done as f32 / n as f32),
                        format!("{done} of {n}"),
                    )
                } else {
                    progress_toast(title.clone(), None, String::new())
                };
                let note = note.id1::<JobToast>(toast.clone());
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
            let (saved, failed) = work.await;
            this.update(cx, |this, cx| {
                let mut added = false;
                for out in &saved {
                    if is_image(out) && this.folder() == out.parent() && !this.images.contains(out)
                    {
                        this.images.push(out.clone());
                        added = true;
                    }
                }
                if added {
                    this.facets = None;
                    this.set_sort(this.sort_key, this.sort_descending, cx);
                }
                let note = match (n, failed.first()) {
                    (1, None) => {
                        Notification::success(format!("Saved \"{}\"", file_name(&saved[0])))
                    }
                    (1, Some((name, error))) => {
                        let (headline, reason) = job.failure(name, error);
                        Notification::error(reason).title(headline)
                    }
                    (_, None) => Notification::success(format!("Saved {} photos", saved.len())),
                    (_, Some((name, error))) => {
                        let (headline, reason) = job.failure(name, error);
                        let more = match failed.len() - 1 {
                            0 => String::new(),
                            k => format!(" {k} more also failed."),
                        };
                        let detail = format!("{headline}: {reason}{more}");
                        let title = format!("Saved {} of {n} photos", saved.len());
                        if saved.is_empty() {
                            Notification::error(detail).title(title)
                        } else {
                            Notification::warning(detail).title(title)
                        }
                    }
                };
                this.notify(note.id1::<JobToast>(toast));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Drops `path` from the in-memory list after it left the folder.
    pub(super) fn remove_image(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.images.iter().position(|p| p == path) else {
            return;
        };
        let viewing = matches!(self.screen, Screen::Viewer) && self.current == index;
        let next = successor_after_removal(&self.visible, index);
        self.images.remove(index);
        self.facets = None;
        self.selected.remove(path);
        if self.select_anchor.as_deref() == Some(path) {
            self.select_anchor = None;
        }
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
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = paths.first() else {
            return;
        };
        let title = if paths.len() == 1 {
            format!("Move \"{}\" to the Recycle Bin?", file_name(first))
        } else {
            format!("Move {} photos to the Recycle Bin?", paths.len())
        };
        let receiver = window.prompt(
            PromptLevel::Warning,
            &title,
            Some("You can restore it from the Recycle Bin."),
            &["Move to Recycle Bin", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(0) = receiver.await {
                this.update_in(cx, |this, window, cx| this.recycle(paths, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn recycle(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let n = paths.len();
        let Some(first) = paths.first() else {
            return;
        };
        let first_name = file_name(first);
        let mut moved = 0;
        if self
            .video
            .as_ref()
            .is_some_and(|video| paths.contains(&video.path))
        {
            self.close_video();
        }
        let mut first_error: Option<(String, String)> = None;
        for path in paths {
            match recycle_file(Path::new(&display_path(&path))) {
                Ok(()) => {
                    moved += 1;
                    self.remove_image(&path, window, cx);
                }
                Err(error) => {
                    first_error.get_or_insert((file_name(&path), error.to_string()));
                }
            }
        }
        let note = match (n, first_error) {
            (1, None) => {
                Notification::success(format!("Moved \"{first_name}\" to the Recycle Bin"))
            }
            (1, Some((name, error))) => Notification::error(short_error(&error))
                .title(format!("Could not move \"{name}\" to the Recycle Bin")),
            (_, None) => Notification::success(format!("Moved {moved} photos to the Recycle Bin")),
            (_, Some((name, error))) => Notification::warning(format!(
                "Could not move \"{name}\": {}",
                short_error(&error)
            ))
            .title(format!("Moved {moved} of {n} photos to the Recycle Bin")),
        };
        self.notify(note);
        cx.notify();
    }

    pub(super) fn on_refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        self.refresh_tree();
        match self.screen {
            Screen::Gallery => self.open_source(source, None, cx),
            Screen::Viewer => self.open_source(source, self.current_path(), cx),
            Screen::Editor(_) => {}
        }
    }

    pub(super) fn on_move_to_recycle_bin(
        &mut self,
        _: &MoveToRecycleBin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chrome_activity(cx);
        match self.screen {
            Screen::Viewer => {
                if let Some(path) = self.current_path() {
                    self.prompt_recycle(vec![path], window, cx);
                }
            }
            Screen::Gallery if !self.selected.is_empty() => {
                self.prompt_recycle(self.selected_paths(), window, cx);
            }
            _ => {}
        }
    }
}
fn existing_media(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    // shortcut: stats every path on the UI thread; move to a background task if albums grow to thousands of photos.
    paths
        .into_iter()
        .filter(|path| path.is_file() && (is_image(path) || is_video(path)))
        .collect()
}

pub(super) fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{rest}");
    }
    text.strip_prefix("\\\\?\\").unwrap_or(&text).to_owned()
}

/// Copies of one duplicate group (largest first) to reject. Picked copies are kept; with none
/// picked, the largest copy that is not already rejected is kept. Rejected copies are left alone.
fn duplicates_to_reject(group: &[PathBuf], flag: impl Fn(&Path) -> Flag) -> Vec<&PathBuf> {
    let any_picked = group.iter().any(|path| flag(path) == Flag::Pick);
    let keep = if any_picked {
        None
    } else {
        group.iter().find(|path| flag(path) != Flag::Reject)
    };
    group
        .iter()
        .filter(|path| !matches!(flag(path), Flag::Pick | Flag::Reject) && Some(*path) != keep)
        .collect()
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
            .on_action(cx.listener(Self::on_next_file))
            .on_action(cx.listener(Self::on_prev_file))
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
            .on_action(cx.listener(Self::on_toggle_mute))
            .on_action(cx.listener(Self::on_volume_up))
            .on_action(cx.listener(Self::on_volume_down))
            .on_action(cx.listener(Self::on_set_trim_start))
            .on_action(cx.listener(Self::on_set_trim_end))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::on_move_to_recycle_bin))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_clear_selection))
            .on_mouse_move(
                cx.listener(|this, _: &gpui_kit::MouseMoveEvent, _, cx| this.chrome_activity(cx)),
            )
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _: &gpui_kit::MouseDownEvent, _, cx| this.chrome_activity(cx)),
            )
            .on_scroll(
                cx.listener(|this, _: &gpui_kit::ScrollEvent, _, cx| this.chrome_activity(cx)),
            )
            .on_key_down(
                cx.listener(|this, _: &gpui_kit::KeyDownEvent, _, cx| this.chrome_activity(cx)),
            )
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::{display_path, duplicates_to_reject, short_error, successor_after_removal};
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

    #[test]
    fn duplicates_to_reject_keeps_best_unrejected_or_picked() {
        use crate::marks::Flag;
        use std::path::PathBuf;
        let group = ["big", "mid", "small"].map(PathBuf::from);
        let names = |flags: [Flag; 3]| -> Vec<&str> {
            duplicates_to_reject(&group, |path| match path.to_str() {
                Some("big") => flags[0],
                Some("mid") => flags[1],
                _ => flags[2],
            })
            .into_iter()
            .filter_map(|path| path.to_str())
            .collect()
        };
        let none = Flag::None;
        assert_eq!(names([none, none, none]), ["mid", "small"]);
        assert_eq!(names([Flag::Reject, none, none]), ["small"]);
        assert_eq!(names([none, none, Flag::Pick]), ["big", "mid"]);
        assert_eq!(names([Flag::Reject; 3]), Vec::<&str>::new());
    }

    #[test]
    fn short_error_drops_repeats_and_long_tails() {
        let chain = "Format error decoding Jpeg: Error parsing image. Illegal start bytes:6E6F: Error parsing image. Illegal start bytes:6E6F";
        assert_eq!(
            short_error(chain),
            "Format error decoding Jpeg: Error parsing image. Illegal start bytes:6E6F"
        );
        let long = "x".repeat(300);
        assert_eq!(short_error(&long).chars().count(), 141);
    }
}
