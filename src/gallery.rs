use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable, Icon, Selectable};
use gpui_kit::{
    Context, Div, InteractiveElement, MouseButton, ParentElement, Styled, Window, div, img, px,
    rgb, rgba, uniform_list,
};

use super::app::{
    BAR_TINT, DarkButtonExt, Filter, PixoraApp, SURFACE_TINT, ThumbState, display_path,
};
use super::marks::Flag;
use super::scan::move_files;

const TILE: f32 = 208.0;
const THUMB_SIZE: f32 = 192.0;

impl PixoraApp {
    pub(crate) fn render_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let up = self
            .folder
            .as_ref()
            .and_then(|folder| folder.parent())
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(PathBuf::from);
        let folder_label = self
            .folder
            .as_ref()
            .map(|folder| display_path(folder))
            .unwrap_or_else(|| "No folder open".into());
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

        for (filter, name, count) in [
            (Filter::All, "All", self.images.len()),
            (Filter::Picked, "Picked", picked),
            (Filter::Rejected, "Rejected", rejected),
            (Filter::Unflagged, "Unflagged", unflagged),
        ] {
            toolbar = toolbar.child(
                Button::new(format!("filter-{name}"))
                    .label(format!("{name} {count}"))
                    .ghost()
                    .on_dark(cx)
                    .selected(self.filter == filter)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = filter;
                        this.recompute_visible();
                        cx.notify();
                    })),
            );
        }
        toolbar = toolbar.child(
            Button::new("move-rejected")
                .icon(IconName::Ban)
                .label("Move rejected")
                .ghost()
                .on_dark(cx)
                .disabled(rejected == 0)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.prompt_move_rejected(window, cx);
                })),
        );

        let item_count = self.subdirs.len() + self.visible.len();
        if self.folder.is_none() || item_count == 0 {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(rgba(SURFACE_TINT))
                .child(toolbar)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(12.0))
                        .text_color(rgb(0xa1a1aa))
                        .child("No photos here")
                        .child(
                            Button::new("empty-open")
                                .icon(IconName::FolderOpen)
                                .label("Open folder")
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                        ),
                );
        }

        let cols = (f32::from(window.viewport_size().width) / TILE) as usize;
        let cols = cols.max(1);
        let rows = item_count.div_ceil(cols);
        let grid = uniform_list(
            "grid",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                this.render_grid_rows(range, cols, cx)
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgba(SURFACE_TINT))
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(grid.size_full()))
    }

    fn prompt_move_rejected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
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
                    if self.marks.rename(&old, &new).is_err() {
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
                    "{mark_failed} ratings could not be saved after moving"
                ));
            }
            self.notify(Notification::warning(problems.join("; ")));
        }
        cx.notify();
    }

    fn render_grid_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cols: usize,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let item_count = self.subdirs.len() + self.visible.len();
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
                    row = row.child(
                        div()
                            .w(px(TILE))
                            .h(px(TILE))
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
                                    .max_w(px(180.0))
                                    .text_size(px(13.0))
                                    .truncate()
                                    .child(name),
                            ),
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
                        .w(px(THUMB_SIZE))
                        .h(px(THUMB_SIZE))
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
                                        .max_w(px(160.0))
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

                    let mut tile = div()
                        .w(px(TILE))
                        .h(px(TILE))
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(rgba(BAR_TINT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.open_viewer(image_index, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .relative()
                                .w(px(THUMB_SIZE))
                                .h(px(THUMB_SIZE))
                                .child(thumb)
                                .child(badges),
                        );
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
                    if mark.flag == Flag::Reject {
                        tile = tile.opacity(0.5);
                    }
                    row = row.child(tile);
                }
            }
            rows.push(row);
        }
        rows
    }
}
