use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext, Axis, Context, Div, ElementId, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, div, px, rgb, rgba,
};

use super::app::{BAR_TINT, DarkButtonExt, PixoraApp, Smart, Source, display_path};
use super::gallery::{app_item, path_items};
use crate::catalog::{Criterion, MetaFilter, criterion_values};
use crate::scan::scan_folder;

#[derive(Clone)]
pub(super) struct SidebarResize;

impl Render for SidebarResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| display_path(path))
}

fn muted_line(text: &'static str) -> AnyElement {
    div()
        .px(px(8.0))
        .text_size(px(12.0))
        .text_color(rgb(0x71717a))
        .child(text)
        .into_any_element()
}

fn row(
    id: impl Into<ElementId>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let mut row = div()
        .id(id)
        .h(px(28.0))
        .px(px(8.0))
        .gap(px(8.0))
        .rounded(px(6.0))
        .text_size(px(13.0))
        .flex()
        .items_center()
        .hover(|s| s.bg(rgb(0x27272a)))
        .text_color(if active { rgb(0xfafafa) } else { rgb(0xd4d4d8) });
    if active {
        row = row.bg(rgb(0x3f3f46));
    }
    if let Some(icon) = icon {
        row = row.child(Icon::new(icon).size(px(16.0)));
    }
    row.child(div().flex_1().min_w_0().truncate().child(label.into()))
}

fn tree_rows<'a>(
    root: &'a Path,
    open: &HashSet<PathBuf>,
    children: &'a HashMap<PathBuf, Vec<PathBuf>>,
) -> Vec<(&'a Path, usize)> {
    fn walk<'a>(
        path: &'a Path,
        depth: usize,
        open: &HashSet<PathBuf>,
        children: &'a HashMap<PathBuf, Vec<PathBuf>>,
        out: &mut Vec<(&'a Path, usize)>,
    ) {
        out.push((path, depth));
        if open.contains(path)
            && let Some(subdirs) = children.get(path)
        {
            for subdir in subdirs {
                walk(subdir, depth + 1, open, children, out);
            }
        }
    }
    let mut rows = Vec::new();
    walk(root, 0, open, children, &mut rows);
    rows
}

impl PixoraApp {
    pub(super) fn render_sidebar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let width = self
            .settings
            .sidebar_width
            .clamp(crate::settings::SIDEBAR_MIN, crate::settings::SIDEBAR_MAX);
        let view = cx.entity();

