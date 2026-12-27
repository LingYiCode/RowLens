//! In-place walkthrough. The prompt reads the actual control bounds during
//! prepaint. Its own position never contributes to the workspace layout.
use super::{Desk, dialogs::Dialog, icons as i, style::*};
use gpui::{
    Bounds, Context, Div, Entity, FocusHandle, FontWeight, Pixels, Size, Stateful, WeakEntity,
    Window, canvas, container_query, div, prelude::*, px,
};
use std::{cell::Cell, rc::Rc};

pub(super) const PRICE: usize = 5;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    #[default]
    Off,
    Sample,
    Order,
    Line,
    Compare,
    Difference,
    Price,
    Complete,
}

impl Step {
    fn copy(self) -> (&'static str, &'static str) {
        match self {
            Self::Sample => (
                "1 / 6   试一笔订单",
                "点「载入示例」练习。\n无需管理员权限，原表不变。",
            ),
            Self::Order => ("2 / 6   订单号", "勾选「订单号」，匹配同一订单。"),
            Self::Line => ("3 / 6   明细编号", "用「明细编号」区分商品。"),
            Self::Compare => ("4 / 6   开始对账", "按两列匹配，核对其余字段。"),
            Self::Difference => ("5 / 6   筛选修改", "点「修改」，只看改动过的记录。"),
            Self::Price => ("6 / 6   核对单价", "点「单价」，对照两张表中的原值。"),
            Self::Off | Self::Complete => ("", ""),
        }
    }
}

#[derive(Default)]
pub(super) struct Guide {
    pub step: Step,
    target: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub painted: Rc<Cell<Step>>,
    pub previous_focus: Option<FocusHandle>,
    // A replay temporarily renders another Desk in this window. The original
    // keeps its exact result, navigation state and temporary workspace.
    pub practice: Option<Entity<Desk>>,
    owner: Option<WeakEntity<Desk>>,
}

impl Guide {
    pub fn showing(&self) -> bool {
        !matches!(self.step, Step::Off | Step::Complete)
    }

    pub fn is_practice(&self) -> bool {
        self.owner.is_some()
    }

