//! A draggable overlay thumb follows the same offset as wheel and key navigation.
//! The decoration is positioned after GPUI measures the visible viewport.
use std::ops::Range;

use gpui::{
    AnyElement, App, Bounds, Context, MouseButton, MouseMoveEvent, Pixels, Point, ScrollHandle,
    UniformListDecoration, UniformListScrollHandle, WeakEntity, Window, div, point, prelude::*, px,
};

use super::{
    Desk,
    theme::{CONTROL, MUTED, Theme},
};

pub(super) struct ScrollDrag {
    scroll: ScrollHandle,
    origin: f32,
    travel: f32,
    extent: f32,
}

impl ScrollDrag {
    fn jump(&self, pointer: f32) {
        let ratio = ((pointer - self.origin) / self.travel).clamp(0., 1.);
        self.scroll
            .set_offset(point(px(0.), px(-self.extent * ratio)));
    }
}

impl Desk {
    pub(super) fn drag_list(
        &mut self,
        ev: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = &self.scroll_drag
            && ev.dragging()
        {
            drag.jump(ev.position.y.into());
            cx.notify();
        }
    }
}

pub(super) struct Scrollbar {
    theme: Theme,
    view: WeakEntity<Desk>,
    scroll: ScrollHandle,
}

impl Scrollbar {
    pub(super) fn new(theme: Theme, handle: &UniformListScrollHandle, cx: &Context<Desk>) -> Self {
        Self {
            theme,
            view: cx.weak_entity(),
            scroll: handle.0.borrow().base_handle.clone(),
        }
    }
}

impl UniformListDecoration for Scrollbar {
    fn compute(
        &self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        offset: Point<Pixels>,
        item: Pixels,
        count: usize,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let height = f32::from(bounds.size.height);
        let total = f32::from(item) * count as f32;
        let extent = total - height;
        if extent < 1. || height <= 28. {
            return div().into_any_element();
        }
        let track = height - 4.;
        let length = (track * height / total).max(24.);
        let travel = track - length;
        let top = (-f32::from(offset.y) / extent).clamp(0., 1.) * travel;
        let origin = f32::from(bounds.origin.y - offset.y) + 2.;
        let view = self.view.clone();
        let scroll = self.scroll.clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .right(px(0.))
                    .top(px(2.) - offset.y)
                    .w(px(12.))
                    .h(px(track))
                    .occlude()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                        let pointer = f32::from(ev.position.y);
                        let grab = pointer - origin - top;
                        let anchor = if (0. ..=length).contains(&grab) {
                            grab
                        } else {
                            length / 2.
                        };
                        let drag = ScrollDrag {
                            scroll: scroll.clone(),
                            origin: origin + anchor,
                            travel,
                            extent,
                        };
                        let _ = view.update(cx, |app, cx| {
                            drag.jump(pointer);
                            app.scroll_drag = Some(drag);
                            cx.stop_propagation();
                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .absolute()
                            .right(px(3.))
                            .top(px(top))
                            .w(px(5.))
                            .h(px(length))
                            .rounded_full()
                            .bg(self.theme.paint(CONTROL))
                            .hover(|d| d.bg(self.theme.paint(MUTED))),
                    ),
            )
            .into_any_element()
    }
}
