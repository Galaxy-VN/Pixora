use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::{
    Anchor, ClickEvent, ClipboardItem, Context, Div, DragMoveEvent, Entity, InteractiveElement,
    IntoElement, Modifiers, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled,
    Window, div, img, px, rgb, rgba, uniform_list,
};

use super::app::{
    BAR_TINT, DarkButtonExt, Filter, Job, PixoraApp, SURFACE_TINT, Source, ThumbState, display_path,
};
use super::marks::{Flag, Mark};
use super::scan::{SortKey, is_editable, is_video, move_files};
use super::sidebar::SidebarResize;
use crate::catalog::{Criterion, MetaFilter, criterion_values};
use crate::conversion::{SCALES, Target, is_noop};
use crate::metadata::can_strip;
use crate::settings::{SIDEBAR_MAX, SIDEBAR_MIN};
use crate::{ClearSelection, Refresh, SelectAll};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThumbSize {
    Small,
    Medium,
}

impl ThumbSize {
    fn tile(self) -> f32 {
        match self {
            Self::Small => 144.0,
            Self::Medium => 208.0,
        }
    }

    fn thumb(self) -> f32 {
        match self {
            Self::Small => 128.0,
            Self::Medium => 192.0,
        }
    }
}

fn filter_index(filters: &[(Filter, &str, usize)], active: Filter) -> usize {
    filters.iter().position(|f| f.0 == active).unwrap_or(0)
}

fn toggle_flag(mark: &mut Mark, flag: Flag) {
    mark.flag = if mark.flag == flag { Flag::None } else { flag };
}

/// A menu item that runs `f` on the app; the menu builder re-runs on every open, so this stays cheap.
pub(super) fn app_item(
    label: impl Into<SharedString>,
    view: &Entity<PixoraApp>,
    window: &mut Window,
    f: impl Fn(&mut PixoraApp, &mut Window, &mut Context<PixoraApp>) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(
        window.listener_for(view, move |this, _: &ClickEvent, window, cx| {
            f(this, window, cx)
        }),
    )
}

/// Like `app_item`, but hands the handler the tile's path (tiles can outlive an index shift).
fn path_item(
    label: impl Into<SharedString>,
    view: &Entity<PixoraApp>,
    window: &mut Window,
    path: &Path,
    f: impl Fn(&mut PixoraApp, &Path, &mut Window, &mut Context<PixoraApp>) + 'static,
) -> PopupMenuItem {
    let path = path.to_path_buf();
    app_item(label, view, window, move |this, window, cx| {
        f(this, &path, window, cx)
    })
}

/// "Show in File Explorer" and "Copy path" for a file or folder.
pub(super) fn path_items(menu: PopupMenu, path: &Path) -> PopupMenu {
    let reveal = display_path(path);
    let copy = reveal.clone();
    menu.item(
        PopupMenuItem::new("Show in File Explorer")
            .on_click(move |_, _, cx| cx.reveal_path(Path::new(&reveal))),
    )
    .item(PopupMenuItem::new("Copy path").on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
    }))
}

fn stars_label(stars: u8) -> String {
    match stars {
        0 => "No rating".to_owned(),
        1 => "1 star".to_owned(),
        n => format!("{n} stars"),
    }
}

/// "Convert to" entries for every path: PNG/JPG/WebP with scale choices, then GIF, GIF (low quality), ICO, PDF.
/// An entry is disabled when it would be a no-op for every path.
pub(super) fn convert_items(
    menu: PopupMenu,
    view: &Entity<PixoraApp>,
    paths: &[PathBuf],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let paths: Vec<PathBuf> = paths.iter().filter(|p| !is_video(p)).cloned().collect();
    let menu = [Target::Png, Target::Jpg, Target::Webp]
        .into_iter()
        .fold(menu, |menu, target| {
            let view = view.clone();
            let paths = paths.clone();
            menu.submenu(target.label(), window, cx, move |scales, window, _| {
                SCALES.into_iter().fold(scales, |scales, scale| {
                    let batch = paths.clone();
                    scales.item(
                        app_item(format!("{scale}%"), &view, window, move |this, _, cx| {
                            this.start_job(batch.clone(), Job::Convert(target, scale), cx)
                        })
                        .disabled(paths.iter().all(|p| is_noop(p, target, scale))),
                    )
                })
            })
        })
        .separator();
    [Target::Gif, Target::GifLow, Target::Ico, Target::Pdf]
        .into_iter()
        .fold(menu, |menu, target| {
            let batch = paths.clone();
            menu.item(
                app_item(target.label(), view, window, move |this, _, cx| {
                    this.start_job(batch.clone(), Job::Convert(target, 100), cx)
                })
                .disabled(paths.iter().all(|p| is_noop(p, target, 100))),
            )
        })
}

