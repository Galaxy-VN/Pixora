use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Selectable};
use gpui_kit::{
    AppContext, Bounds, Context, DevicePixels, Div, InteractiveElement, MouseButton, ParentElement,
    Pixels, Point, RenderImage, Size, Styled, Window, canvas, div, img, point, px, rgb, rgba, size,
};

use super::app::{BAR_TINT, DarkButtonExt, PixoraApp, SURFACE_TINT, Screen};
use super::scan::is_editable;
use super::thumbs::{decode_oriented, to_render_image};
use crate::edit::{Transform, apply, save_edited};

pub struct EditSession {
    path: PathBuf,
    base: Option<image::DynamicImage>,
    preview: Option<Arc<RenderImage>>,
    transform: Transform,
    crop_mode: bool,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    area: Bounds<Pixels>,
    saving: bool,
    error: Option<String>,
}

impl PixoraApp {
    pub(super) fn enter_editor(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_path() else {
            return;
        };
        if !is_editable(&path) {
            return;
        }
        self.pause();
        self.editor_generation = self.editor_generation.wrapping_add(1);
        let generation = self.editor_generation;
        self.screen = Screen::Editor(EditSession {
            path: path.clone(),
            base: None,
            preview: None,
            transform: Transform::default(),
            crop_mode: false,
            drag: None,
            area: Bounds::default(),
            saving: false,
            error: None,
        });
        self.title = format!(
            "Edit — {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        cx.notify();

        let task_path = path;
        let load_path = task_path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    decode_oriented(&load_path).map(|image| {
                        if image.width() > 2048 || image.height() > 2048 {
                            image.thumbnail(2048, 2048)
                        } else {
                            image
                        }
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                let old_preview = {
                    let Screen::Editor(session) = &mut this.screen else {
                        return;
                    };
                    if this.editor_generation != generation || session.path != task_path {
                        return;
                    }
                    match result {
                        Ok(base) => {
                            let transform = Transform {
                                crop: None,
                                ..session.transform
                            };
                            let preview = to_render_image(apply(base.clone(), &transform));
                            let old = session.preview.replace(preview);
                            session.base = Some(base);
                            old
                        }
                        Err(error) => {
                            session.error = Some(error.to_string());
                            None
                        }
                    }
                };
                if let Some(old) = old_preview {
                    this.queue_drop_image(old);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn render_editor(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Screen::Editor(session) = &self.screen else {
            return div().size_full();
        };
        let saving = session.saving;
        let crop_mode = session.crop_mode;
        let crop = session.transform.crop;
        let drag = session.drag;
        let preview = session.preview.clone();
        let has_base = session.base.is_some();
        let error = session.error.clone();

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
            Button::new("rotate-left")
                .icon(IconName::RotateCcw)
                .label("Rotate left")
                .ghost()
                .on_dark(cx)
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.rotate_edit(-1, cx))),
        );
        toolbar = toolbar.child(
            Button::new("rotate-right")
                .icon(IconName::RotateCw)
                .label("Rotate right")
                .ghost()
                .on_dark(cx)
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.rotate_edit(1, cx))),
        );
        toolbar = toolbar.child(
            Button::new("flip-h")
                .icon(IconName::FlipHorizontal2)
                .label("Flip H")
                .ghost()
                .on_dark(cx)
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.flip_edit(true, false, cx))),
        );
        toolbar = toolbar.child(
            Button::new("flip-v")
                .icon(IconName::FlipVertical2)
                .label("Flip V")
                .ghost()
                .on_dark(cx)
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.flip_edit(false, true, cx))),
        );
        toolbar = toolbar.child(
            Button::new("crop")
                .icon(IconName::Crop)
                .label("Crop")
                .ghost()
                .on_dark(cx)
                .selected(crop_mode)
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_crop(cx))),
        );
        toolbar = toolbar.child(
            Button::new("reset-edit")
                .icon(IconName::RotateCcw)
                .label("Reset")
                .ghost()
                .on_dark(cx)
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.reset_edit(cx))),
        );
        toolbar = toolbar.child(div().flex_1());
        toolbar = toolbar.child(
            Button::new("cancel-edit")
                .icon(IconName::X)
                .label("Cancel")
                .ghost()
                .on_dark(cx)
                .disabled(saving)
                .on_click(cx.listener(|this, _, _, cx| this.cancel_editor(cx))),
        );
        toolbar = toolbar.child(
            Button::new("save-copy")
                .icon(IconName::Check)
                .label(if saving { "Saving…" } else { "Save copy" })
                .primary()
                .disabled(saving || !has_base)
                .on_click(cx.listener(|this, _, _, cx| this.save_copy(cx))),
        );

        let area_cell = Rc::new(RefCell::new(session.area));
        let canvas_area = area_cell.clone();
        let entity = cx.entity();
        let bounds_canvas = canvas(
            move |bounds, _, app| {
                // The first layout pass reports the real area; re-render so the preview can fit it.
                if *canvas_area.borrow() != bounds {
                    *canvas_area.borrow_mut() = bounds;
                    let entity = entity.clone();
                    app.defer(move |app| {
                        entity.update(app, |this, cx| {
                            if let Screen::Editor(session) = &mut this.screen {
                                session.area = bounds;
                            }
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .size_full();
        let mut preview_area = div()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(bounds_canvas);

        let preview_size = preview
            .as_ref()
            .map(|preview| preview.size(0))
            .unwrap_or_default();
        if let Some(preview) = preview {
            let area = *area_cell.borrow();
            let fit = fit_rect(preview_size, area);
            let fit_local = Bounds {
                origin: point(fit.origin.x - area.origin.x, fit.origin.y - area.origin.y),
                size: fit.size,
            };
            preview_area = preview_area.child(
                img(preview)
                    .absolute()
                    .left(fit_local.origin.x)
                    .top(fit_local.origin.y)
                    .w(fit_local.size.width)
                    .h(fit_local.size.height),
            );
            let active_crop = drag.and_then(|(start, end)| crop_from_points(start, end, fit));
            if let Some(crop) = active_crop.or(crop) {
                preview_area = preview_area.child(crop_overlay(crop, fit_local, area.size));
            }

            let mouse_area = area_cell.clone();
            let up_area = area_cell.clone();
            preview_area = preview_area
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                        let Screen::Editor(session) = &mut this.screen else {
                            return;
                        };
                        if session.crop_mode && !session.saving {
                            session.area = *mouse_area.borrow();
                            session.drag = Some((event.position, event.position));
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_move(
                    cx.listener(|this, event: &gpui_kit::MouseMoveEvent, _, cx| {
                        if event.pressed_button != Some(MouseButton::Left) {
                            return;
                        }
                        let Screen::Editor(session) = &mut this.screen else {
                            return;
                        };
                        if let Some((start, _)) = session.drag {
                            session.drag = Some((start, event.position));
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let fit = fit_rect(preview_size, *up_area.borrow());
                        let Screen::Editor(session) = &mut this.screen else {
                            return;
                        };
                        if let Some((start, end)) = session.drag.take() {
                            // A click or a sub-1% drag keeps the current crop; Reset clears it.
                            if let Some(crop) = crop_from_points(start, end, fit)
                                .filter(|crop| crop[2] >= 0.01 && crop[3] >= 0.01)
                            {
                                session.transform.crop = Some(crop);
                            }
                            cx.notify();
                        }
                    }),
                );
        } else {
            preview_area = preview_area.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xa1a1aa))
                    .child(error.unwrap_or_else(|| "Loading editor…".into())),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgba(SURFACE_TINT))
            .child(toolbar)
            .child(preview_area)
    }

    fn rotate_edit(&mut self, delta: i8, cx: &mut Context<Self>) {
        let Screen::Editor(session) = &mut self.screen else {
            return;
        };
        if session.saving || session.base.is_none() {
            return;
        }
        session.transform.quarter_turns = match delta {
            -1 => (session.transform.quarter_turns + 3) % 4,
            _ => (session.transform.quarter_turns + 1) % 4,
        };
        session.transform.crop = None;
        session.drag = None;
        self.rebuild_preview(cx);
    }

    fn flip_edit(&mut self, horizontal: bool, vertical: bool, cx: &mut Context<Self>) {
        let Screen::Editor(session) = &mut self.screen else {
            return;
        };
        if session.saving || session.base.is_none() {
            return;
        }
        if horizontal {
            session.transform.flip_h = !session.transform.flip_h;
        }
        if vertical {
            session.transform.flip_v = !session.transform.flip_v;
        }
        session.transform.crop = None;
        session.drag = None;
        self.rebuild_preview(cx);
    }

    fn toggle_crop(&mut self, cx: &mut Context<Self>) {
        let Screen::Editor(session) = &mut self.screen else {
            return;
        };
        if !session.saving {
            session.crop_mode = !session.crop_mode;
            session.drag = None;
            cx.notify();
        }
    }

    fn reset_edit(&mut self, cx: &mut Context<Self>) {
        let Screen::Editor(session) = &mut self.screen else {
            return;
        };
        if session.saving || session.base.is_none() {
            return;
        }
        session.transform = Transform::default();
        session.crop_mode = false;
        session.drag = None;
        self.rebuild_preview(cx);
    }

    fn rebuild_preview(&mut self, cx: &mut Context<Self>) {
        let Screen::Editor(session) = &mut self.screen else {
            return;
        };
        let Some(base) = session.base.as_ref() else {
            return;
        };
        let transform = Transform {
            crop: None,
            ..session.transform
        };
        let preview = to_render_image(apply(base.clone(), &transform));
        if let Some(old) = session.preview.replace(preview) {
            self.queue_drop_image(old);
        }
        cx.notify();
    }

    pub(super) fn cancel_editor(&mut self, cx: &mut Context<Self>) {
        let previous = std::mem::replace(&mut self.screen, Screen::Viewer);
        if let Screen::Editor(session) = previous
            && let Some(preview) = session.preview
        {
            self.queue_drop_image(preview);
        }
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
        cx.notify();
    }

    pub(super) fn editor_is_saving(&self) -> bool {
        matches!(&self.screen, Screen::Editor(session) if session.saving)
    }

    fn save_copy(&mut self, cx: &mut Context<Self>) {
        let (path, transform) = match &self.screen {
            Screen::Editor(session) if !session.saving && session.base.is_some() => {
                (session.path.clone(), session.transform)
            }
            _ => return,
        };
        let generation = self.editor_generation;
        if let Screen::Editor(session) = &mut self.screen {
            session.saving = true;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { save_edited(&path, &transform) })
                .await;
            this.update(cx, |this, cx| {
                if this.editor_generation != generation {
                    return;
                }
                if let Screen::Editor(session) = &mut this.screen {
                    session.saving = false;
                }
                match result {
                    Ok(new_path) => {
                        let preview = if let Screen::Editor(session) = &mut this.screen {
                            session.preview.take()
                        } else {
                            None
                        };
                        if let Some(preview) = preview {
                            this.queue_drop_image(preview);
                        }
                        if let Some(parent) = new_path.parent() {
                            this.open_folder(parent.to_path_buf(), Some(new_path.clone()), cx);
                        }
                        this.notify(gpui_kit::component::notification::Notification::success(
                            format!(
                                "Saved {}",
                                new_path.file_name().unwrap_or_default().to_string_lossy()
                            ),
                        ));
                    }
                    Err(error) => {
                        this.notify(
                            gpui_kit::component::notification::Notification::error(
                                crate::app::short_error(&error.to_string()),
                            )
                            .title("Could not save the copy"),
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn fit_rect(image: Size<DevicePixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    let image_width = i32::from(image.width) as f32;
    let image_height = i32::from(image.height) as f32;
    let area_width = f32::from(area.size.width);
    let area_height = f32::from(area.size.height);
    if image_width <= 0.0 || image_height <= 0.0 || area_width <= 0.0 || area_height <= 0.0 {
        return Bounds::default();
    }
    let scale = (area_width / image_width)
        .min(area_height / image_height)
        .min(1.0);
    let width = image_width * scale;
    let height = image_height * scale;
    Bounds {
        origin: point(
            px(f32::from(area.origin.x) + (area_width - width) / 2.0),
            px(f32::from(area.origin.y) + (area_height - height) / 2.0),
        ),
        size: size(px(width), px(height)),
    }
}

fn normalized_point(point: Point<Pixels>, fit: Bounds<Pixels>) -> (f32, f32) {
    let width = f32::from(fit.size.width);
    let height = f32::from(fit.size.height);
    if width <= 0.0 || height <= 0.0 {
        return (0.0, 0.0);
    }
    (
        ((f32::from(point.x) - f32::from(fit.origin.x)) / width).clamp(0.0, 1.0),
        ((f32::from(point.y) - f32::from(fit.origin.y)) / height).clamp(0.0, 1.0),
    )
}

fn crop_from_points(
    start: Point<Pixels>,
    end: Point<Pixels>,
    fit: Bounds<Pixels>,
) -> Option<[f32; 4]> {
    let (x1, y1) = normalized_point(start, fit);
    let (x2, y2) = normalized_point(end, fit);
    let left = x1.min(x2);
    let top = y1.min(y2);
    Some([left, top, x1.max(x2) - left, y1.max(y2) - top])
}

fn crop_overlay(crop: [f32; 4], fit: Bounds<Pixels>, area: Size<Pixels>) -> Div {
    let left = fit.origin.x + fit.size.width * crop[0];
    let top = fit.origin.y + fit.size.height * crop[1];
    let width = fit.size.width * crop[2];
    let height = fit.size.height * crop[3];
    let right = left + width;
    let bottom = top + height;
    div()
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .w(area.width)
        .h(area.height)
        .child(
            div()
                .absolute()
                .left(fit.origin.x)
                .top(fit.origin.y)
                .w(fit.size.width)
                .h(top - fit.origin.y)
                .bg(rgb(0x000000))
                .opacity(0.5),
        )
        .child(
            div()
                .absolute()
                .left(fit.origin.x)
                .top(bottom)
                .w(fit.size.width)
                .h(fit.origin.y + fit.size.height - bottom)
                .bg(rgb(0x000000))
                .opacity(0.5),
        )
        .child(
            div()
                .absolute()
                .left(fit.origin.x)
                .top(top)
                .w(left - fit.origin.x)
                .h(height)
                .bg(rgb(0x000000))
                .opacity(0.5),
        )
        .child(
            div()
                .absolute()
                .left(right)
                .top(top)
                .w(fit.origin.x + fit.size.width - right)
                .h(height)
                .bg(rgb(0x000000))
                .opacity(0.5),
        )
        .child(
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .h(height)
                .border(px(2.0))
                .border_color(rgb(0xffffff)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_fit_does_not_upscale_small_images() {
        let bounds = fit_rect(
            size(DevicePixels::from(100), DevicePixels::from(50)),
            Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(1000.0), px(800.0)),
            },
        );
        assert_eq!(f32::from(bounds.size.width), 100.0);
        assert_eq!(f32::from(bounds.size.height), 50.0);
        assert_eq!(f32::from(bounds.origin.x), 450.0);
        assert_eq!(f32::from(bounds.origin.y), 375.0);
    }
}
