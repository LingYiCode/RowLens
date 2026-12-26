//! Shared controls. The same color and order identify each table throughout a session.
use std::borrow::Cow;
use std::time::Duration;

use gpui::{
    AnyView, App, AssetSource, Context, Div, ElementId, FontWeight, SharedString, Stateful, Svg,
    Window, div, prelude::*, px, svg,
};

use super::icons as i;

pub(super) use super::theme::*;

pub(super) struct Art;

impl AssetSource for Art {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let sheet: &'static [u8] = match path {
            "rowlens.svg" => include_bytes!("../../assets/desktop/rowlens.svg"),
            "before.svg" => include_bytes!("../../assets/desktop/before.svg"),
            "after.svg" => include_bytes!("../../assets/desktop/after.svg"),
            "before-dark.svg" => include_bytes!("../../assets/desktop/before-dark.svg"),
            "after-dark.svg" => include_bytes!("../../assets/desktop/after-dark.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(sheet)))
    }

    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![
            "rowlens.svg".into(),
            "before.svg".into(),
            "after.svg".into(),
            "before-dark.svg".into(),
            "after-dark.svg".into(),
        ])
    }
}

pub(super) fn col() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}

pub(super) fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}

impl Theme {
    pub(super) fn rule(self) -> Div {
        div().w(px(1.)).h(px(18.)).flex_none().bg(self.paint(LINE))
    }

    pub(super) fn text(self, value: impl Into<SharedString>, size: f32, color: Tone) -> Div {
        div()
            .min_w_0()
            .text_size(px(size))
            .line_height(px(size + 7.))
            .text_color(self.paint(color))
            .child(value.into())
    }

    pub(super) fn title(self, value: impl Into<SharedString>, size: f32) -> Div {
        self.text(value, size, INK)
            .font_weight(FontWeight::SEMIBOLD)
    }

    pub(super) fn icon(self, bytes: &'static [u8], size: f32) -> Svg {
        svg()
            .data(bytes)
            .size(px(size))
            .flex_none()
            .text_color(self.paint(TEXT))
    }

    pub(super) fn tag(self, label: &'static str, side: usize) -> Div {
        let (fg, bg) = if side == 0 {
            (PURPLE, LILAC)
        } else {
            (GREEN, MINT)
        };
        self.text(label, 12., fg)
            .flex_none()
            .bg(self.paint(bg))
            .rounded(px(5.))
            .px(px(7.))
            .py(px(2.))
            .font_weight(FontWeight::SEMIBOLD)
    }

    pub(super) fn check(self, marked: bool) -> Div {
        row()
            .flex_none()
            .size(px(17.))
            .rounded(px(5.))
            .border_1()
            .justify_center()
            .border_color(self.paint(if marked { GREEN } else { CONTROL }))
            .bg(self.paint(if marked { GREEN } else { PAPER }))
            .when(marked, |el| {
                el.child(self.icon(i::CHECK, 14.).text_color(self.paint(ON_GREEN)))
            })
    }

    pub(super) fn focus_ring(self, tone: Tone) -> Vec<gpui::BoxShadow> {
        vec![
            gpui::BoxShadow::new(px(0.), px(0.), self.paint(tone).into())
                .spread_radius(px(2.))
                .inset(),
        ]
    }

    pub(super) fn clickable(self, id: impl Into<ElementId>) -> Stateful<Div> {
        row()
            .id(id)
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.focus_ring(GREEN)))
    }

    pub(super) fn button(self, id: impl Into<ElementId>) -> Stateful<Div> {
        self.clickable(id)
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
            .text_color(self.paint(TEXT))
            .border_1()
            .border_color(self.paint(BUTTON_EDGE))
            .bg(self.paint(PAPER))
            .hover(|s| s.bg(self.paint(CANVAS)).border_color(self.paint(CONTROL)))
            .active(|s| s.bg(self.paint(PRESS)))
    }

    pub(super) fn primary(self, id: impl Into<ElementId>, enabled: bool) -> Stateful<Div> {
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
            .text_color(self.paint(ON_GREEN))
            .border_1();
        if enabled {
            base.bg(self.paint(GREEN))
                .border_color(self.paint(GREEN_EDGE))
                .cursor_pointer()
                .tab_index(0)
                .focus_visible(|s| {
                    s.border_color(self.paint(INK))
                        .bg(self.paint(GREEN_FOCUS))
                        .shadow(self.focus_ring(ON_GREEN))
                })
                .hover(|s| s.bg(self.paint(GREEN_HOVER)))
                .active(|s| s.bg(self.paint(GREEN_PRESS)))
        } else {
            base.bg(self.paint(DISABLED))
                .border_color(self.paint(DISABLED))
                .text_color(self.paint(ON_DISABLED))
        }
    }

    pub(super) fn ghost(self, id: impl Into<ElementId>) -> Stateful<Div> {
        self.clickable(id)
            .flex_none()
            .justify_center()
            .h(px(32.))
            .px(px(9.))
            .gap(px(6.))
            .rounded(px(9.))
            .text_size(px(13.))
            .line_height(px(19.))
            .whitespace_nowrap()
            .text_color(self.paint(TEXT))
            .hover(|s| s.bg(self.paint(HOVER)).text_color(self.paint(INK)))
            .active(|s| s.bg(self.paint(PRESS)))
    }

    pub(super) fn symbol(
        self,
        id: impl Into<ElementId>,
        bytes: &'static [u8],
        name: &'static str,
    ) -> Stateful<Div> {
        self.ghost(id)
            .w(px(32.))
            .px_0()
            .child(self.icon(bytes, 16.))
            .tooltip(self.tip(name))
            .tooltip_show_delay(Duration::from_millis(400))
    }

    pub(super) fn keycap(self, label: impl Into<SharedString>) -> Div {
        self.text(label, 12., MUTED)
            .flex_none()
            .bg(self.paint(CANVAS))
            .border_1()
            .border_color(self.paint(LINE))
            .px(px(6.))
            .py(px(1.))
            .rounded(px(5.))
    }
}
struct Tip(SharedString, Theme);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1
            .text(self.0.clone(), 12., ON_TIP)
            .max_w(px(410.))
            .rounded(px(6.))
            .bg(self.1.paint(TIP))
            .px(px(10.))
            .py(px(5.))
            .shadow_sm()
    }
}

impl Theme {
    pub(super) fn tip(
        self,
        label: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let label = label.into();
        move |_, cx| cx.new(|_| Tip(label.clone(), self)).into()
    }
}
// Keep filenames, headers and preview text on one line. A directional marker
// or a hidden control in an untrusted heading must not reorder the dialog.
pub(super) fn visible(value: &str, max: usize) -> String {
    let mut text = String::new();
    let mut chars = value.chars();
    for ch in chars.by_ref().take(max) {
        match ch {
            '\r' => text.push_str("[CR]"),
            '\n' => text.push_str("[LF]"),
            '\t' => text.push_str("[TAB]"),
            c if c.is_control()
                || matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}') =>
            {
                text.push_str(&format!("[U+{:04X}]", c as u32));
            }
            _ => text.push(ch),
        }
    }
    if chars.next().is_some() {
        text.push('…');
    }
    text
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
