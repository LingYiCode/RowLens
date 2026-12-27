//! Detail navigation tracks actual column indices, not positions in a filtered
//! list. Header matching is independent of the selected difference.
use gpui::{Context, Div, ScrollStrategy, UniformListScrollHandle, Window, prelude::*, px};
use reconcile::{Difference, Kind};

use super::{
    Desk, icons as i,
    lookup::{Editor, Mode, Query},
    review::Review,
    style::*,
};

#[derive(Default)]
pub(super) struct Fields {
    pub open: bool,
    pub changed_only: bool,
    pub scroll: UniformListScrollHandle,
    term: String,
    matching: Vec<usize>,
    fixed: usize,
    intersection: Vec<usize>,
    width: usize,
    restricted: bool,
    anchor: usize,
}

pub(super) enum View<'a> {
    All(usize),
    Subset(&'a [usize]),
}

impl View<'_> {
    pub fn len(&self) -> usize {
        match self {
            Self::All(n) => *n,
            Self::Subset(indices) => indices.len(),
        }
    }

    pub fn get(&self, position: usize) -> Option<usize> {
        match self {
            Self::All(n) => (position < *n).then_some(position),
            Self::Subset(indices) => indices.get(position).copied(),
        }
    }

    fn nearest(&self, column: usize) -> Option<usize> {
        match self {
            Self::All(n) => n.checked_sub(1).map(|last| column.min(last)),
            Self::Subset([]) => None,
            Self::Subset(indices) => Some(match indices.binary_search(&column) {
                Ok(i) => i,
                Err(0) => 0,
                Err(i) if i == indices.len() || column - indices[i - 1] <= indices[i] - column => {
                    i - 1
                }
                Err(i) => i,
            }),
        }
    }
}

impl Fields {
    pub fn new(width: usize, row: Option<&Difference>) -> Self {
        let mut fields = Self::default();
        fields.project(width, row, true);
        fields
    }

    pub fn view<'a>(&'a self, row: Option<&'a Difference>) -> View<'a> {
        let Some(row) = row else { return View::All(0) };
        match (self.restricted, self.term.is_empty()) {
            (false, true) => View::All(self.width),
            (true, true) => View::Subset(&row.changed),
            (false, false) => View::Subset(&self.matching),
            (true, false) => View::Subset(&self.intersection),
        }
    }

    pub fn remember(&mut self, row: Option<&Difference>) {
        let view = self.view(row);
        let state = self.scroll.0.borrow();
        let position = if let Some(request) = &state.deferred_scroll_to_item {
            request.item_index
        } else if let Some(size) = state.last_item_size {
            // GPUI reports the viewport and total content size in pixels.
            // Round a partly obscured first row to the closest visible one.
            let offset = -f32::from(state.base_handle.offset().y);
            let scale = view.len() as f32 / f32::from(size.contents.height).max(1.);
            let top = offset * scale;
            let end = (offset + f32::from(size.item.height)) * scale;
            // A short filtered list may have no room to align the anchor to
            // its top. Keep the original column if it is still fully visible.
            if let Some(i) = view.nearest(self.anchor)
                && view.get(i) == Some(self.anchor)
                && (i as f32) >= top
                && (i + 1) as f32 <= end
            {
                return;
            }
            top.round() as usize
        } else {
            return;
        };
        if let Some(index) = view.get(position) {
            self.anchor = index;
        }
    }

    pub fn set_term(&mut self, headers: &[String], row: Option<&Difference>, term: &str) {
        self.filter_names(headers, row, term, None);
    }

    fn filter_names(
        &mut self,
        headers: &[String],
        row: Option<&Difference>,
        term: &str,
        scope: Option<&reconcile::ColumnScope>,
    ) {
        if self.term == term {
            return;
        }
        self.remember(row);
        self.term.clear();
        self.term.push_str(term);
        self.matching.clear();
        if !term.is_empty() {
            let folded = term.to_lowercase();
            self.matching
                .extend(headers.iter().enumerate().filter_map(|(index, h)| {
                    let alias_matches = || {
                        scope.and_then(|s| s.pairs.get(index)).is_some_and(|p| {
                            p.left != p.right && p.right.to_lowercase().contains(&folded)
                        })
                    };
                    (h.to_lowercase().contains(&folded) || alias_matches()).then_some(index)
                }));
        }
        self.fixed = self.matching.len();
        self.project(headers.len(), row, true);
    }

    pub fn toggle_changed(&mut self, width: usize, row: Option<&Difference>) {
        self.remember(row);
        self.changed_only = !self.changed_only;
        self.project(width, row, true);
    }

