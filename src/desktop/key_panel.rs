//! The ordered key list has one tab stop, independent of the column filter.
use super::{Desk, icons as i, style::*};
use gpui::{Context, Div, ScrollStrategy, Window, div, prelude::*, px, uniform_list};

impl Desk {
    pub(super) fn scroll_order(&self) {
        if !self.order.indices().is_empty() {
            self.order_scroll
                .scroll_to_item(self.order.cursor, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn move_key(&mut self, position: usize, down: bool, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        self.order.shift(position, down);
        self.scroll_order();
        // A permutation changes lookup order, never key equality.
        cx.notify();
    }

    pub(super) fn remove_key(&mut self, position: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(&index) = self.order.indices().get(position) {
            self.toggle(index, cx);
            if self.order.indices().is_empty() {
                self.focus.focus(w, cx);
            }
        }
    }

    pub(super) fn key_panel(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let count = self.order.indices().len();
        col()
            .id("key-order-panel")
            .flex_none()
            .h_full()
            .w(px(if self.compact { 232. } else { 284. }))
            .overflow_hidden()
            .border_1()
            .border_color(ui.paint(if self.order_active { GREEN } else { LINE }))
            .rounded(px(11.))
            .bg(ui.paint(PAPER))
            .when(count > 0, |d| d.track_focus(&self.order_focus).tab_index(0))
            .child(
                row()
                    .flex_none()
                    .gap(px(7.))
                    .bg(ui.paint(HEADER))
                    .rounded_t(px(10.))
                    .h(px(36.))
                    .pl(px(15.))
                    .pr(px(8.))
                    .child(ui.icon(i::KEY_ROUND, 15.).text_color(ui.paint(GREEN)))
                    .child(ui.text(format!("匹配顺序  ·  {count}"), 13., TEXT))
                    .child(div().flex_1())
                    .when(count > 0, |r| {
                        r.child(ui.ghost("clear-keys").h(px(26.)).child("清空").on_click(
                            cx.listener(|app, _, w, cx| {
                                if app.job.is_none() {
                                    app.order.reset(app.headers().len());
                                    app.update_checks();
                                    app.focus.focus(w, cx);
                                    cx.notify();
                                }
                            }),
                        ))
                    }),
            )
            .when(count == 0, |panel| {
                panel.child(
                    col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .child(ui.title("还没有匹配列", 14.))
                        .child(ui.text("在左侧勾选一列或多列", 13., MUTED)),
                )
            })
            .when(count > 0, |panel| {
                panel
                    .child(
                        uniform_list(
                            "key-order",
                            count,
                            cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                                range.map(|pos| app.key_row(pos, cx)).collect()
                            }),
                        )
                        .track_scroll(&self.order_scroll)
                        .with_decoration(super::scroll::Scrollbar::new(ui, &self.order_scroll, cx))
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    )
                    .child(
                        row()
                            .h(px(34.))
                            .flex_none()
                            .border_t_1()
                            .border_color(ui.paint(FAINT))
                            .px(px(15.))
                            .child(ui.text(
                                if count == 1 {
                                    "可继续勾选，组合多列匹配"
                                } else {
                                    "F6 切换  ·  Shift + 上下键 调整顺序"
                                },
                                12.,
                                MUTED,
                            )),
                    )
            })
    }

    fn key_row(&self, position: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let index = self.order.indices()[position];
        let name = &self.headers()[index];
        let focus = self.order_active && self.order.cursor == position;
        row()
            .id(("selected-key", index))
            .w_full()
            .h(px(if self.compact { 36. } else { 43. }))
            .pr(px(12.))
            .border_b_1()
            .border_color(ui.paint(FAINT))
            .cursor_pointer()
            .bg(ui.paint(if focus { MINT } else { PAPER }))
            .hover(|s| s.bg(ui.paint(SELECTED)))
            .on_click(cx.listener(move |app, _, w, cx| {
                app.order_focus.focus(w, cx);
                app.order.cursor = position;
                app.reveal_column(index);
                cx.notify();
            }))
            .child(
                div()
                    .w(px(3.))
                    .h_full()
                    .when(focus, |d| d.bg(ui.paint(GREEN))),
            )
            .child(
                row()
                    .flex_1()
                    .gap(px(8.))
                    .pl(px(11.))
                    .pr(px(5.))
                    .child(
                        ui.text((position + 1).to_string(), 12., GREEN)
                            .flex_none()
                            .rounded(px(5.))
                            .px(px(6.))
                            .bg(ui.paint(MINT)),
                    )
                    .child(super::setup::header_label(ui, name, INK)),
            )
            .children(
                [
                    ("move-up", i::ARROW_UP, "上移  Shift + 上键", position > 0),
                    (
                        "move-down",
                        i::ARROW_DOWN,
                        "下移  Shift + 下键",
                        position + 1 < self.order.indices().len(),
                    ),
                    ("remove-key", i::X, "移除  Delete", true),
                ]
                .into_iter()
                .map(|(id, glyph, label, enabled)| {
                    ui.symbol((id, index), glyph, label)
                        .size(px(26.))
                        .tab_stop(false)
                        .when(id == "remove-key", |b| b.ml(px(5.)))
                        .when(!enabled, |b| b.opacity(0.3).cursor_default())
                        .on_click(cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            if enabled {
                                app.order_focus.focus(w, cx);
                                if id == "remove-key" {
                                    app.remove_key(position, w, cx);
                                } else {
                                    app.move_key(position, id == "move-down", cx);
                                }
                            }
                        }))
                }),
            )
            .tooltip(ui.tip(self.header_tip(index)))
    }

    fn show_issue(&mut self, side: usize, sample: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.preview_index = sample;
        let keys = self.order.indices();
        // Jump to the actual blank component even when the search hides it.
        let blank = keys.iter().copied().find(|&i| {
            self.sources[side]
                .as_ref()
                .is_some_and(|src| src.blank(self.source_name(side, i), sample))
        });
        let visible = self
            .columns
            .current()
            .filter(|&i| self.order.rank(i).is_some());
        if let Some(index) = blank.or(visible).or_else(|| keys.first().copied()) {
            if self.columns.visible.binary_search(&index).is_err() {
                self.clear_filter(w, cx);
                self.focus.focus(w, cx);
            }
            self.reveal_column(index);
        }
        cx.notify();
    }

    pub(super) fn sample_status(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let status = row().flex_1().gap(px(8.));
        let hint = if self.job.is_some() {
            "正在读取文件…"
        } else if self.sources.iter().flatten().any(|s| !s.regular_file) {
            "请重新选择可读取的普通文件"
        } else if self.sources.iter().any(Option::is_none) {
            "还需选择另一份文件"
        } else if self.header_error.is_some() {
            "打开对比范围，配对或排除未匹配列"
        } else if self.has_input_error() {
            "打开读取格式，检查文件编码和分隔符"
        } else if self.order.indices().is_empty() {
            "选择能唯一识别记录的一列或多列"
        } else {
            ""
        };
        if let Some(error) = self.column_query.error {
            return status.child(ui.text(error, 13., RED));
        }
        if !hint.is_empty() {
            return status.child(ui.text(hint, 13., MUTED));
        }
        let [a, b] = self.checks;
        let sample_counts = format!("原表 {} 条、新表 {} 条", a.rows, b.rows);
        if self
            .checks
            .iter()
            .all(|check| check.next_issue(self.preview_index).is_none())
        {
            let message = if a.rows == 0 || b.rows == 0 {
                format!("样本检查  ·  {sample_counts}")
            } else if a.rows == b.rows {
                format!("两表分别检查前 {} 条样本，未发现重复或空键", a.rows)
            } else {
                format!("样本检查  ·  {sample_counts}，未发现重复或空键")
            };
            return status
                .child(ui.icon(i::FILE_SEARCH, 16.).text_color(ui.paint(MUTED)))
                .child(ui.text(message, 13., MUTED).truncate());
        }
        status
            .child(ui.text("样本检查", 13., MUTED).flex_none())
            .children(self.checks.iter().enumerate().filter_map(|(side, check)| {
                let next = check.next_issue(self.preview_index)?;
                let label = if side == 0 { "原表" } else { "新表" };
                let mut issues = Vec::new();
                if check.groups > 0 {
                    issues.push(format!("{} 组重复", check.groups));
                }
                if check.blank > 0 {
                    issues.push(format!("{} 条空键", check.blank.count_ones()));
                }
                Some(
                    ui.clickable(("sample-warning", side))
                        .h(px(32.))
                        .rounded(px(7.))
                        .gap(px(5.))
                        .px(px(9.))
                        .text_size(px(13.))
                        .whitespace_nowrap()
                        .bg(ui.paint(SAND))
                        .text_color(ui.paint(AMBER))
                        .hover(|d| d.bg(ui.paint(WARNING_HOVER)))
                        .child(ui.icon(i::CIRCLE_ALERT, 15.).text_color(ui.paint(AMBER)))
                        .child(format!("{label} {}", issues.join(" · ")))
                        .child(ui.icon(i::CHEVRON_RIGHT, 13.).text_color(ui.paint(AMBER)))
                        .tooltip(ui.tip(format!(
                            "仅检查{sample_counts}。查看{label}第 {} 条样本",
                            next + 1
                        )))
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.show_issue(side, next, w, cx)),
                        ),
                )
            }))
    }
}