/// "Convert to ▸" submenu for one or many photos.
pub(super) fn convert_submenu(
    menu: PopupMenu,
    view: &Entity<PixoraApp>,
    paths: &[PathBuf],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = view.clone();
    let paths = paths.to_vec();
    menu.submenu("Convert to", window, cx, move |sub, window, cx| {
        convert_items(sub, &view, &paths, window, cx)
    })
}

/// "Remove metadata" for the JPEG, PNG and WebP files among `paths`; disabled when there are none.
pub(super) fn strip_item(
    view: &Entity<PixoraApp>,
    window: &mut Window,
    paths: &[PathBuf],
) -> PopupMenuItem {
    let strippable: Vec<PathBuf> = paths.iter().filter(|p| can_strip(p)).cloned().collect();
    let disabled = strippable.is_empty();
    app_item("Remove metadata", view, window, move |this, _, cx| {
        this.start_job(strippable.clone(), Job::StripMetadata, cx)
    })
    .disabled(disabled)
}

/// "Set as desktop background" for one photo.
pub(super) fn wallpaper_item(
    view: &Entity<PixoraApp>,
    window: &mut Window,
    path: &Path,
) -> PopupMenuItem {
    path_item(
        "Set as desktop background",
        view,
        window,
        path,
        |this, p, _, cx| this.set_wallpaper(p.to_path_buf(), cx),
    )
}

/// "Add to album" entries: one per album, then "New album…".
pub(super) fn album_items(
    menu: PopupMenu,
    view: &Entity<PixoraApp>,
    paths: &[PathBuf],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let albums: Vec<String> = view
        .read(cx)
        .albums
        .list()
        .iter()
        .map(|album| album.name.clone())
        .collect();
    let has_albums = !albums.is_empty();
    let mut menu = albums.into_iter().fold(menu, |menu, name| {
        let batch = paths.to_vec();
        menu.item(app_item(name.clone(), view, window, move |this, _, cx| {
            this.add_to_album(&name, &batch, cx)
        }))
    });
    if has_albums {
        menu = menu.separator();
    }
    let batch = paths.to_vec();
    menu.item(app_item(
        "New album…",
        view,
        window,
        move |this, window, cx| this.prompt_album_name(None, batch.clone(), window, cx),
    ))
}

/// "Add to album ▸" submenu for one or many photos.
pub(super) fn album_submenu(
    menu: PopupMenu,
    view: &Entity<PixoraApp>,
    paths: &[PathBuf],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = view.clone();
    let paths = paths.to_vec();
    menu.submenu("Add to album", window, cx, move |sub, window, cx| {
        album_items(sub, &view, &paths, window, cx)
    })
}

/// Context menu of a tile inside a multi-selection: acts on every selected photo.
fn batch_menu(
    menu: PopupMenu,
    view: &Entity<PixoraApp>,
    paths: &[PathBuf],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let n = paths.len();
    let rating_view = view.clone();
    let menu = menu.label(format!("{n} selected")).separator();
    let menu = convert_submenu(menu, view, paths, window, cx);
    let menu = menu.item(strip_item(view, window, paths));
    let menu = album_submenu(menu, view, paths, window, cx);
    let mut menu = menu.separator();
    if matches!(view.read(cx).source, Some(Source::Album(_))) {
        menu = menu
            .item(app_item(
                format!("Remove {n} from album"),
                view,
                window,
                |this, window, cx| this.remove_from_album(this.selected_paths(), window, cx),
            ))
            .separator();
    }
    let menu = menu
        .item(app_item("Pick", view, window, |this, _, cx| {
            this.mark_selection(|m| m.flag = Flag::Pick, cx)
        }))
        .item(app_item("Reject", view, window, |this, _, cx| {
            this.mark_selection(|m| m.flag = Flag::Reject, cx)
        }))
        .item(app_item("Unflag", view, window, |this, _, cx| {
            this.mark_selection(|m| m.flag = Flag::None, cx)
        }))
        .submenu("Rating", window, cx, move |sub, window, _| {
            (0..=5u8).fold(sub, |sub, stars| {
                sub.item(app_item(
                    stars_label(stars),
                    &rating_view,
                    window,
                    move |this, _, cx| this.mark_selection(move |m| m.stars = stars, cx),
                ))
            })
        })
        .separator();
    menu.item(app_item(
        format!("Move {n} to Recycle Bin…"),
        view,
        window,
        |this, window, cx| this.prompt_recycle(this.selected_paths(), window, cx),
    ))
}