    pub fn project(&mut self, headers: usize, row: Option<&Difference>, force: bool) {
        let width = row.map_or(0, |r| {
            headers.max(
                r.left
                    .as_ref()
                    .or(r.right.as_ref())
                    .map_or(0, |value| value.values.len()),
            )
        });
        let restricted = self.changed_only && row.is_some_and(|r| r.kind == Kind::Changed);
        if !force && !restricted && !self.restricted && self.width == width {
            // No change to the projection. Preserve even a partial row offset.
            return;
        }
        if !self.term.is_empty() && (force || width != self.width) {
            self.matching.truncate(self.fixed);
            if width > headers {
                let needle = self.term.to_lowercase();
                self.matching.extend(
                    (headers..width)
                        .filter(|i| format!("额外列 {}", i + 1 - headers).contains(&needle)),
                );
            }
        }
        self.width = width;
        self.restricted = restricted;
        self.intersection.clear();
        if restricted
            && !self.term.is_empty()
            && let Some(row) = row
        {
            let (small, large) = if row.changed.len() <= self.matching.len() {
                (&row.changed, &self.matching)
            } else {
                (&self.matching, &row.changed)
            };
            self.intersection.extend(
                small
                    .iter()
                    .copied()
                    .filter(|index| large.binary_search(index).is_ok()),
            );
        }
        self.scroll = UniformListScrollHandle::default();
        if let Some(position) = self.view(row).nearest(self.anchor) {
            self.scroll
                .scroll_to_item_strict(position, ScrollStrategy::Top);
        }
    }
}

impl Desk {
    pub(super) fn fields_open(&self) -> bool {
        self.review.as_ref().is_some_and(|r| r.fields.open)
    }

