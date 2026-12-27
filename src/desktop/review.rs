//! Paged difference browser with an independent, virtualized field inspector.
use std::{cell::Cell, collections::HashMap, sync::Arc, time::Duration};

use gpui::{
    ClipboardItem, Context, Div, FontWeight, ScrollStrategy, UniformListScrollHandle, Window, div,
    prelude::*, px, relative, uniform_list,
};
use reconcile::{Comparison, Difference, Kind, Row};

use super::{Desk, fields::Fields, icons as i, lookup::Mode, style::*};

const FILTERS: [Option<Kind>; 5] = [
    None,
    Some(Kind::Changed),
    Some(Kind::Added),
    Some(Kind::Removed),
    Some(Kind::Conflict),
];

fn palette(kind: Option<Kind>) -> (Tone, Tone, &'static [u8]) {
    match kind {
        Some(Kind::Changed) => (PURPLE, LILAC, i::PENCIL_LINE),
        Some(Kind::Added) => (GREEN, MINT, i::PLUS),
        Some(Kind::Removed) => (RED, ROSE, i::MINUS),
        Some(Kind::Conflict) => (AMBER, SAND, i::CIRCLE_ALERT),
        None => (INK, FAINT, i::ROWS3),
    }
}

fn badge(ui: Theme, kind: Kind) -> Div {
    let (fg, bg, glyph) = palette(Some(kind));
    row()
        .flex_none()
        .rounded(px(6.))
        .bg(ui.paint(bg))
        .text_color(ui.paint(fg))
        .gap(px(4.))
        .px(px(7.))
        .h(px(24.))
        .child(ui.icon(glyph, 13.).text_color(ui.paint(fg)))
        .child(
            ui.text(kind.label(), 12., fg)
                .font_weight(FontWeight::MEDIUM),
        )
}

fn record_label(row: Option<&Row>) -> String {
    row.map_or_else(
        || "无对应记录".into(),
        |r| format!("源记录 #{}", number(r.record)),
    )
}

fn source_row(row: &Difference) -> Option<&Row> {
    row.left.as_ref().or(row.right.as_ref())
}

pub(super) struct Review {
    pub(super) comparison: Arc<Comparison>,
    pub(super) rows: Vec<Difference>,
    pub(super) kind: Option<Kind>,
    pub(super) offset: u64,
    pub(super) selected: usize,
    pub(super) lookup: Option<Mode>,
    // None means unsubmitted. An empty range caches a negative result.
    pub(super) hits: Option<std::ops::Range<u64>>,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) painted: Cell<bool>,
    key_indices: Vec<usize>,
    is_key: Vec<bool>,
    summary_column: Option<usize>,
    pub(super) fields: Fields,
    took: Duration,
}

impl Review {
    pub(super) fn new(comparison: Arc<Comparison>, rows: Vec<Difference>, took: Duration) -> Self {
        let by_name: HashMap<_, _> = comparison
            .headers
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let key_indices: Vec<usize> = comparison
            .keys
            .iter()
            .filter_map(|n| by_name.get(n.as_str()).copied())
            .collect();
        let mut is_key = vec![false; comparison.headers.len()];
        for &index in &key_indices {
            is_key[index] = true;
        }
        let summary_column = is_key.iter().position(|v| !*v);
        let fields = Fields::new(comparison.headers.len(), rows.first());
        Self {
            comparison,
            is_key,
            summary_column,
            rows,
            took,
            kind: None,
            offset: 0,
            selected: 0,
            lookup: None,
            hits: None,
            scroll: Default::default(),
            key_indices,
            fields,
            painted: Cell::new(false),
        }
    }

    pub(super) fn set_page(
        &mut self,
        rows: Vec<Difference>,
        kind: Option<Kind>,
        offset: u64,
        selected: usize,
    ) {
        if self.kind != kind {
            self.hits = None;
        }
        self.fields.remember(self.rows.get(self.selected));
        self.rows = rows;
        self.kind = kind;
        self.offset = offset;
        self.scroll = Default::default();
        self.apply_selection(selected);
    }

    pub(super) fn select(&mut self, ix: usize) {
        self.fields.remember(self.rows.get(self.selected));
        self.apply_selection(ix);
    }