/// One filter criterion (Format, Camera, Lens, Year) as a submenu of the values found in the folder.
fn criterion_submenu(
    menu: PopupMenu,
    c: Criterion,
    view: &Entity<PixoraApp>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = view.clone();
    menu.submenu(c.label(), window, cx, move |sub, window, cx| {
        // Read when the menu opens, so the folder is walked only then and not on every render.
        let app = view.read(cx);
        let current = app.meta_filter.get(c).map(str::to_owned);
        let loading = app.meta_loading && c != Criterion::Format;
        let values = criterion_values(c, &app.images, &app.meta);
        let sub = sub.item(
            app_item("Any", &view, window, move |this, _, cx| {
                this.meta_filter.set(c, None);
                this.apply_filters();
                cx.notify();
            })
            .checked(current.is_none()),
        );
        if loading {
            return sub.label("Reading metadata…");
        }
        if values.is_empty() {
            return sub.label("No data");
        }
        values.into_iter().fold(sub, |sub, (value, count)| {
            let checked = current.as_deref() == Some(value.as_str());
            let chosen = value.clone();
            sub.item(
                app_item(
                    format!("{value} ({count})"),
                    &view,
                    window,
                    move |this, _, cx| {
                        this.meta_filter.set(c, Some(chosen.clone()));
                        this.apply_filters();
                        cx.notify();
                    },
                )
                .checked(checked),
            )
        })
    })
}