    pub(super) fn open_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.searching() {
            self.cancel_navigation();
        }
        let Some(r) = &mut self.review else {
            return;
        };
        if r.comparison.summary.total_differences() == 0 {
            return;
        }
        r.fields.open = true;
        self.field_query.focus.focus(w, cx);
        self.edit_query_key("a", true, false, w, cx);
    }

    pub(super) fn close_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = &mut self.review {
            r.fields.open = false;
            r.fields
                .set_term(&r.comparison.headers, r.rows.get(r.selected), "");
        }
        self.field_query = Query::new(self.field_query.focus.clone());
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn sync_fields(&mut self) {
        if let Some(r) = &mut self.review
            && r.fields.open
        {
            r.fields.filter_names(
                &r.comparison.headers,
                r.rows.get(r.selected),
                &self.field_query.value,
                r.comparison.column_scope.as_ref(),
            );
        }
    }

    pub(super) fn fields_key(
        &mut self,
        key: &str,
        cmd: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.field_query.marked.is_some()
            || self.query.focus.is_focused(w) && self.query.marked.is_some()
        {
            return;
        }
        match key {
            "f" if cmd && shift => return self.open_fields(w, cx),
            "f" if cmd => self.open_lookup(Mode::Key, w, cx),
            "g" if cmd => self.open_lookup(Mode::Ordinal, w, cx),
            "f3" => return self.lookup_key(key, cmd, shift, w, cx),
            "escape" => self.close_fields(w, cx),
            "enter" if cmd => {
                if let Some(r) = &self.review {
                    let fields = r.fields.view(r.current());
                    if fields.len() == 1
                        && let Some(index) = fields.get(0)
                    {
                        self.open_field(index, w, cx);
                    }
                }
            }
            "enter" => self.focus.focus(w, cx),
            "up" | "down" | "pageup" | "pagedown" => {
                self.move_row(key.ends_with("down"), key.starts_with("page"), cx)
            }
            _ => return self.edit_query_key(key, cmd, shift, w, cx),
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn field_tools(&self, r: &Review, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let shortcut = if cfg!(target_os = "macos") {
            "按字段名筛选   Cmd + Shift + F"
        } else {
            "按字段名筛选   Ctrl + Shift + F"
        };
        let matched = r.fields.view(r.current()).len();
        let total = r.comparison.summary.count(r.kind);
        row()
            .flex_none()
            .h(px(46.))
            .border_t_1()
            .border_color(ui.paint(LINE))
            .px(px(9.))
            .gap(px(4.))
            .when(!r.fields.open, |tools| {
                tools
                    .child(
                        ui.ghost("fields-open")
                            .child(ui.icon(i::SEARCH, 15.))
                            .child("筛选字段")
                            .tooltip(ui.tip(shortcut))
                            .on_click(cx.listener(|view, _, w, cx| view.open_fields(w, cx))),
                    )
                    .child(
                        ui.text("点击字段定位差异或复制原值", 12., MUTED)
                            .truncate()
                            .flex_1(),
                    )
            })
            .when(r.fields.open, |tools| {
                tools
                    .child(
                        self.query_field(
                            Editor::Fields,
                            "搜索字段名".into(),
                            i::SEARCH,
                            self.field_query.error.is_some(),
                            cx,
                        )
                        .flex_1()
                        .tooltip(ui.tip(shortcut)),
                    )
                    .child(
                        ui.text(format!("{matched} 项"), 12., MUTED)
                            .w(px(51.))
                            .text_center()
                            .flex_none(),
                    )
                    .child(
                        ui.symbol("fields-close", i::X, "清除条件并关闭字段筛选   Esc")
                            .on_click(cx.listener(|view, _, w, cx| view.close_fields(w, cx))),
                    )
            })
            .child(ui.rule())
            .child(
                ui.symbol("row-up", i::ARROW_UP, "上一条列表记录   上键")
                    .when(r.position() == 0, |b| b.opacity(0.35).cursor_default())
                    .when(r.position() > 0, |b| {
                        b.on_click(cx.listener(|app, _, _, cx| app.move_row(false, false, cx)))
                    }),
            )
            .child(
                ui.symbol("row-down", i::ARROW_DOWN, "下一条列表记录   下键")
                    .when(r.position() + 1 >= total, |b| {
                        b.opacity(0.35).cursor_default()
                    })
                    .when(r.position() + 1 < total, |b| {
                        b.on_click(cx.listener(|app, _, _, cx| app.move_row(true, false, cx)))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_renamed_field_on_either_side_without_searching_excluded_columns() {
        let headers = vec!["金额".into(), "订单".into()];
        let scope = reconcile::ColumnScope {
            pairs: vec![
                reconcile::ColumnPair {
                    left: "金额".into(),
                    right: "PaidCNY".into(),
                },
                reconcile::ColumnPair {
                    left: "订单".into(),
                    right: "单号".into(),
                },
            ],
            keys: vec!["订单".into()],
            ignored_left: vec!["旧编号".into()],
            ignored_right: vec!["时间".into()],
        };
        let mut fields = Fields::new(headers.len(), None);
        for (term, expected) in [
            ("金额", vec![0]),
            ("paid", vec![0]),
            ("单号", vec![1]),
            ("时间", vec![]),
            ("旧编号", vec![]),
        ] {
            fields.filter_names(&headers, None, term, Some(&scope));
            assert_eq!(fields.matching, expected);
        }
    }
    use reconcile::Row;
    use std::rc::Rc;

    fn change(columns: &[usize]) -> Difference {
        Difference {
            kind: Kind::Changed,
            left: None,
            right: None,
            changed: columns.to_vec(),
            issue: String::new(),
        }
    }

    #[test]
    fn clearing_a_filter_keeps_column_450_visible_across_ten_records() {
        let headers: Vec<_> = (1..=500).map(|i| format!("字段_{i}")).collect();
        let row = change(&[1, 449]);
        let mut fields = Fields::new(500, Some(&row));
        fields.set_term(&headers, Some(&row), "字段_450");
        assert_eq!(fields.view(Some(&row)).get(0), Some(449));
        fields.set_term(&headers, Some(&row), "不存在");
        assert_eq!(fields.view(Some(&row)).len(), 0);
        fields.set_term(&headers, Some(&row), "");
        let original = fields.scroll.clone();
        for _ in 0..10 {
            fields.remember(Some(&row));
            fields.project(500, Some(&row), false);
            assert_eq!(fields.anchor, 449);
            assert!(Rc::ptr_eq(&original.0, &fields.scroll.0));
        }
        assert_eq!(
            original
                .0
                .borrow()
                .deferred_scroll_to_item
                .unwrap()
                .item_index,
            449
        );
    }

    #[test]
    fn changed_only_intersects_names_and_reuses_the_header_matches() {
        let headers: Vec<_> = (1..=16_384).map(|n| format!("Field_{n}")).collect();
        let pair = change(&[0, 16383]);
        let next = change(&[40, 41]);
        let mut fields = Fields::new(headers.len(), Some(&pair));
        fields.set_term(&headers, Some(&pair), "fIeLd_16384");
        let matched = fields.matching.as_ptr();
        fields.toggle_changed(headers.len(), Some(&pair));
        assert_eq!(fields.view(Some(&pair)).get(0), Some(16383));
        fields.remember(Some(&pair));
        fields.project(headers.len(), Some(&next), false);
        assert_eq!(fields.view(Some(&next)).len(), 0);
        fields.toggle_changed(headers.len(), Some(&next));
        assert_eq!(fields.view(Some(&next)).get(0), Some(16383));
        assert_eq!(fields.matching.as_ptr(), matched);
        fields.set_term(&headers, Some(&next), "");
        assert_eq!(fields.anchor, 16383);
    }

    #[test]
    fn missing_records_and_extra_fields_do_not_leak_between_rows() {
        let headers = vec!["A".into()];
        let mut extra = change(&[]);
        extra.kind = Kind::Conflict;
        extra.right = Some(Row {
            record: 9,
            values: vec!["A".into(), "B".into()],
        });
        let regular = change(&[0]);
        let mut fields = Fields::new(1, None);
        fields.set_term(&headers, None, "额外列");
        fields.project(1, Some(&extra), false);
        assert_eq!(fields.view(Some(&extra)).get(0), Some(1));
        fields.project(1, None, false);
        assert_eq!(fields.view(None).len(), 0);
        fields.project(1, Some(&regular), false);
        assert_eq!(fields.view(Some(&regular)).len(), 0);
    }

    #[test]
    fn sparse_projection_restores_the_closest_column() {
        let view = View::Subset(&[2, 8, 13]);
        assert_eq!(view.nearest(1), Some(0));
        assert_eq!(view.nearest(6), Some(1));
        assert_eq!(view.nearest(11), Some(2));
        assert_eq!(view.nearest(14), Some(2));
        assert_eq!(View::All(0).nearest(3), None);
        assert_eq!(View::Subset(&[]).nearest(0), None);
    }
}