    fn apply_selection(&mut self, ix: usize) {
        self.selected = ix;
        self.painted.set(false);
        self.fields
            .project(self.comparison.headers.len(), self.rows.get(ix), false);
        if !self.rows.is_empty() {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    fn next_offset(&self) -> Option<u64> {
        let end = self.offset + self.rows.len() as u64;
        (end < self.comparison.summary.count(self.kind) && !self.rows.is_empty()).then_some(end)
    }

    pub(super) fn position(&self) -> u64 {
        self.offset + self.selected as u64
    }

    pub(super) fn current(&self) -> Option<&Difference> {
        self.rows.get(self.selected)
    }

    fn record_key(&self, change: &Difference, display: bool) -> String {
        let Some(row) = source_row(change) else {
            return String::new();
        };
        let limit = if display { 4 } else { usize::MAX };
        let mut key = self
            .key_indices
            .iter()
            .take(limit)
            .map(|&index| {
                let s = row.values.get(index).map_or("", String::as_str);
                if !display {
                    s.to_string()
                } else if s.is_empty() {
                    "空值".into()
                } else {
                    compact(s, 65)
                }
            })
            .collect::<Vec<_>>()
            .join(if display { "  /  " } else { "\t" });
        if self.key_indices.len() > limit {
            key.push_str("  /  …");
        }
        key
    }

    pub(super) fn renamed(&self, index: usize) -> Option<&reconcile::ColumnPair> {
        self.comparison
            .column_scope
            .as_ref()
            .and_then(|s| s.pairs.get(index))
            .filter(|pair| pair.left != pair.right)
    }

    pub(super) fn field_name(&self, index: usize) -> String {
        if let Some(pair) = self.renamed(index) {
            return format!(
                "{} 对应 {}",
                compact(&pair.left, 64),
                compact(&pair.right, 64)
            );
        }
        self.comparison.headers.get(index).map_or_else(
            || format!("额外列 {}", index + 1 - self.comparison.headers.len()),
            |s| compact(s, 128),
        )
    }

    pub(super) fn field_values(&self, index: usize) -> [Option<&str>; 2] {
        let row = self.current();
        [
            row.and_then(|d| d.left.as_ref()),
            row.and_then(|d| d.right.as_ref()),
        ]
        .map(|r| r.and_then(|r| r.values.get(index)).map(String::as_str))
    }

    fn summary_cell(&self, ui: Theme, d: &Difference, label: &str, narrow: bool) -> Div {
        let summary = row().flex_1().gap(px(5.)).overflow_hidden();
        if let Some(&i) = d.changed.first() {
            let value =
                |side: Option<&Row>| match side.and_then(|s| s.values.get(i)).map(String::as_str) {
                    None => "—".to_string(),
                    Some("") => "空值".to_string(),
                    Some(s) => compact(s, 36),
                };
            let old = value(d.left.as_ref());
            let new = value(d.right.as_ref());
            let name = self.field_name(i);
            // Prefer one legible field name over several adjacent ellipses.
            // Count CJK glyphs as two columns and leave room for the arrow.
            let units = |text: &str| {
                text.chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
            };
            let budget = if narrow {
                14
            } else if d.changed.len() > 1 {
                15
            } else {
                21
            };
            if narrow && d.changed.len() > 1
                || units(&name) + units(&old) + units(&new) > budget
                || units(&name) > budget / 2
            {
                let full = self
                    .comparison
                    .headers
                    .get(i)
                    .map_or(name.as_str(), String::as_str);
                return summary
                    .child(super::setup::header_label(ui, full, TEXT))
                    .when(d.changed.len() > 1, |row| {
                        row.child(
                            ui.text(format!("等 {} 列", d.changed.len()), 12., MUTED)
                                .flex_none(),
                        )
                    });
            }
            return summary
                .child(ui.text(name, 13., MUTED).max_w(relative(0.32)).truncate())
                .child(ui.text(old, 13., PURPLE).truncate())
                .child(ui.icon(i::ARROW_RIGHT, 12.).text_color(ui.paint(MUTED)))
                .child(
                    ui.text(new, 13., GREEN)
                        .font_weight(FontWeight::MEDIUM)
                        .truncate(),
                )
                .when(d.changed.len() > 1, |d2| {
                    d2.child(
                        ui.text(format!("另 {} 列", d.changed.len() - 1), 12., MUTED)
                            .flex_none(),
                    )
                });
        }
        if matches!(d.kind, Kind::Added | Kind::Removed)
            && let Some(row) = source_row(d)
            && let Some(value) = self
                .summary_column
                .and_then(|i| row.values.get(i))
                .filter(|s| !s.is_empty())
        {
            return summary
                .child(ui.text(compact(value, 80), 13., TEXT).truncate())
                .child(
                    ui.text(format!("·  #{}", number(row.record)), 12., MUTED)
                        .flex_none(),
                );
        }
        summary.child(ui.text(label.to_string(), 13., TEXT).truncate())
    }

    fn description(&self, d: &Difference) -> String {
        match d.kind {
            Kind::Changed => {
                let mut names = d
                    .changed
                    .iter()
                    .take(3)
                    .map(|&i| self.field_name(i))
                    .collect::<Vec<_>>()
                    .join("、");
                if d.changed.len() > 3 {
                    names.push_str(&format!(" 等 {} 列", d.changed.len()));
                }
                names
            }
            Kind::Added => format!("新表 · {}", record_label(d.right.as_ref())),
            Kind::Removed => format!("原表 · {}", record_label(d.left.as_ref())),
            Kind::Conflict => format!(
                "{} · {} · {}",
                if d.left.is_some() { "原表" } else { "新表" },
                record_label(source_row(d)),
                compact(&d.issue, 55)
            ),
        }
    }
}

fn verified_scope(scope: &reconcile::ColumnScope) -> String {
    let mut parts = vec![format!(
        "已核对 {} 对字段",
        number(scope.pairs.len() as u64)
    )];
    for (side, columns) in [
        ("原表", &scope.ignored_left),
        ("新表", &scope.ignored_right),
    ] {
        if !columns.is_empty() {
            parts.push(format!("{side}排除 {} 列", number(columns.len() as u64)));
        }
    }
    parts.join("，") + "。"
}

impl Desk {
    pub(super) fn edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() || self.native_dialog {
            return;
        }
        self.review = None;
        if self.guide.showing() {
            self.guide.step = super::guide::Step::Compare;
        }
        self.begin_transition();
        self.notice = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn copy_key(&mut self, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        if let Some(d) = r.current() {
            cx.write_to_clipboard(ClipboardItem::new_string(r.record_key(d, false)));
            self.notice(i::CIRCLE_CHECK, "已复制匹配键", None, cx);
        }
    }

    pub(super) fn move_row(&mut self, forward: bool, page: bool, cx: &mut Context<Self>) {
        if self.blocking_job() {
            return;
        }
        self.cancel_navigation();
        let Some(r) = &mut self.review else { return };
        if r.rows.is_empty() {
            return;
        }
        if page || (forward && r.selected + 1 == r.rows.len()) || (!forward && r.selected == 0) {
            let offset = if forward {
                r.next_offset()
            } else {
                r.offset.checked_sub(1)
            };
            if let Some(next) = offset {
                self.fetch(next, !forward && page, cx);
            }
        } else {
            r.select(if forward {
                r.selected + 1
            } else {
                r.selected - 1
            });
            cx.notify();
        }
    }

    pub(super) fn review_key(
        &mut self,
        key: &str,
        cmd: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "e" if cmd => self.open_export(w, cx),
            "g" | "f" if cmd => {
                self.open_lookup(if key == "f" { Mode::Key } else { Mode::Ordinal }, w, cx)
            }
            "c" if cmd => self.copy_key(cx),
            "escape" if self.job.is_some() => {
                self.cancel_navigation();
                cx.notify();
            }
            "escape" => self.edit(w, cx),
            "up" | "down" | "pageup" | "pagedown" => {
                self.focus.focus(w, cx);
                self.move_row(key.ends_with("down"), key.starts_with("page"), cx);
            }
            "home" | "end" => {
                self.cancel_navigation();
                if let Some(r) = &mut self.review
                    && !r.rows.is_empty()
                {
                    r.select(if key == "home" { 0 } else { r.rows.len() - 1 });
                    cx.notify();
                }
            }
            "1" | "2" | "3" | "4" | "5" if !cmd => {
                self.filter(FILTERS[(key.as_bytes()[0] - b'1') as usize], cx);
            }
            _ => (),
        }
    }

    pub(super) fn results_view(&self, r: &Review, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let summary = r.comparison.summary;
        let overview = row()
            .gap(px(10.))
            .flex_none()
            .children(self.sources.iter().enumerate().filter_map(|(index, slot)| {
                let s = slot.as_ref()?;
                let total = if index == 0 {
                    summary.left_rows
                } else {
                    summary.right_rows
                };
                Some(
                    row()
                        .gap(px(8.))
                        .when(index == 1, |d| {
                            d.child(ui.icon(i::ARROW_RIGHT, 16.).text_color(ui.paint(MUTED)))
                        })
                        .child(ui.tag(if index == 0 { "A" } else { "B" }, index))
                        .child(ui.title(s.name(), 15.).truncate())
                        .child(
                            ui.text(format!("{} 行", number(total)), 13., MUTED)
                                .flex_none(),
                        ),
                )
            }))
            .child(div().flex_1())
            .when(r.comparison.column_scope.is_some(), |d| {
                d.child(self.scope_button(cx))
            })
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .text_color(ui.paint(GREEN))
                    .child(ui.icon(i::CHECK_CHECK, 16.).text_color(ui.paint(GREEN)))
                    .child(ui.text(format!("相同 {} 条", number(summary.unchanged)), 13., TEXT)),
            )
            .when(!self.compact, |d| {
                d.child(ui.rule().mx(px(3.)))
                    .child(ui.icon(i::CLOCK3, 15.).text_color(ui.paint(MUTED)))
                    .child(ui.text(elapsed(r.took), 13., MUTED).flex_none())
            });
        let panel = col()
            .flex_1()
            .w_full()
            .gap(px(if self.compact { 10. } else { 17. }))
            .p(px(if self.compact { 14. } else { 22. }))
            .child(overview);
        if summary.total_differences() == 0 {
            return panel.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(13.))
                    .child(ui.icon(i::FILE_CHECK2, 48.).text_color(ui.paint(GREEN)))
                    .child(ui.title(
                        if r.comparison.column_scope.is_some() {
                            "所选范围内无差异"
                        } else {
                            "两份表格完全一致"
                        },
                        22.,
                    ))
                    .child(ui.text(
                        r.comparison.column_scope.as_ref().map_or_else(
                            || "按所选匹配列核对后，没有发现差异或需确认的记录。".to_owned(),
                            verified_scope,
                        ),
                        14.,
                        MUTED,
                    ))
                    .child(
                        ui.button("new-check")
                            .mt(px(10.))
                            .child("新建对账")
                            .on_click(cx.listener(|view, _, _, cx| view.reset(cx))),
                    ),
            );
        }
        let tabs = row()
            .flex_none()
            .gap(px(if self.compact { 3. } else { 7. }))
            .children(FILTERS.iter().copied().enumerate().map(|(index, kind)| {
                let (fg, bg, glyph) = palette(kind);
                let label = kind.map_or("全部差异", Kind::label);
                let count = number(summary.count(kind));
                let active = kind == r.kind;
                row()
                    .id(("filter", index))
                    .when(kind == Some(Kind::Changed), |tab| {
                        self.guide.mark(super::guide::Step::Difference, tab)
                    })
                    .cursor_pointer()
                    .tab_index(0)
                    .focus_visible(|s| {
                        s.shadow(ui.focus_ring(if active { ON_GREEN } else { GREEN }))
                    })
                    .h(px(37.))
                    .gap(px(7.))
                    .px(px(if self.compact { 8. } else { 12. }))
                    .border_1()
                    .rounded(px(8.))
                    .text_color(ui.paint(if active { ON_GREEN } else { fg }))
                    .border_color(ui.paint(if active { ACTIVE_TAB } else { LINE }))
                    .bg(ui.paint(if active { ACTIVE_TAB } else { PAPER }))
                    .hover(move |s| {
                        s.bg(ui.paint(if active { ACTIVE_TAB } else { bg }))
                            .border_color(ui.paint(fg))
                    })
                    .child(ui.icon(glyph, 15.).text_color(ui.paint(if active {
                        ON_GREEN
                    } else {
                        fg
                    })))
                    .child(
                        ui.text(label, 13., if active { ON_GREEN } else { TEXT })
                            .font_weight(FontWeight::MEDIUM)
                            .flex_none(),
                    )
                    .child(
                        ui.text(count.clone(), 13., if active { ON_GREEN } else { fg })
                            .truncate()
                            .bg(ui.paint(if active { ACTIVE_BADGE } else { bg }))
                            .rounded(px(5.))
                            .px(px(6.)),
                    )
                    .when(!self.guide.showing(), |tab| {
                        tab.tooltip(ui.tip(format!("{label} {count}   ·   {}", index + 1)))
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.focus.focus(w, cx);
                        app.filter(kind, cx);
                    }))
            }))
            .child(div().flex_1())
            .when(!self.compact, |tabs| {
                tabs.child(ui.icon(i::KEY_ROUND, 15.).text_color(ui.paint(MUTED)))
                    .child(
                        ui.text(self.key_description(), 13., TEXT)
                            .truncate()
                            .max_w(px(260.)),
                    )
            })
            .when(r.lookup.is_none(), |d| {
                d.child(
                    ui.button("search-key")
                        .child(ui.icon(i::SEARCH, 15.))
                        .child("查找")
                        .on_click(cx.listener(|app, _, w, cx| app.open_lookup(Mode::Key, w, cx))),
                )
            });
        panel
            .child(tabs)
            .when_some(r.lookup, |panel, mode| {
                panel.child(self.lookup_bar(r, mode, cx))
            })
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .gap(px(if self.compact { 10. } else { 16. }))
                    .child(self.record_list(r, cx))
                    .child(self.inspector(r, cx)),
            )
    }

    fn record_list(&self, r: &Review, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let first = if r.rows.is_empty() { 0 } else { r.offset + 1 };
        let end = r.offset + r.rows.len() as u64;
        let total = r.comparison.summary.count(r.kind);
        let prev = r.offset > 0;
        let next = r.next_offset().is_some();
        col()
            .h_full()
            .flex_1()
            .bg(ui.paint(PAPER))
            .rounded(px(12.))
            .border_1()
            .border_color(ui.paint(LINE))
            .overflow_hidden()
            .child(
                row()
                    .flex_none()
                    .h(px(41.))
                    .bg(ui.paint(HEADER))
                    .rounded_t(px(11.))
                    .gap(px(9.))
                    .px(px(16.))
                    .child(ui.text("匹配键", 13., TEXT).flex_1())
                    .child(ui.text("类型", 13., TEXT).w(px(76.)))
                    .child(ui.text("差异摘要", 13., TEXT).flex_1()),
            )
            .when(r.rows.is_empty(), |d| {
                d.child(row().flex_1().justify_center().child(ui.text(
                    "该分类没有记录",
                    14.,
                    MUTED,
                )))
            })
            .when(!r.rows.is_empty(), |d| {
                d.child(
                    uniform_list(
                        "differences",
                        r.rows.len(),
                        cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                            let Some(r) = &app.review else { return vec![] };
                            range.map(|ix| app.record_item(r, ix, cx)).collect()
                        }),
                    )
                    .track_scroll(&r.scroll)
                    .with_decoration(super::scroll::Scrollbar::new(ui, &r.scroll, cx))
                    .flex_1()
                    .min_h_0()
                    .w_full(),
                )
            })
            .child(
                row()
                    .flex_none()
                    .h(px(46.))
                    .px(px(10.))
                    .gap(px(3.))
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .child(
                        ui.text(
                            format!(
                                "列表  {} / {} 条",
                                number(if total == 0 { 0 } else { r.position() + 1 }),
                                number(total)
                            ),
                            13.,
                            MUTED,
                        )
                        .id("list-position")
                        .ml(px(6.))
                        .truncate()
                        .flex_1()
                        .tooltip(ui.tip(format!(
                            "当前分类的列表序号，本页第 {}–{} 条",
                            number(first),
                            number(end)
                        ))),
                    )
                    .when(total > 0 && r.lookup != Some(Mode::Ordinal), |d| {
                        d.child(ui.ghost("jump").child("跳转").on_click(
                            cx.listener(|app, _, w, cx| app.open_lookup(Mode::Ordinal, w, cx)),
                        ))
                    })
                    .child(
                        ui.symbol("first", i::CHEVRONS_LEFT, "回到首页")
                            .opacity(if prev { 1. } else { 0.3 })
                            .when(prev, |b| {
                                b.on_click(cx.listener(|app, _, _, cx| app.fetch(0, false, cx)))
                            }),
                    )
                    .child(
                        ui.symbol("previous", i::CHEVRON_LEFT, "上一页   Page Up")
                            .opacity(if prev { 1. } else { 0.3 })
                            .when(prev, |b| {
                                b.on_click(
                                    cx.listener(|app, _, _, cx| app.move_row(false, true, cx)),
                                )
                            }),
                    )
                    .child(
                        ui.symbol("next", i::CHEVRON_RIGHT, "下一页   Page Down")
                            .opacity(if next { 1. } else { 0.3 })
                            .when(next, |b| {
                                b.on_click(
                                    cx.listener(|app, _, _, cx| app.move_row(true, true, cx)),
                                )
                            }),
                    ),
            )
    }

    fn record_item(&self, r: &Review, index: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let d = &r.rows[index];
        let selected = index == r.selected;
        let key = r.record_key(d, true);
        let summary = r.description(d);
        if selected {
            r.painted.set(true);
        }
        row()
            .id(("record", index))
            .w_full()
            .cursor_pointer()
            .h(px(if self.compact { 37. } else { 42. }))
            .border_b_1()
            .border_color(ui.paint(FAINT))
            .bg(ui.paint(if selected { SELECTED } else { PAPER }))
            .when(!selected, |d| d.hover(|s| s.bg(ui.paint(CANVAS))))
            .child(
                div()
                    .w(px(3.))
                    .h_full()
                    .when(selected, |d| d.bg(ui.paint(GREEN))),
            )
            .child(
                row()
                    .flex_1()
                    .gap(px(9.))
                    .pl(px(13.))
                    .pr(px(16.))
                    .child(
                        ui.text(key.clone(), 14., if selected { GREEN } else { INK })
                            .truncate()
                            .flex_1()
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            }),
                    )
                    .child(row().w(px(76.)).child(badge(ui, d.kind)))
                    .child(r.summary_cell(ui, d, &summary, self.compact)),
            )
            .when(!self.guide.showing(), |row| {
                row.tooltip(ui.tip(format!("{key}   ·   {summary}")))
            })
            .on_click(cx.listener(move |view, _, w, cx| {
                view.cancel_navigation();
                if let Some(r) = &mut view.review
                    && index < r.rows.len()
                {
                    r.select(index);
                    view.focus.focus(w, cx);
                    cx.notify();
                }
            }))
    }

    fn inspector(&self, r: &Review, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let base = col()
            .h_full()
            .w(relative(if self.compact { 0.49 } else { 0.46 }))
            .flex_none()
            .bg(ui.paint(PAPER))
            .rounded(px(12.))
            .border_1()
            .border_color(ui.paint(LINE))
            .overflow_hidden();
        let Some(change) = r.current() else {
            return base
                .child(
                    col()
                        .flex_1()
                        .justify_center()
                        .items_center()
                        .gap(px(12.))
                        .child(ui.icon(i::LIST_CHECKS, 30.).text_color(ui.paint(MUTED)))
                        .child(ui.text("该分类没有可查看的记录", 14., MUTED)),
                )
                .child(self.field_tools(r, cx));
        };
        let only = change.kind == Kind::Changed && r.fields.changed_only;
        let count = r.fields.view(Some(change)).len();
        base.child(
            col()
                .flex_none()
                .gap(px(8.))
                .px(px(16.))
                .py(px(if self.compact { 9. } else { 13. }))
                .child(
                    row()
                        .gap(px(8.))
                        .child(ui.title(r.record_key(change, true), 17.).truncate())
                        .child(
                            ui.symbol("copy-key", i::COPY, "复制匹配键")
                                .on_click(cx.listener(|app, _, _, cx| app.copy_key(cx))),
                        )
                        .child(div().flex_1())
                        .child(badge(ui, change.kind)),
                )
                .when(change.kind == Kind::Changed, |d| {
                    d.child(
                        row()
                            .justify_between()
                            .child(ui.text(
                                format!("{} 个字段有变化", change.changed.len()),
                                13.,
                                MUTED,
                            ))
                            .child(
                                ui.clickable("only-changed")
                                    .gap(px(6.))
                                    .rounded(px(4.))
                                    .px(px(3.))
                                    .child(ui.check(only))
                                    .child(ui.text("只看变化", 13., TEXT))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(r) = &mut app.review {
                                            r.fields.toggle_changed(
                                                r.comparison.headers.len(),
                                                r.rows.get(r.selected),
                                            );
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                })
                .when(change.kind == Kind::Conflict, |d| {
                    d.child(
                        row()
                            .gap(px(6.))
                            .bg(ui.paint(SAND))
                            .p(px(8.))
                            .rounded(px(7.))
                            .child(ui.icon(i::CIRCLE_ALERT, 16.).text_color(ui.paint(AMBER)))
                            .child(ui.text(compact(&change.issue, 128), 13., AMBER)),
                    )
                }),
        )
        .child(
            row()
                .flex_none()
                .h(px(38.))
                .bg(ui.paint(HEADER))
                .px(px(14.))
                .gap(px(6.))
                .child(ui.text("字段", 13., TEXT).w(relative(0.24)))
                .child(
                    ui.text(
                        format!("A   {}", record_label(change.left.as_ref())),
                        13.,
                        PURPLE,
                    )
                    .flex_1()
                    .truncate(),
                )
                .child(
                    ui.text(
                        format!("B   {}", record_label(change.right.as_ref())),
                        13.,
                        GREEN,
                    )
                    .flex_1()
                    .truncate(),
                ),
        )
        .when(count > 0 && self.field_query.error.is_none(), |panel| {
            panel.child(
                uniform_list(
                    "detail",
                    count,
                    cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                        let Some(r) = &app.review else { return vec![] };
                        let Some(change) = r.current() else {
                            return vec![];
                        };
                        let fields = r.fields.view(Some(change));
                        range
                            .filter_map(|position| fields.get(position))
                            .map(|index| {
                                app.field_item(
                                    r,
                                    index,
                                    change.changed.binary_search(&index).is_ok(),
                                    cx,
                                )
                            })
                            .collect()
                    }),
                )
                .track_scroll(&r.fields.scroll)
                .with_decoration(super::scroll::Scrollbar::new(ui, &r.fields.scroll, cx))
                .flex_1()
                .min_h_0()
                .w_full(),
            )
        })
        .when(count == 0 || self.field_query.error.is_some(), |panel| {
            panel.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(ui.text(
                        self.field_query.error.unwrap_or(if only {
                            "变化字段中没有匹配项"
                        } else {
                            "没有匹配的字段名"
                        }),
                        13.,
                        if self.field_query.error.is_some() {
                            RED
                        } else {
                            MUTED
                        },
                    )),
            )
        })
        .child(self.field_tools(r, cx))
    }

    fn field_item(
        &self,
        r: &Review,
        index: usize,
        changed: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let values = r.field_values(index);
        let tone = if changed { INK } else { MUTED };
        let is_key = r.is_key.get(index).copied().unwrap_or(false);
        let name = |label: String| {
            row()
                .gap(px(4.))
                .child(ui.text(label, 13., tone).line_height(px(17.)).truncate())
                .when(is_key, |d| {
                    d.child(ui.icon(i::KEY_ROUND, 12.).text_color(ui.paint(MUTED)))
                })
        };
        let heading = if let Some(pair) = r.renamed(index) {
            col().child(name(compact(&pair.left, 80))).child(
                row()
                    .gap(px(3.))
                    .child(ui.icon(i::ARROW_RIGHT, 12.).text_color(ui.paint(GREEN)))
                    .child(
                        ui.text(compact(&pair.right, 80), 12., GREEN)
                            .line_height(px(16.))
                            .truncate(),
                    ),
            )
        } else {
            name(r.field_name(index))
        };
        ui.clickable(("field", index))
            .when(index == super::guide::PRICE && r.position() == 0, |row| {
                self.guide.mark(super::guide::Step::Price, row)
            })
            .w_full()
            .gap(px(6.))
            .px(px(14.))
            .h(px(if self.compact { 39. } else { 47. }))
            .border_b_1()
            .border_color(ui.paint(FAINT))
            .hover(|s| s.bg(ui.paint(CANVAS)))
            .child(heading.w(relative(0.24)))
            .when_some(
                r.renamed(index).filter(|_| self.dialog.is_none()),
                |d, pair| {
                    d.tooltip(ui.tip(format!(
                        "原表   {}\n新表   {}",
                        compact(&pair.left, 140),
                        compact(&pair.right, 140)
                    )))
                    .tooltip_show_delay(Duration::from_millis(500))
                },
            )
            .children(values.into_iter().enumerate().map(|(side, value)| {
                let label = match value {
                    Some("") => "空值".into(),
                    Some(v) => compact(v, 120),
                    None => "—".into(),
                };
                let (fg, bg) = if side == 0 {
                    (PURPLE, LILAC)
                } else {
                    (GREEN, MINT)
                };
                let color = if changed {
                    fg
                } else if value.is_none() {
                    MUTED
                } else {
                    TEXT
                };
                row()
                    .flex_1()
                    .when(changed, |cell| {
                        cell.bg(ui.paint(bg)).rounded(px(5.)).px(px(7.)).py(px(4.))
                    })
                    .child(
                        ui.text(label, 14., color)
                            .truncate()
                            .when(changed, |t| t.font_weight(FontWeight::MEDIUM)),
                    )
            }))
            .on_click(cx.listener(move |view, _, w, cx| view.open_field(index, w, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn a_perfect_match_names_only_the_columns_actually_compared_or_excluded() {
        let mut scope = reconcile::ColumnScope {
            pairs: vec![reconcile::ColumnPair {
                left: "原单号".into(),
                right: "订单号".into(),
            }],
            ignored_left: vec!["时间".into()],
            ignored_right: vec![],
            keys: vec!["原单号".into()],
        };
        assert_eq!(verified_scope(&scope), "已核对 1 对字段，原表排除 1 列。");
        scope.ignored_left.clear();
        scope.ignored_right.push("状态".into());
        assert_eq!(verified_scope(&scope), "已核对 1 对字段，新表排除 1 列。");
        scope.ignored_right.clear();
        assert_eq!(verified_scope(&scope), "已核对 1 对字段。");
    }
    use reconcile::{Input, Options};
    use std::sync::atomic::AtomicBool;

    fn sample_review() -> Review {
        let dir = sample::create().unwrap();
        let options = Options::new(
            Input::new(dir.path().join(sample::BEFORE)),
            Input::new(dir.path().join(sample::AFTER)),
            sample::KEYS.iter().map(|name| name.to_string()).collect(),
        );
        let comparison = reconcile::compare(&options, &AtomicBool::new(false), |_| {}).unwrap();
        let page = comparison.page(None, 0, 3).unwrap();
        Review::new(Arc::new(comparison), page, Duration::ZERO)
    }

    #[test]
    fn range_lookup_defers_page_io_until_the_target_is_known() {
        use super::super::work::{Navigation, Output};
        let r = sample_review();
        let find = |term: &str, backwards| {
            Navigation::Find {
                values: vec![term.into()],
                backwards,
            }
            .resolve(&r.comparison, None, 0, &AtomicBool::new(false))
            .unwrap()
        };
        let Output::Found { hits, .. } = find("SO-240108", false) else {
            panic!("expected a local range")
        };
        assert_eq!(hits, 0..1);
        let Output::Found { hits, backwards } = find("SO-240112", true) else {
            panic!("expected an off-page range")
        };
        assert!(backwards);
        assert_eq!(hits, 3..6);
        let Output::Page { index, rows, .. } = Navigation::Hit(hits.end - 1)
            .resolve(&r.comparison, None, 0, &AtomicBool::new(false))
            .unwrap()
        else {
            panic!("expected another page")
        };
        assert_eq!(index, 5);
        assert_eq!(rows[index].right.as_ref().unwrap().record, 10);
        assert!(matches!(find("SO-240000", false), Output::Found { hits, .. } if hits.is_empty()));
        assert!(
            Navigation::Hit(5)
                .resolve(&r.comparison, None, 0, &AtomicBool::new(true))
                .is_err()
        );
    }

    #[test]
    fn filters_and_seeks_select_the_requested_item() {
        let mut review = sample_review();
        assert_eq!(review.next_offset(), Some(3));
        let second = review.comparison.page(None, 3, 2).unwrap();
        review.set_page(second, None, 3, 0);
        assert_eq!(review.next_offset(), Some(5));
        let third = review.comparison.page(None, 5, 4).unwrap();
        review.set_page(third, None, 5, 2);
        assert_eq!(review.selected, 2);
        let first_changed = review.comparison.page(Some(Kind::Changed), 0, 1).unwrap();
        review.set_page(first_changed, Some(Kind::Changed), 0, 0);
        assert_eq!(review.offset, 0);
        assert_eq!(review.selected, 0);
    }

    #[test]
    fn keeps_exact_keys_and_ordered_values_for_copying() {
        let r = sample_review();
        let d = r.current().unwrap();
        assert_eq!(r.record_key(d, false), "SO-240108\t01");
        let col = r
            .comparison
            .headers
            .iter()
            .position(|s| s == "数量")
            .unwrap();
        assert_eq!(r.field_values(col), [Some("2"), Some("3")]);
        let extra = r.comparison.headers.len();
        assert_eq!(r.field_values(extra), [None, None]);
        assert_eq!(r.field_name(extra), "额外列 1");
    }
}