impl PixoraApp {
    pub(crate) fn render_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let up = self
            .folder()
            .and_then(|folder| folder.parent())
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(PathBuf::from);
        let folder_label = match self.source.as_ref() {
            Some(Source::Folder(folder)) => display_path(folder),
            Some(Source::Smart(smart)) => format!("{} · all folders", smart.label()),
            Some(Source::Album(name)) => format!("Album · {name}"),
            None => "No folder open".into(),
        };
        let picked = self
            .images
            .iter()
            .filter(|path| self.marks.get(path).flag == Flag::Pick)
            .count();
        let rejected = self
            .images
            .iter()
            .filter(|path| self.marks.get(path).flag == Flag::Reject)
            .count();
        let unflagged = self.images.len() - picked - rejected;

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
        let sidebar_shown = self.settings.sidebar;
        toolbar = toolbar.child(
            Button::new("sidebar-toggle")
                .icon(if sidebar_shown {
                    IconName::PanelLeftClose
                } else {
                    IconName::PanelLeftOpen
                })
                .tooltip(if sidebar_shown {
                    "Hide sidebar"
                } else {
                    "Show sidebar"
                })
                .ghost()
                .on_dark(cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.sidebar = !this.settings.sidebar;
                    this.save_settings();
                    cx.notify();
                })),
        );
        toolbar = toolbar.child(
            Button::new("up")
                .icon(IconName::ArrowUp)
                .tooltip("Parent folder")
                .ghost()
                .on_dark(cx)
                .disabled(up.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(parent) = &up {
                        this.open_folder(parent.clone(), None, cx);
                    }
                })),
        );
        toolbar = toolbar.child(
            Button::new("open-folder")
                .icon(IconName::FolderOpen)
                .label("Open folder")
                .ghost()
                .on_dark(cx)
                .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
        );
        toolbar = toolbar.child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(8.0))
                .text_color(rgb(0xa1a1aa))
                .text_size(px(13.0))
                .truncate()
                .child(folder_label),
        );

        let view = cx.entity();
        let focus = self.focus.clone();
        let selection_view = view.clone();
        let dup_scanned = self.duplicates.is_some();
        let dup_count: usize = self.duplicates.iter().flatten().map(Vec::len).sum();
        let no_duplicates = self
            .duplicates
            .as_ref()
            .is_none_or(|groups| groups.is_empty());
        let filters = [
            (Filter::All, "All", self.images.len()),
            (Filter::Picked, "Picked", picked),
            (Filter::Rejected, "Rejected", rejected),
            (Filter::Unflagged, "Unflagged", unflagged),
            (Filter::Duplicates, "Duplicates", dup_count),
        ];
        let active = filter_index(&filters, self.filter);
        let meta_active = self.meta_filter.active_count();
        let mut filter_label = match (self.filter, self.duplicate_progress) {
            (Filter::Duplicates, Some((done, total))) => format!("Duplicates {done}/{total}"),
            _ => format!("{} {}", filters[active].1, self.visible.len()),
        };
        if meta_active > 0 {
            filter_label.push_str(&format!(" · +{meta_active}"));
        }
        let filter_view = view.clone();
        toolbar = toolbar.child(
            Button::new("filter")
                .icon(IconName::ListFilter)
                .label(filter_label)
                .ghost()
                .on_dark(cx)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                    let menu = filters
                        .iter()
                        .fold(menu, |menu, &(filter, name, count)| {
                            let label = if filter == Filter::Duplicates && !dup_scanned {
                                name.to_owned()
                            } else {
                                format!("{name} {count}")
                            };
                            menu.item(
                                app_item(label, &filter_view, window, move |this, _, cx| {
                                    this.filter = filter;
                                    if filter == Filter::Duplicates {
                                        this.ensure_duplicates(cx);
                                    }
                                    this.apply_filters();
                                    cx.notify();
                                })
                                .checked(filters[active].0 == filter),
                            )
                        })
                        .separator();
                    let menu = if sidebar_shown {
                        menu
                    } else {
                        Criterion::ALL
                            .into_iter()
                            .fold(menu, |menu, c| {
                                criterion_submenu(menu, c, &filter_view, window, cx)
                            })
                            .separator()
                    };
                    menu.item(
                        app_item("Clear filters", &filter_view, window, |this, _, cx| {
                            this.meta_filter = MetaFilter::default();
                            this.apply_filters();
                            cx.notify();
                        })
                        .disabled(meta_active == 0),
                    )
                }),
        );

        let (sort_key, sort_descending) = (self.sort_key, self.sort_descending);
        let sort_view = view.clone();
        toolbar = toolbar.child(
            Button::new("sort")
                .icon(IconName::ArrowDownUp)
                .label(sort_key.label())
                .ghost()
                .on_dark(cx)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                    let menu = [SortKey::Name, SortKey::Modified, SortKey::Size]
                        .into_iter()
                        .fold(menu, |menu, key| {
                            menu.item(
                                app_item(key.label(), &sort_view, window, move |this, _, cx| {
                                    this.set_sort(key, this.sort_descending, cx);
                                })
                                .checked(sort_key == key),
                            )
                        })
                        .separator();
                    [("Ascending", false), ("Descending", true)]
                        .into_iter()
                        .fold(menu, |menu, (label, descending)| {
                            menu.item(
                                app_item(label, &sort_view, window, move |this, _, cx| {
                                    this.set_sort(this.sort_key, descending, cx);
                                })
                                .checked(sort_descending == descending),
                            )
                        })
                }),
        );

        let thumb_size = self.thumb_size;
        let folder_text = self.folder().map(display_path);
        let has_folder = folder_text.is_some();
        let folder_pinned = self.folder().is_some_and(|folder| {
            self.settings
                .pinned_folders
                .iter()
                .any(|pinned| pinned == folder)
        });
        if let Some(button) = self.update_button(cx) {
            toolbar = toolbar.child(button);
        }
        toolbar = toolbar.child(
            Button::new("gallery-settings")
                .icon(IconName::Settings)
                .tooltip("Settings")
                .ghost()
                .on_dark(cx)
                .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
        );
        toolbar = toolbar.child(
            Button::new("gallery-more")
                .icon(IconName::Ellipsis)
                .tooltip("More")
                .ghost()
                .on_dark(cx)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                    let open_folder = folder_text.clone();
                    menu.action_context(focus.clone())
                        .label("Thumbnail size")
                        .item(
                            app_item("Small", &view, window, |this, _, cx| {
                                this.thumb_size = ThumbSize::Small;
                                cx.notify();
                            })
                            .checked(thumb_size == ThumbSize::Small),
                        )
                        .item(
                            app_item("Medium", &view, window, |this, _, cx| {
                                this.thumb_size = ThumbSize::Medium;
                                cx.notify();
                            })
                            .checked(thumb_size == ThumbSize::Medium),
                        )
                        .separator()
                        .menu("Refresh", Box::new(Refresh))
                        .item(
                            PopupMenuItem::new("Open in File Explorer")
                                .disabled(folder_text.is_none())
                                .on_click(move |_, _, cx| {
                                    if let Some(folder) = &open_folder {
                                        cx.open_with_system(Path::new(folder));
                                    }
                                }),
                        )
                        .item(
                            app_item(
                                if folder_pinned {
                                    "Unpin folder from sidebar"
                                } else {
                                    "Pin folder to sidebar"
                                },
                                &view,
                                window,
                                |this, _, cx| {
                                    if let Some(folder) = this.folder().map(Path::to_path_buf) {
                                        this.toggle_pin(folder, cx);
                                    }
                                },
                            )
                            .disabled(!has_folder),
                        )
                        .item(
                            app_item(
                                format!("Move {rejected} rejected to _rejected…"),
                                &view,
                                window,
                                |this, window, cx| this.prompt_move_rejected(window, cx),
                            )
                            .disabled(rejected == 0 || !has_folder),
                        )
                        .item(
                            app_item(
                                "Reject duplicates (keep largest)",
                                &view,
                                window,
                                |this, _, cx| this.reject_duplicates(cx),
                            )
                            .disabled(no_duplicates),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("Set as default photo viewer…")
                                .on_click(|_, _, cx| cx.open_url("ms-settings:defaultapps")),
                        )
                        .link("Pixora on GitHub", "https://github.com/Galaxy-VN/Pixora")
                        .label(format!("Pixora {}", env!("CARGO_PKG_VERSION")))
                }),
        );

        let item_count = self.subdirs.len() + self.visible.len();
        let viewport_width = window.viewport_size().width;
        let content = if self.source.is_none() || item_count == 0 {
            let message = match (self.filter, self.duplicate_progress) {
                (Filter::Duplicates, Some((done, total))) => {
                    format!("Finding duplicates… {done} / {total}")
                }
                (Filter::Duplicates, None) => "No duplicates found".to_owned(),
                _ if self.meta_filter.active_count() > 0 => {
                    "No photos match these filters".to_owned()
                }
                _ => match self.source.as_ref() {
                    Some(Source::Smart(smart)) => smart.empty_text().to_owned(),
                    Some(Source::Album(_)) => {
                        "This album is empty. Right-click photos and choose Add to album."
                            .to_owned()
                    }
                    _ => "No photos here".to_owned(),
                },
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .text_color(rgb(0xa1a1aa))
                .child(message)
                .child(
                    Button::new("empty-open")
                        .icon(IconName::FolderOpen)
                        .label("Open folder")
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                )
                .into_any_element()
        } else {
            // Rows pad 10px per side and gap 8px; fit whole columns, then stretch tiles to fill the width.
            let (pad, gap) = (20.0, 8.0);
            let side = if self.settings.sidebar {
                self.settings.sidebar_width.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
            } else {
                0.0
            };
            let avail = (f32::from(viewport_width) - pad - side).max(1.0);
            let cols = (((avail + gap) / (self.thumb_size.tile() + gap)) as usize).max(1);
            let tile_px = (avail - gap * (cols - 1) as f32) / cols as f32;
            let thumb_px = tile_px - (self.thumb_size.tile() - self.thumb_size.thumb());
            let rows = item_count.div_ceil(cols);
            let grid = uniform_list(
                "grid",
                rows,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    this.render_grid_rows(range, cols, tile_px, thumb_px, cx)
                }),
            );
            grid.size_full().into_any_element()
        };
        self.selection_reveal.set(!self.selected.is_empty());
        let selection_open = self.selection_reveal.sample(window, cx);
        let selection_bar = (selection_open > 0.0).then(|| {
            let bar = if self.selected.is_empty() {
                div()
                    .h(px(40.0))
                    .bg(rgba(BAR_TINT))
                    .border_b(px(1.0))
                    .border_color(rgb(0x27272a))
            } else {
                let paths = self.selected_paths();
                let strippable: Vec<PathBuf> =
                    paths.iter().filter(|p| can_strip(p)).cloned().collect();
                let count = paths.len();
                let convert_view = selection_view.clone();
                let rating_view = selection_view.clone();
                let album_view = selection_view.clone();
                let album_paths = paths.clone();
                div()
                    .h(px(40.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .bg(rgba(BAR_TINT))
                    .border_b(px(1.0))
                    .border_color(rgb(0x27272a))
                    .child(
                        Button::new("selection-clear")
                            .icon(IconName::X)
                            .tooltip("Clear selection (Esc)")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected.clear();
                                this.select_anchor = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_color(rgb(0xe4e4e7))
                            .text_size(px(13.0))
                            .child(format!("{count} selected")),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("selection-convert")
                            .label("Convert to")
                            .ghost()
                            .on_dark(cx)
                            .dropdown_menu_with_anchor(
                                Anchor::TopRight,
                                move |menu, window, cx| {
                                    convert_items(menu, &convert_view, &paths, window, cx)
                                },
                            ),
                    )
                    .child(
                        Button::new("selection-strip")
                            .icon(IconName::Eraser)
                            .label("Remove metadata")
                            .ghost()
                            .on_dark(cx)
                            .disabled(strippable.is_empty())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_job(strippable.clone(), Job::StripMetadata, cx)
                            })),
                    )
                    .child(
                        Button::new("selection-album")
                            .icon(IconName::Images)
                            .label("Add to album")
                            .ghost()
                            .on_dark(cx)
                            .dropdown_menu_with_anchor(
                                Anchor::TopRight,
                                move |menu, window, cx| {
                                    album_items(menu, &album_view, &album_paths, window, cx)
                                },
                            ),
                    )
                    .child(
                        Button::new("selection-pick")
                            .icon(IconName::Check)
                            .label("Pick")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mark_selection(|m| m.flag = Flag::Pick, cx)
                            })),
                    )
                    .child(
                        Button::new("selection-reject")
                            .icon(IconName::X)
                            .label("Reject")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mark_selection(|m| m.flag = Flag::Reject, cx)
                            })),
                    )
                    .child(
                        Button::new("selection-rating")
                            .icon(IconName::Star)
                            .label("Rating")
                            .ghost()
                            .on_dark(cx)
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                                (0..=5u8).fold(menu, |menu, stars| {
                                    menu.item(app_item(
                                        stars_label(stars),
                                        &rating_view,
                                        window,
                                        move |this, _, cx| {
                                            this.mark_selection(move |m| m.stars = stars, cx)
                                        },
                                    ))
                                })
                            }),
                    )
                    .child(
                        Button::new("selection-recycle")
                            .icon(IconName::Trash)
                            .label("Recycle Bin")
                            .ghost()
                            .on_dark(cx)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_recycle(this.selected_paths(), window, cx)
                            })),
                    )
            };
            div()
                .relative()
                .flex_shrink_0()
                .h(px(40.0 * selection_open))
                .overflow_hidden()
                .child(bar.absolute().left_0().right_0().bottom_0())
        });
        let mut root = div()
            .id("gallery-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgba(SURFACE_TINT))
            .child(toolbar)
            .children(selection_bar)
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<SidebarResize>, _, cx| {
                    this.settings.sidebar_width = (f32::from(e.event.position.x)
                        - f32::from(e.bounds.left()))
                    .clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(|this, _: &SidebarResize, _, _| this.save_settings()));
        self.sidebar_reveal.set(self.settings.sidebar);
        let sidebar_open = self.sidebar_reveal.sample(window, cx);
        let body = div().flex_1().min_h_0().flex();
        let body = if sidebar_open > 0.0 {
            let width = self.settings.sidebar_width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
            body.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .h_full()
                    .w(px(width * sidebar_open))
                    .overflow_hidden()
                    .child(self.render_sidebar(window, cx).absolute().top_0().right_0()),
            )
        } else {
            body
        };
        root = root.child(
            body.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(content),
            ),
        );
        div().size_full().child(root)
    }

    fn prompt_move_rejected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder().map(Path::to_path_buf) else {
            return;
        };
        let rejected: Vec<_> = self
            .images
            .iter()
            .filter(|path| self.marks.get(path).flag == Flag::Reject)
            .cloned()
            .collect();
        if rejected.is_empty() {
            return;
        }

        let detail = display_path(&folder.join("_rejected"));
        let receiver = window.prompt(
            gpui_kit::PromptLevel::Warning,
            &format!("Move {} rejected photos to _rejected?", rejected.len()),
            Some(&detail),
            &["Move", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if let Ok(0) = receiver.await {
                this.update(cx, |this, cx| {
                    this.move_rejected(folder, rejected, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn move_rejected(
        &mut self,
        folder: std::path::PathBuf,
        rejected: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut moved = 0;
        let mut failed = 0;
        let mut mark_failed = 0;
        for (old, result) in move_files(&rejected, &folder.join("_rejected")) {
            match result {
                Ok(new) => {
                    moved += 1;
                    let mark_ok = self.marks.rename(&old, &new).is_ok();
                    let album_ok = self.albums.move_path(&old, &new).is_ok();
                    if !mark_ok || !album_ok {
                        mark_failed += 1;
                    }
                }
                Err(_) => failed += 1,
            }
        }
        self.open_folder(folder, None, cx);
        if failed == 0 && mark_failed == 0 {
            self.notify(Notification::success(format!(
                "Moved {moved} photos to _rejected"
            )));
        } else {
            let mut problems = Vec::new();
            if failed > 0 {
                problems.push(format!("{failed} files could not be moved"));
            }
            if mark_failed > 0 {
                problems.push(format!(
                    "{mark_failed} ratings or album entries could not be updated after moving"
                ));
            }
            self.notify(Notification::warning(problems.join("; ")));
        }
        cx.notify();
    }

    fn click_tile(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.images[index].clone();
        let anchor = self
            .select_anchor
            .as_ref()
            .and_then(|a| self.images.iter().position(|p| p == a));
        match anchor {
            Some(from) if modifiers.shift => {
                for i in visible_range(&self.visible, from, index) {
                    self.selected.insert(self.images[i].clone());
                }
            }
            // While anything is selected, a plain click toggles a tile instead of opening it.
            _ if modifiers.control || modifiers.shift || !self.selected.is_empty() => {
                if !self.selected.remove(&path) {
                    self.selected.insert(path.clone());
                }
                self.select_anchor = Some(path);
            }
            _ => return self.open_viewer(index, window, cx),
        }
        cx.notify();
    }

    pub(super) fn on_select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected
            .extend(self.visible.iter().map(|&i| self.images[i].clone()));
        self.select_anchor = self.visible.first().map(|&i| self.images[i].clone());
        cx.notify();
    }

    pub(super) fn on_clear_selection(
        &mut self,
        _: &ClearSelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected.clear();
        self.select_anchor = None;
        cx.notify();
    }

    fn render_grid_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cols: usize,
        tile_px: f32,
        thumb_px: f32,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let item_count = self.subdirs.len() + self.visible.len();
        let batch: Option<Vec<PathBuf>> = (self.selected.len() > 1).then(|| self.selected_paths());
        let mut rows = Vec::with_capacity(range.len());
        for row_index in range {
            let mut row = div().flex().gap(px(8.0)).px(px(10.0)).pb(px(8.0));
            for col in 0..cols {
                let item_index = row_index * cols + col;
                if item_index >= item_count {
                    break;
                }
                if item_index < self.subdirs.len() {
                    let path = self.subdirs[item_index].clone();
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let menu_view = cx.entity();
                    let menu_path = path.clone();
                    let pinned_now = self.settings.pinned_folders.contains(&path);
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("dir:{}", path.display())))
                            .w(px(tile_px))
                            .h(px(tile_px))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .rounded(px(8.0))
                            .bg(rgba(BAR_TINT))
                            .text_color(rgb(0xd4d4d8))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_folder(path.clone(), None, cx);
                                }),
                            )
                            .child(Icon::new(IconName::Folder).size(px(48.0)))
                            .child(
                                div()
                                    .max_w(px(thumb_px - 12.0))
                                    .text_size(px(13.0))
                                    .truncate()
                                    .child(name),
                            )
                            .context_menu(move |menu, window, _| {
                                let menu = menu.item(path_item(
                                    "Open",
                                    &menu_view,
                                    window,
                                    &menu_path,
                                    |this, p, _, cx| this.open_folder(p.to_path_buf(), None, cx),
                                ));
                                let pin_label = if pinned_now {
                                    "Unpin from sidebar"
                                } else {
                                    "Pin to sidebar"
                                };
                                let menu = menu.item(path_item(
                                    pin_label,
                                    &menu_view,
                                    window,
                                    &menu_path,
                                    |this, p, _, cx| this.toggle_pin(p.to_path_buf(), cx),
                                ));
                                path_items(menu, &menu_path)
                            }),
                    );
                } else {
                    let image_index = self.visible[item_index - self.subdirs.len()];
                    let path = self.images[image_index].clone();
                    self.request_thumb(path.clone(), cx);
                    let state = self.thumbs.get(&path).cloned();
                    let mark = self.marks.get(&path);
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let mut thumb = div()
                        .w(px(thumb_px))
                        .h(px(thumb_px))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.0))
                        .overflow_hidden()
                        .bg(rgb(0x27272a))
                        .text_color(rgb(0xa1a1aa));
                    thumb = match state {
                        Some(ThumbState::Ready(image)) => thumb.child(img(image).size_full()),
                        Some(ThumbState::Failed) => thumb.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(6.0))
                                .child("!")
                                .child(
                                    div()
                                        .max_w(px(thumb_px - 32.0))
                                        .text_size(px(12.0))
                                        .truncate()
                                        .child(name.clone()),
                                ),
                        ),
                        _ => thumb.child("Loading…"),
                    };

                    let mut badges = div()
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .flex()
                        .gap(px(4.0));
                    if mark.flag == Flag::Pick {
                        badges = badges.child(
                            Icon::new(IconName::Check)
                                .size(px(18.0))
                                .text_color(rgb(0x22c55e)),
                        );
                    }
                    if mark.flag == Flag::Reject {
                        badges = badges.child(
                            Icon::new(IconName::X)
                                .size(px(18.0))
                                .text_color(rgb(0xef4444)),
                        );
                    }

                    let selected = self.selected.contains(&path);
                    let mut thumb_box = div()
                        .relative()
                        .w(px(thumb_px))
                        .h(px(thumb_px))
                        .child(thumb)
                        .child(badges);
                    if is_video(&path) {
                        thumb_box = thumb_box.child(
                            div()
                                .absolute()
                                .top(px(6.0))
                                .left(px(6.0))
                                .px(px(4.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(rgb(0x111827))
                                .child(
                                    Icon::new(IconName::Play)
                                        .size(px(14.0))
                                        .text_color(rgb(0xe5e7eb)),
                                ),
                        );
                    }
                    if self.filter == Filter::Duplicates
                        && let Some(n) = self.duplicate_group.get(&path)
                    {
                        thumb_box = thumb_box.child(
                            div()
                                .absolute()
                                .top(px(6.0))
                                .left(px(6.0))
                                .px(px(6.0))
                                .rounded(px(4.0))
                                .bg(rgb(0x111827))
                                .text_color(rgb(0xe5e7eb))
                                .text_size(px(11.0))
                                .child(format!("#{n}")),
                        );
                    }
                    let mut tile = div()
                        .id(SharedString::from(format!("img:{}", path.display())))
                        .w(px(tile_px))
                        .h(px(tile_px))
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(rgba(BAR_TINT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.click_tile(image_index, event.modifiers, window, cx);
                            }),
                        )
                        .child(thumb_box);
                    if mark.stars > 0 {
                        tile = tile.child(
                            div()
                                .absolute()
                                .left(px(12.0))
                                .bottom(px(26.0))
                                .text_color(rgb(0xfacc15))
                                .text_size(px(13.0))
                                .child("★".repeat(mark.stars as usize)),
                        );
                    }
                    tile = tile.child(
                        div()
                            .absolute()
                            .left(px(8.0))
                            .right(px(8.0))
                            .bottom(px(8.0))
                            .h(px(20.0))
                            .flex()
                            .items_center()
                            .px(px(5.0))
                            .bg(rgb(0x111827))
                            .text_color(rgb(0xe5e7eb))
                            .text_size(px(11.0))
                            .truncate()
                            .child(name),
                    );
                    if selected {
                        tile = tile.child(
                            div()
                                .absolute()
                                .top(px(0.0))
                                .left(px(0.0))
                                .size_full()
                                .rounded(px(8.0))
                                .border_2()
                                .border_color(rgb(0x3b82f6)),
                        );
                    }
                    if mark.flag == Flag::Reject {
                        tile = tile.opacity(0.5);
                    }
                    let menu_view = cx.entity();
                    let menu_path = path.clone();
                    let editable = is_editable(&path);
                    let in_album = matches!(self.source, Some(Source::Album(_)));
                    let batch_paths = if selected { batch.clone() } else { None };
                    row = row.child(tile.context_menu(move |menu, window, cx| {
                        if let Some(paths) = &batch_paths {
                            return batch_menu(menu, &menu_view, paths, window, cx);
                        }
                        let rating_view = menu_view.clone();
                        let rating_path = menu_path.clone();
                        let menu = menu
                            .item(path_item(
                                "Open",
                                &menu_view,
                                window,
                                &menu_path,
                                |this, p, window, cx| {
                                    if let Some(i) = this.images.iter().position(|x| x == p) {
                                        this.open_viewer(i, window, cx);
                                    }
                                },
                            ))
                            .item(
                                path_item(
                                    "Edit",
                                    &menu_view,
                                    window,
                                    &menu_path,
                                    |this, p, window, cx| {
                                        if let Some(i) = this.images.iter().position(|x| x == p) {
                                            this.open_viewer(i, window, cx);
                                            this.enter_editor(cx);
                                        }
                                    },
                                )
                                .disabled(!editable),
                            )
                            .separator()
                            .item(
                                path_item(
                                    "Pick",
                                    &menu_view,
                                    window,
                                    &menu_path,
                                    |this, p, _, cx| {
                                        this.update_mark(p, |m| toggle_flag(m, Flag::Pick), cx);
                                    },
                                )
                                .checked(mark.flag == Flag::Pick),
                            )
                            .item(
                                path_item(
                                    "Reject",
                                    &menu_view,
                                    window,
                                    &menu_path,
                                    |this, p, _, cx| {
                                        this.update_mark(p, |m| toggle_flag(m, Flag::Reject), cx);
                                    },
                                )
                                .checked(mark.flag == Flag::Reject),
                            )
                            .submenu("Rating", window, cx, move |sub, window, _| {
                                (0..=5u8).fold(sub, |sub, stars| {
                                    let label = match stars {
                                        0 => "No rating".to_owned(),
                                        1 => "1 star".to_owned(),
                                        n => format!("{n} stars"),
                                    };
                                    sub.item(
                                        path_item(
                                            label,
                                            &rating_view,
                                            window,
                                            &rating_path,
                                            move |this, p, _, cx| {
                                                this.update_mark(p, |m| m.stars = stars, cx);
                                            },
                                        )
                                        .checked(mark.stars == stars),
                                    )
                                })
                            })
                            .separator();
                        let paths = std::slice::from_ref(&menu_path);
                        let menu = convert_submenu(menu, &menu_view, paths, window, cx);
                        let mut menu = menu.item(strip_item(&menu_view, window, paths));
                        if !is_video(&menu_path) {
                            menu = menu.item(wallpaper_item(&menu_view, window, &menu_path));
                        }
                        menu = album_submenu(menu, &menu_view, paths, window, cx);
                        if in_album {
                            menu = menu.item(path_item(
                                "Remove from album",
                                &menu_view,
                                window,
                                &menu_path,
                                |this, p, window, cx| {
                                    this.remove_from_album(vec![p.to_path_buf()], window, cx)
                                },
                            ));
                        }
                        let menu = menu.separator();
                        path_items(menu, &menu_path).separator().item(path_item(
                            "Move to Recycle Bin…",
                            &menu_view,
                            window,
                            &menu_path,
                            |this, p, window, cx| {
                                this.prompt_recycle(vec![p.to_path_buf()], window, cx)
                            },
                        ))
                    }));
                }
            }
            rows.push(row);
        }
        rows
    }
}

/// Images between `from` and `to` (inclusive) in on-screen order; just `to` when `from` is hidden.
fn visible_range(visible: &[usize], from: usize, to: usize) -> Vec<usize> {
    match (
        visible.iter().position(|&i| i == from),
        visible.iter().position(|&i| i == to),
    ) {
        (Some(a), Some(b)) => visible[a.min(b)..=a.max(b)].to_vec(),
        _ => vec![to],
    }
}

#[cfg(test)]
mod tests {
    use super::visible_range;

    #[test]
    fn visible_range_follows_screen_order() {
        assert_eq!(visible_range(&[5, 2, 9, 7], 2, 7), [2, 9, 7]);
        assert_eq!(visible_range(&[5, 2, 9, 7], 7, 2), [2, 9, 7]);
        assert_eq!(visible_range(&[5, 2, 9, 7], 4, 9), [9]);
    }
}
