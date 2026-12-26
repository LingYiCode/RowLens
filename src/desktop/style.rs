//! Shared controls. The same color and order identify each table throughout a session.
use std::borrow::Cow;
use std::time::Duration;

use gpui::{
    AnyView, App, AssetSource, Context, Div, ElementId, FontWeight, SharedString, Stateful, Svg,
    Window, div, prelude::*, px, rgb, svg,
};

use super::icons as i;

pub(super) const INK: u32 = 0x172f2b;
pub(super) const TEXT: u32 = 0x374d48;
pub(super) const MUTED: u32 = 0x596f67;
pub(super) const PAPER: u32 = 0xffffff;
pub(super) const CANVAS: u32 = 0xf5f7f6;
pub(super) const LINE: u32 = 0xdce4e0;
pub(super) const CONTROL: u32 = 0x758a82;
pub(super) const FAINT: u32 = 0xebefed;
pub(super) const GREEN: u32 = 0x106c5b;
pub(super) const MINT: u32 = 0xe4f4ed;
pub(super) const PURPLE: u32 = 0x5361a7;
pub(super) const LILAC: u32 = 0xeff1ff;
pub(super) const RED: u32 = 0xb33e3b;
pub(super) const ROSE: u32 = 0xffeeed;
pub(super) const AMBER: u32 = 0x965008;
pub(super) const SAND: u32 = 0xfff3df;

pub(super) struct Art;

impl AssetSource for Art {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let sheet: &'static [u8] = match path {
            "rowlens.svg" => include_bytes!("../../assets/desktop/rowlens.svg"),
            "before.svg" => include_bytes!("../../assets/desktop/before.svg"),
            "after.svg" => include_bytes!("../../assets/desktop/after.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(sheet)))
    }

    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![
            "rowlens.svg".into(),
            "before.svg".into(),
            "after.svg".into(),
        ])
    }
}

pub(super) fn col() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}

pub(super) fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}

pub(super) fn rule() -> Div {
    div().w(px(1.)).h(px(18.)).flex_none().bg(rgb(LINE))
}

pub(super) fn text(value: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .min_w_0()
        .text_size(px(size))
        .line_height(px(size + 7.))
        .text_color(rgb(color))
        .child(value.into())
}

pub(super) fn title(value: impl Into<SharedString>, size: f32) -> Div {
    text(value, size, INK).font_weight(FontWeight::SEMIBOLD)
}

pub(super) fn icon(bytes: &'static [u8], size: f32) -> Svg {
    svg()
        .data(bytes)
        .size(px(size))
        .flex_none()
        .text_color(rgb(TEXT))
}

pub(super) fn tag(label: &'static str, side: usize) -> Div {
    let (fg, bg) = if side == 0 {
        (PURPLE, LILAC)
    } else {
        (GREEN, MINT)
    };
    text(label, 12., fg)
        .flex_none()
        .bg(rgb(bg))
        .rounded(px(5.))
        .px(px(7.))
        .py(px(2.))
        .font_weight(FontWeight::SEMIBOLD)
}

pub(super) fn check(marked: bool) -> Div {
    row()
        .flex_none()
        .size(px(17.))
        .rounded(px(5.))
        .border_1()
        .justify_center()
        .border_color(rgb(if marked { GREEN } else { CONTROL }))
        .bg(rgb(if marked { GREEN } else { PAPER }))
        .when(marked, |el| {
            el.child(icon(i::CHECK, 14.).text_color(rgb(PAPER)))
        })
}

pub(super) fn clickable(id: impl Into<ElementId>) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .tab_index(0)
        .focus_visible(|s| {
            s.border_color(rgb(GREEN))
                .bg(rgb(MINT))
                .text_color(rgb(INK))
        })
}

pub(super) fn button(id: impl Into<ElementId>) -> Stateful<Div> {
    clickable(id)
        .flex_none()
        .justify_center()
        .h(px(34.))
        .px(px(12.))
        .gap(px(7.))
        .rounded(px(10.))
        .text_size(px(13.))
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .text_color(rgb(TEXT))
        .border_1()
        .border_color(rgb(0xbacbc5))
        .bg(rgb(PAPER))
        .hover(|s| s.bg(rgb(CANVAS)).border_color(rgb(CONTROL)))
        .active(|s| s.bg(rgb(0xe1ebe7)))
}

pub(super) fn primary(id: impl Into<ElementId>, enabled: bool) -> Stateful<Div> {
    let base = row()
        .id(id)
        .flex_none()
        .justify_center()
        .h(px(38.))
        .px(px(17.))
        .gap(px(8.))
        .rounded(px(11.))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .text_color(rgb(PAPER))
        .border_1();
    if enabled {
        base.bg(rgb(GREEN))
            .border_color(rgb(0x0f6655))
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| s.border_color(rgb(INK)).bg(rgb(0x0a4d41)))
            .hover(|s| s.bg(rgb(0x0c5d4f)))
            .active(|s| s.bg(rgb(0x10463b)))
    } else {
        base.bg(rgb(0xdfe7e3))
            .border_color(rgb(0xdfe7e3))
            .text_color(rgb(0x526a62))
    }
}

pub(super) fn ghost(id: impl Into<ElementId>) -> Stateful<Div> {
    clickable(id)
        .flex_none()
        .justify_center()
        .h(px(32.))
        .px(px(9.))
        .gap(px(6.))
        .rounded(px(9.))
        .text_size(px(13.))
        .line_height(px(19.))
        .whitespace_nowrap()
        .text_color(rgb(TEXT))
        .hover(|s| s.bg(rgb(0xeef2f0)).text_color(rgb(INK)))
        .active(|s| s.bg(rgb(0xdde9e4)))
}

pub(super) fn symbol(
    id: impl Into<ElementId>,
    bytes: &'static [u8],
    name: &'static str,
) -> Stateful<Div> {
    ghost(id)
        .w(px(32.))
        .px_0()
        .child(icon(bytes, 16.))
        .tooltip(tip(name))
        .tooltip_show_delay(Duration::from_millis(400))
}

pub(super) fn keycap(label: impl Into<SharedString>) -> Div {
    text(label, 12., MUTED)
        .flex_none()
        .bg(rgb(CANVAS))
        .border_1()
        .border_color(rgb(LINE))
        .px(px(6.))
        .py(px(1.))
        .rounded(px(5.))
}

struct Tip(SharedString);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(self.0.clone(), 12., PAPER)
            .max_w(px(410.))
            .rounded(px(6.))
            .bg(rgb(0x213b35))
            .px(px(10.))
            .py(px(5.))
            .shadow_sm()
    }
}

pub(super) fn tip(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label = label.into();
    move |_, cx| cx.new(|_| Tip(label.clone())).into()
}

pub(super) fn compact(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let mut result = chars
        .by_ref()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

pub(super) fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut result = String::with_capacity(digits.len() + 5);
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    result
}

pub(super) fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1048576 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..1073741824 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}

pub(super) fn elapsed(duration: Duration) -> String {
    let total = duration.as_secs();
    if total < 60 {
        format!("{:.2} 秒", duration.as_secs_f64())
    } else {
        format!("{} 分 {:02} 秒", total / 60, total % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_counts_without_rounding() {
        assert_eq!(number(0), "0");
        assert_eq!(number(999), "999");
        assert_eq!(number(68_001_000), "68,001,000");
        assert_eq!(number(u64::MAX), "18,446,744,073,709,551,615");
    }

    #[test]
    fn clips_text_on_character_boundaries() {
        assert_eq!(compact("预览\n列", 3), "预览 …");
        assert_eq!(compact("你好", 2), "你好");
    }
}