        // Pinned
        let pinned: Vec<PathBuf> = self.settings.pinned_folders.clone();
        let mut pinned_rows: Vec<AnyElement> = Vec::new();
        for path in &pinned {
            let active = matches!(self.source.as_ref(), Some(Source::Folder(open)) if open == path);
            let click_path = path.clone();
            let menu_view = view.clone();
            let menu_path = path.clone();
            let menu_pin = path.clone();
            pinned_rows.push(
                row(
                    SharedString::from(format!("pin:{}", path.display())),
                    Some(IconName::Folder),
                    folder_name(path),
                    active,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_folder(click_path.clone(), None, cx);
                }))
                .context_menu(move |menu, window, _| {
                    let open = app_item("Open", &menu_view, window, {
                        let p = menu_path.clone();
                        move |this, _, cx| this.open_folder(p.clone(), None, cx)
                    });
                    let unpin = app_item("Unpin from sidebar", &menu_view, window, {
                        let p = menu_pin.clone();
                        move |this, _, cx| this.toggle_pin(p.clone(), cx)
                    });
                    path_items(menu.item(open).item(unpin).separator(), &menu_path)
                })
                .into_any_element(),
            );
        }
        if pinned_rows.is_empty() {
            pinned_rows.push(muted_line("Right-click a folder to pin it"));
        }
        let pinned_section = self.group("pinned", "Pinned", None, pinned_rows, cx);

        // Recent
        let recent: Vec<PathBuf> = self
            .settings
            .recent_folders
            .iter()
            .filter(|dir| !self.settings.pinned_folders.contains(dir))
            .cloned()
            .collect();
        let recent_section = if recent.is_empty() {
            None
        } else {
            let mut recent_rows: Vec<AnyElement> = Vec::new();
            for path in &recent {
                let active =
                    matches!(self.source.as_ref(), Some(Source::Folder(open)) if open == path);
                let click_path = path.clone();
                let menu_view = view.clone();
                let menu_path = path.clone();
                let menu_pin = path.clone();
                let menu_remove = path.clone();
                recent_rows.push(
                    row(
                        SharedString::from(format!("recent:{}", path.display())),
                        Some(IconName::Clock),
                        folder_name(path),
                        active,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_folder(click_path.clone(), None, cx);
                    }))
                    .context_menu(move |menu, window, _| {
                        let open = app_item("Open", &menu_view, window, {
                            let p = menu_path.clone();
                            move |this, _, cx| this.open_folder(p.clone(), None, cx)
                        });
                        let pin = app_item("Pin to sidebar", &menu_view, window, {
                            let p = menu_pin.clone();
                            move |this, _, cx| this.toggle_pin(p.clone(), cx)
                        });
                        let remove = app_item("Remove from Recent", &menu_view, window, {
                            let p = menu_remove.clone();
                            move |this, _, cx| {
                                this.settings.recent_folders.retain(|entry| entry != &p);
                                this.save_settings();
                                cx.notify();
                            }
                        });
                        path_items(
                            menu.item(open).item(pin).item(remove).separator(),
                            &menu_path,
                        )
                    })
                    .into_any_element(),
                );
            }
            Some(self.group("recent", "Recent", None, recent_rows, cx))
        };

        // Places
        let mut place_entries: Vec<(String, IconName, PathBuf)> = self
            .places
            .iter()
            .map(|(label, icon, path)| ((*label).to_owned(), *icon, path.clone()))
            .collect();
        // SAFETY: GetLogicalDrives takes no arguments and only reads the system drive mask.
        let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        for bit in 0..26 {
            if mask & (1 << bit) != 0 {
                let letter = (b'A' + bit as u8) as char;
                place_entries.push((
                    format!("{letter}:"),
                    IconName::HardDrive,
                    PathBuf::from(format!(r"\\?\{letter}:\")),
                ));
            }
        }
        let mut places_rows: Vec<AnyElement> = Vec::new();
        for (label, icon, path) in &place_entries {
            let active = matches!(self.source.as_ref(), Some(Source::Folder(open)) if open == path);
            let pinned_now = self.settings.pinned_folders.contains(path);
            let click_path = path.clone();
            let menu_view = view.clone();
            let menu_path = path.clone();
            let menu_pin = path.clone();
            places_rows.push(
                row(
                    SharedString::from(format!("place:{}", path.display())),
                    Some(*icon),
                    label.clone(),
                    active,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_folder(click_path.clone(), None, cx);
                }))
                .context_menu(move |menu, window, _| {
                    let open = app_item("Open", &menu_view, window, {
                        let p = menu_path.clone();
                        move |this, _, cx| this.open_folder(p.clone(), None, cx)
                    });
                    let pin_label = if pinned_now {
                        "Unpin from sidebar"
                    } else {
                        "Pin to sidebar"
                    };
                    let pin = app_item(pin_label, &menu_view, window, {
                        let p = menu_pin.clone();
                        move |this, _, cx| this.toggle_pin(p.clone(), cx)
                    });
                    path_items(menu.item(open).item(pin).separator(), &menu_path)
                })
                .into_any_element(),
            );
        }
        let places_section = self.group("places", "Places", None, places_rows, cx);

        // Smart albums
        let mut smart_rows: Vec<AnyElement> = Vec::new();
        for smart in Smart::ALL {
            let icon = match smart {
                Smart::Picked => IconName::Check,
                Smart::FourStars | Smart::FiveStars => IconName::Star,
            };
            let active = self.source == Some(Source::Smart(smart));
            smart_rows.push(
                row(
                    SharedString::from(format!("smart:{}", smart.label())),
                    Some(icon),
                    smart.label(),
                    active,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_source(Source::Smart(smart), None, cx);
                }))
                .into_any_element(),
            );
        }
        let smart_section = self.group("smart", "Smart albums", None, smart_rows, cx);

        // Albums
        let albums: Vec<(String, usize)> = self
            .albums
            .list()
            .iter()
            .map(|album| (album.name.clone(), album.paths.len()))
            .collect();
        let mut album_rows: Vec<AnyElement> = Vec::new();
        for (name, count) in &albums {
            let active = matches!(self.source.as_ref(), Some(Source::Album(open)) if open == name);
            let click_name = name.clone();
            let menu_view = view.clone();
            let menu_name = name.clone();
            let rename_name = name.clone();
            let delete_name = name.clone();
            album_rows.push(
                row(
                    SharedString::from(format!("album:{name}")),
                    Some(IconName::Images),
                    name.clone(),
                    active,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_source(Source::Album(click_name.clone()), None, cx);
                }))
                .context_menu(move |menu, window, _| {
                    let open = app_item("Open", &menu_view, window, {
                        let n = menu_name.clone();
                        move |this, _, cx| this.open_source(Source::Album(n.clone()), None, cx)
                    });
                    let rename = app_item("Rename…", &menu_view, window, {
                        let n = rename_name.clone();
                        move |this, window, cx| {
                            this.prompt_album_name(Some(n.clone()), Vec::new(), window, cx)
                        }
                    });
                    let delete = app_item("Delete…", &menu_view, window, {
                        let n = delete_name.clone();
                        move |this, window, cx| this.prompt_delete_album(n.clone(), window, cx)
                    });
                    menu.item(open).item(rename).item(delete)
                })
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(rgb(0x71717a))
                        .child(count.to_string()),
                )
                .into_any_element(),
            );
        }
        if album_rows.is_empty() {
            album_rows.push(muted_line("Right-click photos to add them to an album"));
        }
        let new_album = Button::new("album-new")
            .icon(IconName::Plus)
            .tooltip("New album…")
            .ghost()
            .xsmall()
            .on_dark(cx)
            .on_click(cx.listener(|this, _, window, cx| {
                this.prompt_album_name(None, Vec::new(), window, cx);
            }))
            .into_any_element();
        let albums_section = self.group("albums", "Albums", Some(new_album), album_rows, cx);

        // Folders tree
        let folders_section = self.tree_root.clone().map(|root| {
            let entries: Vec<(PathBuf, usize)> =
                tree_rows(&root, &self.tree_open, &self.tree_children)
                    .into_iter()
                    .map(|(path, depth)| (path.to_path_buf(), depth))
                    .collect();
            let mut tree_elements: Vec<AnyElement> = Vec::new();
            for (ix, (path, depth)) in entries.into_iter().enumerate() {
                let active =
                    matches!(self.source.as_ref(), Some(Source::Folder(open)) if *open == path);
                let leaf = self
                    .tree_children
                    .get(&path)
                    .is_some_and(|children| children.is_empty());
                let expanded = self.tree_open.contains(&path);
                let pinned_now = self.settings.pinned_folders.contains(&path);
                let caret_dir = path.clone();
                let click_path = path.clone();
                let menu_view = view.clone();
                let menu_path = path.clone();
                let menu_pin = path.clone();
                let mut tree_row = div()
                    .id(SharedString::from(format!("tree:{}", path.display())))
                    .h(px(28.0))
                    .pl(px(8.0 + depth as f32 * 14.0))
                    .pr(px(8.0))
                    .gap(px(4.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .hover(|s| s.bg(rgb(0x27272a)))
                    .text_color(if active { rgb(0xfafafa) } else { rgb(0xd4d4d8) });
                if active {
                    tree_row = tree_row.bg(rgb(0x3f3f46));
                }
                let caret = if leaf {
                    div().w(px(16.0)).into_any_element()
                } else {
                    div()
                        .id(("tree-caret", ix))
                        .w(px(16.0))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_tree(caret_dir.clone(), cx);
                        }))
                        .child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.0)),
                        )
                        .into_any_element()
                };
                tree_elements.push(
                    tree_row
                        .child(caret)
                        .child(Icon::new(IconName::Folder).size(px(16.0)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(folder_name(&path)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_folder(click_path.clone(), None, cx);
                        }))
                        .context_menu(move |menu, window, _| {
                            let open = app_item("Open", &menu_view, window, {
                                let p = menu_path.clone();
                                move |this, _, cx| this.open_folder(p.clone(), None, cx)
                            });
                            let pin_label = if pinned_now {
                                "Unpin from sidebar"
                            } else {
                                "Pin to sidebar"
                            };
                            let pin = app_item(pin_label, &menu_view, window, {
                                let p = menu_pin.clone();
                                move |this, _, cx| this.toggle_pin(p.clone(), cx)
                            });
                            path_items(menu.item(open).item(pin).separator(), &menu_path)
                        })
                        .into_any_element(),
                );
            }
            self.group("folders", "Folders", None, tree_elements, cx)
        });

        // Filters
        let filters_section = if self.images.is_empty() {
            None
        } else {
            if self.facets.is_none() {
                self.facets = Some(
                    Criterion::ALL
                        .into_iter()
                        .map(|c| (c, criterion_values(c, &self.images, &self.meta)))
                        .collect(),
                );
            }
            let facets = self.facets.clone().unwrap_or_default();
            let meta_loading = self.meta_loading;
            let meta_filter = self.meta_filter.clone();
            let mut filter_rows: Vec<AnyElement> = Vec::new();
            for (c, values) in facets {
                filter_rows.push(
                    div()
                        .px(px(8.0))
                        .pt(px(6.0))
                        .text_size(px(11.0))
                        .text_color(rgb(0x71717a))
                        .child(c.label())
                        .into_any_element(),
                );
                if meta_loading && c != Criterion::Format {
                    filter_rows.push(muted_line("Reading metadata…"));
                } else if values.is_empty() {
                    filter_rows.push(muted_line("No data"));
                } else {
                    for (value, count) in values {
                        let active = meta_filter.get(c) == Some(value.as_str());
                        let chosen = value.clone();
                        filter_rows.push(
                            row(
                                SharedString::from(format!("facet:{}:{value}", c.label())),
                                None,
                                value,
                                active,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if active {
                                    this.meta_filter.set(c, None);
                                } else {
                                    this.meta_filter.set(c, Some(chosen.clone()));
                                }
                                this.apply_filters();
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0x71717a))
                                    .child(count.to_string()),
                            )
                            .into_any_element(),
                        );
                    }
                }
            }
            let clear = if meta_filter.active_count() > 0 {
                Some(
                    Button::new("filters-clear")
                        .label("Clear")
                        .ghost()
                        .xsmall()
                        .on_dark(cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.meta_filter = MetaFilter::default();
                            this.apply_filters();
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            } else {
                None
            };
            Some(self.group("filters", "Filters", clear, filter_rows, cx))
        };

        let mut scroll = div()
            .id("sidebar-scroll")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(8.0))
            .overflow_y_scrollbar()
            .child(pinned_section);
        if let Some(recent) = recent_section {
            scroll = scroll.child(recent);
        }
        scroll = scroll
            .child(places_section)
            .child(smart_section)
            .child(albums_section);
        if let Some(folders) = folders_section {
            scroll = scroll.child(folders);
        }
        if let Some(filters) = filters_section {
            scroll = scroll.child(filters);
        }

        div()
            .id("sidebar")
            .relative()
            .flex_shrink_0()
            .h_full()
            .w(px(width))
            .flex()
            .flex_col()
            .bg(rgba(BAR_TINT))
            .border_r(px(1.0))
            .border_color(rgb(0x27272a))
            .child(scroll)
            .child(
                resize_handle::<SidebarResize, SidebarResize>("sidebar-resize", Axis::Horizontal)
                    .inside(HandleEdge::Trailing)
                    .on_drag(SidebarResize, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
    }

    fn group(
        &mut self,
        key: &'static str,
        title: &str,
        trailing: Option<AnyElement>,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = !self.sidebar_closed.contains(key);
        let header = div()
            .h(px(24.0))
            .px(px(8.0))
            .gap(px(6.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(0xa1a1aa))
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-group:{key}")))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x27272a)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.sidebar_closed.remove(key) {
                            this.sidebar_closed.insert(key);
                        }
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(12.0)),
                    )
                    .child(title.to_owned()),
            );
        let header = match trailing {
            Some(trailing) => header.child(trailing),
            None => header,
        };
        let mut section = div().flex().flex_col().gap(px(2.0)).child(header);
        if open {
            section = section.children(rows);
        }
        section
    }

    pub(super) fn toggle_pin(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let dir = dir.canonicalize().unwrap_or(dir);
        if let Some(index) = self
            .settings
            .pinned_folders
            .iter()
            .position(|entry| *entry == dir)
        {
            self.settings.pinned_folders.remove(index);
        } else {
            self.settings.pinned_folders.push(dir);
        }
        self.save_settings();
        cx.notify();
    }

    fn toggle_tree(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if !self.tree_open.remove(&dir) {
            self.tree_open.insert(dir.clone());
            self.tree_children.entry(dir).or_insert_with_key(|dir| {
                scan_folder(dir)
                    .map(|(subdirs, _)| subdirs)
                    .unwrap_or_default()
            });
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::tree_rows;
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};

    #[test]
    fn tree_rows_lists_root_then_open_children_only() {
        let root = Path::new("root");
        let a = PathBuf::from("root/a");
        let b = PathBuf::from("root/b");
        let a1 = PathBuf::from("root/a/a1");
        let b1 = PathBuf::from("root/b/b1");
        let mut open = HashSet::new();
        open.insert(PathBuf::from("root"));
        open.insert(a.clone());
        let mut children = HashMap::new();
        children.insert(PathBuf::from("root"), vec![a.clone(), b.clone()]);
        children.insert(a.clone(), vec![a1.clone()]);
        children.insert(b.clone(), vec![b1.clone()]);

        let rows = tree_rows(root, &open, &children);
        assert_eq!(
            rows,
            vec![
                (Path::new("root"), 0),
                (a.as_path(), 1),
                (a1.as_path(), 2),
                (b.as_path(), 1),
            ]
        );
    }
}