    pub fn mark(&self, step: Step, control: Stateful<Div>) -> Stateful<Div> {
        if self.step != step {
            return control;
        }
        let target = self.target.clone();
        control.relative().child(
            canvas(
                move |bounds, window, _| {
                    let visible = bounds.intersect(&window.content_mask().bounds);
                    if visible.size.height + px(1.) >= bounds.size.height
                        && visible.size.height > px(0.)
                    {
                        target.set(Some(visible));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
}

impl Desk {
    pub(super) fn start_guide(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some()
            || self.native_dialog
            || self.guide.practice.is_some()
            || self.dialog.is_some() && !matches!(self.dialog, Some(Dialog::Shortcuts))
        {
            return;
        }
        if self.dialog.is_none() {
            self.guide.previous_focus = w.focused(cx);
        }
        self.dialog = None;
        self.notice = None;
        if !self.guide.is_practice() && self.sources.iter().any(Option::is_some) {
            let owner = cx.weak_entity();
            self.guide.practice = Some(cx.new(|cx| {
                let mut lesson = Desk::new(self.preferences.clone(), w, cx);
                lesson.guide.owner = Some(owner);
                lesson.guide.step = Step::Sample;
                lesson
            }));
        } else {
            self.focus.focus(w, cx);
            if self.guide.is_practice() {
                self.reset(cx);
            }
            self.guide.step = Step::Sample;
        }
        cx.notify();
    }

    pub(super) fn close_window(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.guide.practice.is_some() {
            self.return_from_practice(w, cx);
            false
        } else {
            self.may_close(w, cx)
        }
    }

    fn return_from_practice(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(lesson) = self.guide.practice.take() else {
            return;
        };
        if lesson.read(cx).job.is_some() {
            lesson.update(cx, |v, cx| v.cancel(cx));
            self.guide.practice = Some(lesson);
            cx.on_next_frame(w, Self::return_from_practice);
            w.request_animation_frame();
            return;
        }
        let files = lesson.update(cx, |v, _| {
            (v.review.take().map(|r| r.comparison), v.sample.take())
        });
        cx.background_executor()
            .spawn(async move { drop(files) })
            .detach();
        let restore = self
            .guide
            .previous_focus
            .take()
            .unwrap_or_else(|| self.focus.clone());
        restore.focus(w, cx);
        cx.notify();
    }

    pub(super) fn leave_guide(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(owner) = self.guide.owner.clone() {
            w.defer(cx, move |w, cx| {
                let _ = owner.update(cx, |v, cx| v.return_from_practice(w, cx));
            });
            return;
        }
        self.discard_guide(cx);
        self.focus.focus(w, cx);
    }

    // Manual file selection and drops take priority over a first-run hint.
    pub(super) fn discard_guide(&mut self, cx: &mut Context<Self>) {
        if self.guide.step == Step::Off || self.guide.is_practice() {
            return;
        }
        self.guide.step = Step::Off;
        if !self.preferences.values.get().guide_seen {
            self.preferences.update(|p| p.guide_seen = true);
            let save = self.preferences.save(cx);
            cx.spawn(async move |desk, cx| {
                if !save.await {
                    let _ = desk.update(cx, |v, cx| {
                        v.notice(i::CIRCLE_ALERT, "无法保存偏好，引导仅本次关闭", None, cx);
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn guide_key(
        &mut self,
        key: &str,
        cmd: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.guide.showing() || self.dialog.is_some() || self.native_dialog {
            return false;
        }
        if key == "escape" {
            self.leave_guide(w, cx);
            return true;
        }
        if self.job.is_some() || cmd || !self.focus.is_focused(w) || key != "enter" {
            return false;
        }
        self.advance_guide(self.guide.step, w, cx);
        true
    }

    fn advance_guide(&mut self, expected: Step, w: &mut Window, cx: &mut Context<Self>) {
        if self.guide.step != expected || self.job.is_some() || self.dialog.is_some() {
            return;
        }
        if self.guide.painted.get() != expected {
            return self.reveal_target(w, cx);
        }
        self.focus.focus(w, cx);
        match expected {
            Step::Sample => self.open_sample(false, cx),
            Step::Order => self.toggle(0, cx),
            Step::Line => self.toggle(1, cx),
            Step::Compare => self.compare(cx),
            Step::Difference => self.filter(Some(reconcile::Kind::Changed), cx),
            Step::Price => self.open_field(PRICE, w, cx),
            _ => (),
        }
    }

    fn reveal_target(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.guide.step {
            Step::Order | Step::Line => {
                self.clear_filter(w, cx);
                self.reveal_column(usize::from(self.guide.step == Step::Line));
            }
            Step::Price => {
                if self.fields_open() {
                    self.close_fields(w, cx);
                }
                if self.lookup_mode().is_some() {
                    self.close_lookup(w, cx);
                }
                if let Some(r) = &mut self.review {
                    if !r.rows.is_empty() {
                        r.select(0);
                    }
                    r.fields
                        .scroll
                        .scroll_to_item(PRICE, gpui::ScrollStrategy::Center);
                }
            }
            _ => (),
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn guide_hint(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ui = self.theme;
        let step = self.guide.step;
        let target = self.guide.target.clone();
        let (title, text) = step.copy();
        let exit = if self.guide.is_practice() {
            "返回"
        } else {
            "跳过"
        };
        let card = col()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .rounded(px(12.))
            .shadow_lg()
            .border_1()
            .border_color(ui.paint(GREEN))
            .bg(ui.paint(PAPER))
            .px(px(12.))
            .justify_center()
            .gap(px(3.))
            .occlude()
            .child(
                row()
                    .justify_between()
                    .child(ui.text(title, 14., GREEN).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        ui.ghost("skip-guide")
                            .h(px(28.))
                            .px(px(4.))
                            .child(exit)
                            .child(ui.keycap("Esc"))
                            .on_click(cx.listener(|v, _, w, cx| v.leave_guide(w, cx))),
                    ),
            )
            .child(ui.text(text, 13., TEXT));
        let painted = self.guide.painted.clone();
        let advance = cx.listener(move |v, _, w, cx| v.advance_guide(step, w, cx));
        let reveal = cx.listener(|v, _, w, cx| v.reveal_target(w, cx));
        let leave = cx.listener(|v, _, w, cx| v.leave_guide(w, cx));
        container_query(move |size, _, _| {
            let Some(anchor) = target.take() else {
                painted.set(Step::Off);
                return div().absolute().left(px(275.)).top(px(9.)).child(
                    row()
                        .occlude()
                        .bg(ui.paint(PAPER))
                        .rounded(px(10.))
                        .p(px(4.))
                        .child(
                            ui.button("guide-reveal")
                                .child(ui.icon(i::SEARCH, 16.))
                                .child("回到引导")
                                .on_click(reveal),
                        )
                        .child(ui.ghost("guide-exit").child(exit).on_click(leave)),
                );
            };
            painted.set(step);
            let pos = placement(size, anchor, step);
            let x = anchor.origin.x - px(5.);
            let y = anchor.origin.y - px(5.);
            let right = anchor.right() + px(5.);
            let bottom = anchor.bottom() + px(5.);
            let mask = gpui::rgba(if ui == Theme::Light {
                0x0d30272a
            } else {
                0x02060955
            });
            let shade = |left, top, width, height| {
                div()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(width)
                    .h(height)
                    .bg(mask)
            };
            // Non-occluding paint only. Clicks, drag-and-drop and hover
            // events are still handled by the controls underneath.
            div()
                .relative()
                .size_full()
                .child(shade(px(0.), px(0.), size.width, y))
                .child(shade(px(0.), bottom, size.width, size.height - bottom))
                .child(shade(px(0.), y, x, bottom - y))
                .child(shade(right, y, size.width - right, bottom - y))
                .child(
                    div()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(right - x)
                        .h(bottom - y)
                        .border_2()
                        .border_color(ui.paint(GREEN))
                        .rounded(px(12.)),
                )
                .child(
                    card.absolute()
                        .w(px(pos.width))
                        .top(px(pos.y))
                        .left(px(pos.x)),
                )
                .child(
                    ui.clickable("guide-target")
                        .occlude()
                        .hover(|s| s.shadow(ui.focus_ring(GREEN)))
                        .active(|s| s.bg(ui.paint(PRESS)))
                        .on_click(advance)
                        .absolute()
                        .left(px(pos.tip_x - 11.))
                        .top(px(pos.tip_y - 11.))
                        .size(px(22.))
                        .justify_center()
                        .rounded_full()
                        .bg(ui.paint(PAPER))
                        .border_1()
                        .border_color(ui.paint(GREEN))
                        .child(ui.icon(pos.arrow, 15.).text_color(ui.paint(GREEN))),
                )
        })
        .absolute()
        .inset_0()
    }
}

const WIDTH: f32 = 270.;
const HEIGHT: f32 = 82.;
const GAP: f32 = 20.;

struct Placement {
    width: f32,
    x: f32,
    y: f32,
    tip_x: f32,
    tip_y: f32,
    arrow: &'static [u8],
}

fn placement(size: Size<Pixels>, target: Bounds<Pixels>, step: Step) -> Placement {
    let left = f32::from(target.origin.x);
    let top = f32::from(target.origin.y);
    let right = f32::from(target.right());
    let bottom = f32::from(target.bottom());
    let center = (top + bottom) / 2.;
    let view_width = f32::from(size.width);
    let view_height = f32::from(size.height);
    let width = if matches!(step, Step::Order | Step::Line) {
        (view_width - right - GAP - 18.).clamp(206., WIDTH)
    } else {
        WIDTH
    };
    let (x, y, arrow) = match step {
        Step::Sample => (left - GAP - width, center - HEIGHT / 2., i::ARROW_RIGHT),
        Step::Price => (
            left - GAP - width,
            (center - HEIGHT / 2.).min(view_height - HEIGHT - 63.),
            i::ARROW_RIGHT,
        ),
        Step::Compare => (right - width, top - HEIGHT - GAP, i::ARROW_DOWN),
        Step::Order | Step::Line => (right + GAP, top, i::ARROW_LEFT),
        _ => (left + 4., bottom + GAP, i::ARROW_UP),
    };
    let x = x.clamp(8., (view_width - width - 8.).max(8.));
    let y = y.clamp(8., (view_height - HEIGHT - 8.).max(8.));
    let (tip_x, tip_y) = match step {
        Step::Sample | Step::Price => (x + width, center.clamp(y + 17., y + HEIGHT - 17.)),
        Step::Order | Step::Line => (x, center),
        Step::Compare => ((left + right) / 2., y + HEIGHT),
        _ => ((left + right) / 2., y),
    };
    Placement {
        width,
        x,
        y,
        tip_x,
        tip_y,
        arrow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn prompts_clear_the_live_control_and_fit_the_minimum_window() {
        let viewport = size(px(840.), px(570.));
        for (step, x, y, width, height) in [
            (Step::Sample, 708., 438., 100., 34.),
            (Step::Order, 19., 233., 558., 36.),
            (Step::Line, 19., 269., 558., 36.),
            (Step::Compare, 706., 518., 116., 38.),
            (Step::Difference, 144., 109., 94., 37.),
            (Step::Price, 429., 467., 396., 39.),
        ] {
            let target = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
            let p = placement(viewport, target, step);
            assert!(p.x >= 0. && p.y >= 0. && p.x + p.width <= 840. && p.y + HEIGHT <= 570.);
            assert!(p.x + p.width < x || p.y + HEIGHT < y || p.x > x + width || p.y > y + height);
            assert!(
                p.tip_x + 11. < x
                    || p.tip_y + 11. < y
                    || p.tip_x - 11. > x + width
                    || p.tip_y - 11. > y + height
            );
        }
    }
}
