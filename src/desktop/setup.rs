use gpui::{
    ClipboardEntry, Context, Div, ExternalPaths, FontWeight, ScrollStrategy,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use reconcile::{Input, Preview};
use std::{collections::HashMap, path::PathBuf};

use super::{
    Desk,
    guide::Step,
    icons as i,
    key_model::{ColumnFilter, SAMPLES, SampleCheck, SampleKeys},
    lookup::Query,
    read_format::{card_format, preview_error},
    style::*,
    work::{Output, TaskType},
};
use crate::sample;

const LABELS: [&str; 2] = ["原表", "新表"];

// Keep the identifying suffix visible when long names share a prefix.
// Let GPUI fit the leading text to the actual font and available width.
pub(super) fn header_label(ui: Theme, name: &str, color: Tone) -> Div {
    let tail = if name.ends_with(|ch: char| ch.is_ascii()) {
        4
    } else {
        2
    };
    with_suffix(ui, name, color, tail)
}

pub(super) fn with_suffix(ui: Theme, name: &str, color: Tone, tail: usize) -> Div {
    let cut = if name.chars().nth(tail.max(7)).is_some() {
        name.char_indices()
            .rev()
            .nth(tail - 1)
            .map_or(name.len(), |(i, _)| i)
    } else {
        name.len()
    };
    let (head, end) = name.split_at(cut);
    row()
        .overflow_hidden()
        .font_weight(FontWeight::MEDIUM)
        .child(ui.text(visible(head, 255), 14., color).truncate())
        .when(!end.is_empty(), |r| {
            r.child(ui.text(visible(end, tail), 14., color).flex_none())
        })
}

pub(super) struct Source {
    pub(super) input: Input,
    pub(super) preview: Result<Preview, String>,
    pub(super) regular_file: bool,
    samples: SampleKeys,
    // Resolve matching column names once, even when the two input orders differ.
    positions: HashMap<String, usize>,
}

impl Source {
    pub(super) fn open(input: Input) -> Self {
        let regular_file = input.path.is_file();
        let mut preview = if regular_file {
            reconcile::preview(&input, SAMPLES).map_err(|e| preview_error(&e))
        } else {
            Err("请提供可读取的普通文件，不能使用目录或设备。".to_string())
        };
        let mut positions = HashMap::new();
        let mut samples = SampleKeys::default();
        if let Ok(data) = &mut preview {
            for (i, name) in data.headers.iter().enumerate() {
                positions.insert(name.clone(), i);
            }
            samples = SampleKeys::new(&data.rows, data.headers.len());
            // The engine still compares the original bytes, including controls.
            for record in &mut data.rows {
                for cell in &mut record.values {
                    *cell = compact(cell, 180);
                }
            }
        }
        Self {
            input,
            preview,
            regular_file,
            positions,
            samples,
        }
    }

    pub(super) fn name(&self) -> String {
        self.input
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub(super) fn title(&self, ui: Theme) -> Div {
        with_suffix(ui, &self.name(), INK, 9)
    }

    pub(super) fn description(&self) -> String {
        let name = visible(&self.name(), 255);
        match &self.preview {
            Ok(p) => format!(
                "{name}\n{}  ·  {} 列  ·  {}  ·  {}",
                bytes(p.bytes),
                number(p.headers.len() as u64),
                self.input.encoding.label(),
                delimiter_name(Some(p.delimiter)),
            ),
            Err(issue) => format!("{name}\n{}", compact(issue, 130)),
        }
    }

    fn check(&self, headers: &[String], selection: &[usize]) -> SampleCheck {
        self.samples.check(
            selection
                .iter()
                .filter_map(|&index| self.positions.get(&headers[index]).copied()),
        )
    }

    pub(super) fn blank(&self, name: &str, index: usize) -> bool {
        self.positions
            .get(name)
            .is_some_and(|&col| self.samples.blank(col, index))
    }

    pub(super) fn sample_value(&self, name: &str, index: usize) -> Option<&str> {
        let col = *self.positions.get(name)?;
        self.preview
            .as_ref()
            .ok()?
            .rows
            .get(index)?
            .values
            .get(col)
            .map(String::as_str)
    }
}

pub(super) fn delimiter_name(delimiter: Option<u8>) -> &'static str {
    match delimiter {
        Some(b',') => "逗号",
        Some(b'\t') => "制表符",
        Some(b';') => "分号",
        Some(b'|') => "竖线",
        _ => "自动识别",
    }
}

fn mismatch(left: &Source, right: &Source) -> Option<String> {
    let l = left.preview.as_ref().ok()?;
    let r = right.preview.as_ref().ok()?;
    let missing = |table: &Preview, other: &Source| {
        table
            .headers
            .iter()
            .filter(|h| !other.positions.contains_key(*h))
            .take(3)
            .map(|h| compact(h, 30))
            .collect::<Vec<_>>()
            .join("、")
    };
    let a = missing(l, right);
    let b = missing(r, left);
    if a.is_empty() && b.is_empty() {
        return None;
    }
    let mut issues = vec![];
    if !a.is_empty() {
        issues.push(format!("新表缺少「{a}」"));
    }
    if !b.is_empty() {
        issues.push(format!("原表缺少「{b}」"));
    }
    Some(format!(
        "{}。请检查分隔符，或在「对比范围」中配对、排除列。",
        issues.join("，")
    ))
}

impl Desk {
    fn browse(&mut self, side: usize, multiple: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.guide.is_practice() {
            return self.leave_guide(w, cx);
        }
        if self.job.is_some() || self.native_dialog {
            return;
        }
        self.native_dialog = true;
        self.focus.focus(w, cx);
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(w)
            .set_title(if multiple {
                "选择原表和新表"
            } else if side == 0 {
                "选择原表"
            } else {
                "选择新表"
            })
            .add_filter("CSV、TSV 文件", &["csv", "tsv", "txt", "psv"])
            .add_filter("所有文件", &["*"]);
        cx.spawn(async move |this, cx| {
            let chosen = if multiple {
                dialog.pick_files().await
            } else {
                dialog.pick_file().await.map(|p| vec![p])
            };
            let _ = this.update(cx, |view, cx| {
                view.native_dialog = false;
                if let Some(files) = chosen {
                    view.place_files(
                        side,
                        files.iter().map(|p| p.path().to_path_buf()).collect(),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn place_files(&mut self, side: usize, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.guide.is_practice() {
            self.notice(
                i::CIRCLE_ALERT,
                "练习只使用订单示例，请先返回原工作区",
                None,
                cx,
            );
            return;
        }
        self.discard_guide(cx);
        if self.job.is_some()
            || self.native_dialog
            || self.dialog.is_some()
            || self.scope_editor.is_some()
            || self.review.is_some()
        {
            return;
        }
        if let [path] = paths.as_slice()
            && super::rule_flow::is_rule_drop(path)
        {
            return self.load_rule(path.clone(), cx);
        }
        if paths.iter().any(|p| super::rule_flow::is_json(p)) {
            return self.error(
                "请单独拖入一份 .rowlens.json 规则。其他 JSON 规则请用「载入规则」打开。",
                cx,
            );
        }
        if paths.is_empty() || paths.len() > 2 {
            return self.error("请一次放入一份或两份表格。", cx);
        }
        let start = if paths.len() == 2 { 0 } else { side };
        self.load(
            paths
                .into_iter()
                .enumerate()
                .map(|(i, p)| (i + start, Input::new(p)))
                .collect(),
            false,
            cx,
        );
    }

    pub(super) fn open_sample(&mut self, auto: bool, cx: &mut Context<Self>) {
        if self.job.is_some() || self.native_dialog {
            return;
        }
        match sample::create() {
            Ok(sample) => {
                let inputs = [sample::BEFORE, sample::AFTER]
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| (i, Input::new(sample.path().join(f))))
                    .collect();
                self.reset(cx);
                self.sample = Some(sample);
                self.load(inputs, auto, cx);
            }
            Err(err) => self.error(format!("无法载入示例。{err}"), cx),
        }
    }

    fn load(&mut self, inputs: Vec<(usize, Input)>, auto: bool, cx: &mut Context<Self>) {
        self.launch(TaskType::Preview, cx, move |cancel, _| {
            let mut files = Vec::new();
            for (index, input) in inputs {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                files.push((index, Source::open(input)));
            }
            Ok(Output::Previews(files, auto))
        });
    }

    pub(super) fn ready(
        &mut self,
        sources: Vec<(usize, Source)>,
        auto: bool,
        cx: &mut Context<Self>,
    ) {
        // A newly readable second file keeps keys selected on the first.
        // Replacing a previously valid source starts a fresh comparison.
        let mut names = if sources.len() == 1
            && self.sources[sources[0].0]
                .as_ref()
                .is_none_or(|s| s.preview.is_err())
        {
            self.key_names()
        } else {
            Vec::new()
        };
        for (side, source) in sources {
            self.sources[side] = Some(source)
        }
        let changed_scope = self.projection.is_some();
        self.reset_preview();
        if self.release_unused_sample() == 2 {
            if self.guide.step == Step::Sample {
                self.guide.step = Step::Order;
            } else {
                names = sample::KEYS.iter().map(|key| key.to_string()).collect();
            }
        }
        self.restore_keys(&names);
        if self.show_failed_source(cx) {
            return;
        }
        if auto {
            self.compare(cx);
        } else if changed_scope {
            self.notice(
                i::CIRCLE_ALERT,
                "来源已改变，已清除自定义对比范围",
                None,
                cx,
            );
        }
    }

    pub(super) fn release_unused_sample(&mut self) -> usize {
        if let Some(dir) = self.sample.as_ref() {
            let original = self
                .sources
                .iter()
                .flatten()
                .filter(|s| s.input.path.starts_with(dir.path()))
                .count();
            if original == 0 {
                self.sample = None;
            }
            return original;
        }
        0
    }

    pub(super) fn has_input_error(&self) -> bool {
        self.header_error.is_some() || self.sources.iter().flatten().any(|s| s.preview.is_err())
    }

    pub(super) fn headers(&self) -> &[String] {
        if let Some(scope) = &self.projection {
            return &scope.names;
        }
        self.sources
            .iter()
            .flatten()
            .find_map(|s| s.preview.as_ref().ok())
            .map_or(&[], |p| p.headers.as_slice())
    }

    pub(super) fn reset_preview(&mut self) {
        self.set_projection(None);
    }

    pub(super) fn set_projection(&mut self, plan: Option<super::column_model::Projection>) {
        self.projection = plan;
        self.recheck_scope = false;
        self.preview_index = 0;
        let width = self.headers().len();
        self.order.reset(width);
        self.order_scroll = UniformListScrollHandle::default();
        self.checks = Default::default();
        self.columns = ColumnFilter::new(width);
        self.column_query = Query::new(self.column_query.focus.clone());
        self.preview_scroll = UniformListScrollHandle::default();
        self.header_error = match &self.sources {
            [Some(a), Some(b)] if self.projection.is_none() => mismatch(a, b),
            _ => None,
        };
    }

    pub(super) fn key_names(&self) -> Vec<String> {
        let headers = self.headers();
        self.order
            .indices()
            .iter()
            .filter_map(|&i| headers.get(i))
            .cloned()
            .collect()
    }

    pub(super) fn header_tip(&self, index: usize) -> String {
        let name = &self.headers()[index];
        let Some(plan) = &self.projection else {
            return format!("第 {} 列  ·  {}", index + 1, compact(name, 200));
        };
        format!(
            "原表 #{}   {}\n新表 #{}   {}",
            plan.columns.left[index] + 1,
            compact(name, 140),
            plan.columns.right[index] + 1,
            compact(self.source_name(1, index), 140)
        )
    }

    pub(super) fn key_description(&self) -> String {
        let headers = self.headers();
        let mut names = self
            .order
            .indices()
            .iter()
            .take(5)
            .filter_map(|&i| headers.get(i))
            .map(|s| compact(s, 32))
            .collect::<Vec<_>>()
            .join("  +  ");
        if self.order.indices().len() > 5 {
            names.push_str(&format!(" 等 {} 列", self.order.indices().len()));
        }
        names
    }

    pub(super) fn ready_to_compare(&self) -> bool {
        self.job.is_none()
            && !self.order.indices().is_empty()
            && !self.has_input_error()
            && self.sources.iter().all(Option::is_some)
    }

    fn swap(&mut self, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let names: Vec<_> = self
            .order
            .indices()
            .iter()
            .map(|&i| self.source_name(1, i).to_owned())
            .collect();
        let plan = if let (Some(scope), Some([a, b])) = (&self.projection, self.tables()) {
            match super::column_model::Projection::resolve([b, a], &names, scope.reverse_rules()) {
                Ok(plan) => plan,
                Err(error) => return self.error(error, cx),
            }
        } else {
            None
        };
        self.sources.swap(0, 1);
        let recheck = self.recheck_scope;
        self.set_projection(plan);
        self.recheck_scope = recheck;
        self.restore_keys(&names);
        cx.notify();
    }

    pub(super) fn restore_keys(&mut self, names: &[String]) {
        if let Some(plan) = &self.projection {
            for &index in &plan.columns.keys {
                self.order.toggle(index);
            }
        } else if let Some(src) = self.sources.iter().flatten().find(|s| s.preview.is_ok()) {
            for &index in names.iter().filter_map(|name| src.positions.get(name)) {
                self.order.toggle(index);
            }
        }
        self.update_checks();
    }

    pub(super) fn update_checks(&mut self) {
        let headers = self.headers();
        self.checks = std::array::from_fn(|side| {
            self.sources[side]
                .as_ref()
                .filter(|_| self.header_error.is_none())
                .map_or_else(SampleCheck::default, |src| {
                    if let Some(plan) = &self.projection {
                        let indices = if side == 0 {
                            &plan.columns.left
                        } else {
                            &plan.columns.right
                        };
                        src.samples
                            .check(self.order.indices().iter().map(|&i| indices[i]))
                    } else {
                        src.check(headers, self.order.indices())
                    }
                })
        });
    }

    pub(super) fn sync_columns(&mut self) {
        if self.scope_editor.is_some() {
            self.sync_scope();
            return;
        }
        let value = &self.column_query.value;
        let updated = if let Some(plan) = &self.projection {
            self.columns.update_names(&plan.names, value, |i, query| {
                plan.aliases
                    .get(&i)
                    .is_some_and(|alias| alias.to_lowercase().contains(query))
            })
        } else {
            let headers = self
                .sources
                .iter()
                .flatten()
                .find_map(|s| s.preview.as_ref().ok())
                .map_or(&[][..], |p| p.headers.as_slice());
            self.columns.update(headers, value)
        };
        if updated {
            self.preview_scroll = UniformListScrollHandle::default();
            self.scroll_preview();
        }
    }

    pub(super) fn clear_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.column_query = Query::new(self.column_query.focus.clone());
        self.column_query.focus.focus(w, cx);
        w.notify_text_input_changed(&self.column_query.focus);
        self.sync_columns();
        cx.notify();
    }

    fn scroll_preview(&self) {
        if self.columns.current().is_some() {
            self.preview_scroll
                .scroll_to_item(self.columns.cursor, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn reveal_column(&mut self, index: usize) {
        if let Ok(visible) = self.columns.visible.binary_search(&index) {
            self.columns.cursor = visible;
            self.scroll_preview();
        }
    }

    pub(super) fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.headers().len() || self.job.is_some() {
            return;
        }
        self.reveal_column(index);
        self.order.toggle(index);
        if matches!(self.guide.step, Step::Order | Step::Line | Step::Compare) {
            match self.order.indices() {
                [] => self.guide.step = Step::Order,
                [0] => {
                    self.guide.step = Step::Line;
                    self.reveal_column(1);
                }
                [0, 1] => self.guide.step = Step::Compare,
                _ => self.discard_guide(cx),
            }
        }
        self.scroll_order();
        self.update_checks();
        cx.notify();
    }

    pub(super) fn setup_key(
        &mut self,
        key: &str,
        cmd: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = usize::from(self.sources[0].is_some() && self.sources[1].is_none());
        let editing = self.column_query.focus.is_focused(w);
        let reordering = self.order_focus.is_focused(w);
        if editing && self.column_query.marked.is_some() {
            return;
        }
        self.sync_columns();
        let current = self.columns.current();
        let order_index = if reordering {
            Some(self.order.cursor)
        } else {
            current
                .and_then(|index| self.order.rank(index))
                .map(|n| n - 1)
        };
        match key {
            "f7" | "f8" => self.read_settings(usize::from(key == "f8"), w, cx),
            "f" if cmd && !self.headers().is_empty() => {
                self.column_query.focus.focus(w, cx);
                return self.edit_query_key("a", true, false, w, cx);
            }
            "f6" if !self.order.indices().is_empty() => {
                if reordering {
                    self.focus.focus(w, cx);
                } else {
                    self.order_focus.focus(w, cx);
                    self.scroll_order();
                }
            }
            "escape"
                if editing
                    && (!self.column_query.value.is_empty()
                        || self.column_query.error.is_some()) =>
            {
                self.clear_filter(w, cx)
            }
            "escape" if editing || reordering => self.focus.focus(w, cx),
            "enter" if cmd => self.compare(cx),
            "enter" if editing => {
                if let Some(index) = current
                    && self.column_query.error.is_none()
                {
                    self.toggle(index, cx);
                }
            }
            "up" | "down" if shift => {
                if let Some(position) = order_index {
                    self.move_key(position, key == "down", cx);
                }
            }
            "up" | "down" if reordering => {
                self.order.cursor = if key == "down" {
                    (self.order.cursor + 1).min(self.order.indices().len().saturating_sub(1))
                } else {
                    self.order.cursor.saturating_sub(1)
                };
                self.scroll_order();
            }
            "up" | "down" if current.is_some() => {
                if !editing {
                    self.focus.focus(w, cx);
                }
                self.columns.cursor = if key == "down" {
                    (self.columns.cursor + 1).min(self.columns.visible.len() - 1)
                } else {
                    self.columns.cursor.saturating_sub(1)
                };
                self.scroll_preview();
            }
            "backspace" | "delete" if reordering => self.remove_key(self.order.cursor, w, cx),
            "space" if self.focus.is_focused(w) => {
                if let Some(index) = current {
                    self.toggle(index, cx);
                }
            }
            _ if editing => return self.edit_query_key(key, cmd, shift, w, cx),
            "o" if cmd && shift => self.open_sample(false, cx),
            "o" if cmd => self.browse(side, true, w, cx),
            "1" | "2" if cmd => self.browse(usize::from(key == "2"), false, w, cx),
            "v" if cmd => {
                if let Some(data) = cx.read_from_clipboard() {
                    let files = data
                        .entries()
                        .iter()
                        .find_map(|entry| match entry {
                            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            data.text()
                                .unwrap_or_default()
                                .lines()
                                .take(3)
                                .map(|s| PathBuf::from(s.trim().trim_matches('"')))
                                .collect()
                        });
                    self.place_files(side, files, cx);
                }
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}

impl Desk {
    pub(super) fn setup_view(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let is_empty = self.sources.iter().all(Option::is_none);
        let dense = self.compact;
        let content = col()
            .w_full()
            .flex_1()
            .items_center()
            .px(px(if dense { 18. } else { 32. }))
            .py(px(if dense { 14. } else { 24. }));
        if is_empty {
            return content
                .justify_center()
                .child(self.welcome(cx))
                .child(self.privacy());
        }
        let ready = self.ready_to_compare();
        content.child(
            col()
                .w_full()
                .max_w(px(1160.))
                .flex_1()
                .gap(px(if dense { 10. } else { 18. }))
                .child(
                    row()
                        .flex_none()
                        .gap(px(10.))
                        .child(self.file_panel(0, cx))
                        .child(
                            ui.symbol("swap", i::ARROW_RIGHT_LEFT, "交换原表和新表")
                                .on_click(cx.listener(|view, _, _, cx| view.swap(cx))),
                        )
                        .child(self.file_panel(1, cx)),
                )
                .child(self.preview_panel(cx))
                .child(
                    row()
                        .flex_none()
                        .gap(px(9.))
                        .child(self.sample_status(cx))
                        .child(self.workspace_button(cx))
                        .child(
                            ui.ghost("restart")
                                .child(ui.icon(i::ROTATE_CCW, 15.))
                                .child("重新选择")
                                .on_click(cx.listener(|view, _, _, cx| view.reset(cx))),
                        )
                        .child(
                            ui.primary("compare", ready)
                                .map(|button| self.guide.mark(Step::Compare, button))
                                .child("开始对账")
                                .child(
                                    ui.icon(i::ARROW_RIGHT, 16.).text_color(ui.paint(if ready {
                                        ON_GREEN
                                    } else {
                                        MUTED
                                    })),
                                )
                                .when(ready, |b| {
                                    b.on_click(cx.listener(|app, _, _, cx| app.compare(cx)))
                                }),
                        ),
                ),
        )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let dense = self.compact;
        col()
            .w_full()
            .max_w(px(916.))
            .gap(px(if dense { 15. } else { 24. }))
            .child(
                row()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        col()
                            .gap(px(6.))
                            .child(ui.title("选择两份表格", if dense { 24. } else { 29. }))
                            .child(ui.text("按匹配列对齐记录，行和列的顺序可以不同。", 14., MUTED)),
                    )
                    .child(
                        ui.button("open-pair")
                            .child(ui.icon(i::FOLDER_OPEN, 16.))
                            .child("同时选择两份")
                            .on_click(cx.listener(|app, _, w, cx| app.browse(0, true, w, cx))),
                    ),
            )
            .child(
                row()
                    .gap(px(20.))
                    .child(self.drop_area(0, cx))
                    .child(self.drop_area(1, cx)),
            )
            .child(
                row()
                    .gap(px(14.))
                    .p(px(if dense { 13. } else { 18. }))
                    .rounded(px(13.))
                    .border_1()
                    .border_color(ui.paint(LINE))
                    .bg(ui.paint(HEADER))
                    .child(
                        row()
                            .size(px(38.))
                            .justify_center()
                            .bg(ui.paint(PAPER))
                            .rounded(px(9.))
                            .text_color(ui.paint(GREEN))
                            .child(ui.icon(i::TABLE2, 19.).text_color(ui.paint(GREEN))),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(3.))
                            .child(ui.title("试用订单示例", 14.))
                            .child(ui.text(
                                if self.guide.showing() {
                                    "用两列区分同一订单里的不同商品。"
                                } else {
                                    "用两份订单练习组合键匹配，查看价格变动和重复记录。"
                                },
                                13.,
                                MUTED,
                            )),
                    )
                    .child(
                        ui.button("sample")
                            .map(|button| self.guide.mark(Step::Sample, button))
                            .child("载入示例")
                            .child(ui.icon(i::ARROW_RIGHT, 15.))
                            .on_click(cx.listener(|view, _, _, cx| view.open_sample(false, cx))),
                    ),
            )
    }

    fn privacy(&self) -> Div {
        let ui = self.theme;
        let pending = self.job.is_some();
        row()
            .flex_none()
            .mt(px(if self.compact { 14. } else { 26. }))
            .gap(px(7.))
            .text_color(ui.paint(MUTED))
            .child(ui.icon(
                if pending {
                    i::FILE_SEARCH
                } else {
                    i::SHIELD_CHECK
                },
                15.,
            ))
            .child(ui.text(
                if pending {
                    "正在读取表头和样本…"
                } else {
                    "仅本机处理，保留原文件   ·   自动识别逗号、制表符、分号和竖线"
                },
                13.,
                MUTED,
            ))
    }

    fn drop_area(&self, side: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let dense = self.compact;
        let art = if side == 0 { i::BEFORE } else { i::AFTER };
        let accent = if side == 0 { PURPLE } else { GREEN };
        let tint = if side == 0 { LILAC } else { MINT };
        ui.clickable(("drop", side))
            .relative()
            .flex_1()
            .flex_col()
            .justify_center()
            .gap(px(if dense { 6. } else { 12. }))
            .h(px(if dense { 222. } else { 294. }))
            .rounded(px(16.))
            .border_1()
            .bg(ui.paint(PAPER))
            .border_color(ui.paint(LINE))
            .shadow_sm()
            .hover(move |style| style.border_color(ui.paint(accent)))
            .active(move |style| style.bg(ui.paint(tint)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| {
                s.border_color(ui.paint(accent)).bg(ui.paint(tint))
            })
            .on_drop(cx.listener(move |app, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                app.place_files(side, files.paths().to_vec(), cx);
            }))
            .on_click(cx.listener(move |app, _, w, cx| app.browse(side, false, w, cx)))
            .child(div().absolute().top(px(16.)).left(px(16.)).child(ui.tag(
                if side == 0 {
                    "A   原表"
                } else {
                    "B   新表"
                },
                side,
            )))
            .child(
                ui.icon(art, if dense { 128. } else { 168. })
                    .text_color(ui.paint(accent))
                    .h(px(if dense { 80. } else { 104. })),
            )
            .child(
                col()
                    .items_center()
                    .gap(px(4.))
                    .child(ui.title(format!("拖入{}", LABELS[side]), 18.))
                    .child(ui.text("CSV 或 TSV 文件，导入后可选择编码", 13., MUTED)),
            )
            .child(
                row()
                    .mt(px(4.))
                    .h(px(34.))
                    .gap(px(7.))
                    .rounded(px(8.))
                    .px(px(14.))
                    .bg(ui.paint(tint))
                    .text_color(ui.paint(accent))
                    .child(ui.icon(i::PLUS, 15.).text_color(ui.paint(accent)))
                    .child(
                        ui.text("选择文件", 13., accent)
                            .font_weight(FontWeight::MEDIUM),
                    ),
            )
    }

    fn file_panel(&self, side: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let accent = if side == 0 { PURPLE } else { GREEN };
        let tint = if side == 0 { LILAC } else { MINT };
        let file = self.sources[side].as_ref();
        let h = if self.compact { 68. } else { 82. };
        ui.clickable(("file", side))
            .flex_1()
            .gap(px(12.))
            .h(px(h))
            .px(px(14.))
            .border_1()
            .rounded(px(11.))
            .border_color(ui.paint(LINE))
            .bg(ui.paint(PAPER))
            .hover(move |s| s.border_color(ui.paint(accent)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| {
                s.border_color(ui.paint(accent)).bg(ui.paint(tint))
            })
            .on_drop(cx.listener(move |app, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                app.place_files(side, files.paths().to_vec(), cx);
            }))
            .on_click(cx.listener(move |app, _, w, cx| app.browse(side, false, w, cx)))
            .child(ui.tag(
                if side == 0 {
                    "A   原表"
                } else {
                    "B   新表"
                },
                side,
            ))
            .when(file.is_none(), |panel| {
                panel
                    .child(ui.icon(i::PLUS, 16.))
                    .child(ui.text("点击选择，或拖入文件", 14., TEXT))
            })
            .when_some(file, |panel, s| {
                let (summary, delim, fg) = match &s.preview {
                    Ok(p) => (
                        if self.compact {
                            format!("{} 列", number(p.headers.len() as u64))
                        } else {
                            format!(
                                "{}  ·  {} 列",
                                bytes(p.bytes),
                                number(p.headers.len() as u64)
                            )
                        },
                        Some(p.delimiter),
                        MUTED,
                    ),
                    Err(_) => ("无法预览".to_string(), s.input.delimiter, RED),
                };
                panel
                    .child(
                        col()
                            .flex_1()
                            .child(
                                s.title(ui)
                                    .id(("source-name", side))
                                    .tooltip(ui.tip(s.description())),
                            )
                            .child(
                                row()
                                    .gap(px(9.))
                                    .child(ui.text(summary, 12., fg).truncate())
                                    .when(!s.regular_file, |r| {
                                        r.child(ui.text("点击重选文件", 12., MUTED))
                                    })
                                    .when(s.regular_file, |r| {
                                        r.child(
                                            ui.ghost(("delimiter", side))
                                                .flex_none()
                                                .h(px(23.))
                                                .gap(px(3.))
                                                .px(px(5.))
                                                .bg(ui.paint(if s.preview.is_ok() {
                                                    CANVAS
                                                } else {
                                                    SAND
                                                }))
                                                .child(ui.text(
                                                    card_format(s.input.encoding, delim),
                                                    12.,
                                                    if s.preview.is_ok() { TEXT } else { AMBER },
                                                ))
                                                .child(ui.icon(i::CHEVRON_DOWN, 12.))
                                                .tooltip(ui.tip(format!(
                                                    "设置{}编码与分隔符    F{}",
                                                    LABELS[side],
                                                    side + 7
                                                )))
                                                .on_click(cx.listener(move |view, _, w, cx| {
                                                    cx.stop_propagation();
                                                    view.read_settings(side, w, cx);
                                                })),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        ui.symbol(("remove", side), i::X, "移除此文件")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                cx.stop_propagation();
                                if view.job.is_none() {
                                    view.sources[side] = None;
                                    if view.projection.is_some() {
                                        view.notice(
                                            i::CIRCLE_ALERT,
                                            "来源已移除，已清除自定义对比范围",
                                            None,
                                            cx,
                                        );
                                    }
                                    view.reset_preview();
                                    cx.notify();
                                }
                            })),
                    )
                    .tooltip(ui.tip(compact(&s.name(), 180)))
            })
    }

    fn preview_panel(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let n = self.columns.visible.len();
        let total = self.headers().len();
        let samples = self
            .sources
            .iter()
            .flatten()
            .filter_map(|s| s.preview.as_ref().ok())
            .map(|p| p.rows.len())
            .max()
            .unwrap_or_default();
        let index = self.preview_index;
        let heading = if n == total {
            format!("列名  ·  {n}")
        } else {
            format!("列名  ·  {n} / {total}")
        };
        col()
            .flex_1()
            .gap(px(8.))
            .child(
                row()
                    .flex_none()
                    .gap(px(10.))
                    .h(px(34.))
                    .child(ui.title("选择匹配列", 18.).mr(px(4.)))
                    .when(total > 0, |r| {
                        r.child(
                            self.column_field(cx)
                                .w(px(if self.compact { 220. } else { 280. })),
                        )
                    })
                    .child(div().flex_1())
                    .when(self.tables().is_some(), |r| r.child(self.scope_button(cx)))
                    .when(samples > 0, |r| {
                        r.child(
                            ui.symbol("sample-prev", i::CHEVRON_LEFT, "上一条样本")
                                .opacity(if index > 0 { 1. } else { 0.3 })
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.preview_index = app.preview_index.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(ui.text(format!("样本 {} / {}", index + 1, samples), 13., TEXT))
                        .child(
                            ui.symbol("sample-next", i::CHEVRON_RIGHT, "下一条样本")
                                .opacity(if index + 1 < samples { 1. } else { 0.3 })
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.preview_index = (app.preview_index + 1).min(samples - 1);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when_some(self.header_error.as_ref(), |p, e| {
                p.child(
                    row()
                        .id("mismatch")
                        .gap(px(7.))
                        .flex_none()
                        .rounded(px(8.))
                        .bg(ui.paint(SAND))
                        .px(px(12.))
                        .py(px(6.))
                        .text_color(ui.paint(AMBER))
                        .child(ui.icon(i::CIRCLE_ALERT, 15.).text_color(ui.paint(AMBER)))
                        .child(ui.text(e.clone(), 13., AMBER).truncate())
                        .cursor_pointer()
                        .on_click(cx.listener(|view, _, w, cx| view.open_scope(w, cx)))
                        .tooltip(ui.tip(e.clone())),
                )
            })
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .gap(px(if self.compact { 12. } else { 16. }))
                    .child(
                        col()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(ui.paint(LINE))
                            .rounded(px(11.))
                            .bg(ui.paint(PAPER))
                            .child(
                                row()
                                    .flex_none()
                                    .bg(ui.paint(HEADER))
                                    .rounded_t(px(10.))
                                    .h(px(36.))
                                    .px(px(18.))
                                    .gap(px(12.))
                                    .child(ui.text(heading, 13., TEXT).flex_1())
                                    .child(ui.text("A   原表样本", 13., PURPLE).flex_1())
                                    .child(ui.text("B   新表样本", 13., GREEN).flex_1()),
                            )
                            .when(n == 0, |d| {
                                d.child(row().flex_1().justify_center().child(ui.text(
                                    if total == 0 {
                                        "暂无可预览的列"
                                    } else {
                                        "没有匹配的列名"
                                    },
                                    14.,
                                    MUTED,
                                )))
                            })
                            .when(n > 0, |d| {
                                d.child(
                                    uniform_list(
                                        "columns",
                                        n,
                                        cx.processor(
                                            |app, range: std::ops::Range<usize>, _, cx| {
                                                range.map(|ix| app.preview_row(ix, cx)).collect()
                                            },
                                        ),
                                    )
                                    .track_scroll(&self.preview_scroll)
                                    .with_decoration(super::scroll::Scrollbar::new(
                                        ui,
                                        &self.preview_scroll,
                                        cx,
                                    ))
                                    .flex_1()
                                    .min_h_0()
                                    .w_full(),
                                )
                            }),
                    )
                    .child(self.key_panel(cx)),
            )
    }

    fn preview_row(&self, ix: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let focus = self.from_keyboard && !self.order_active && self.columns.cursor == ix;
        let ix = self.columns.visible[ix];
        let h = &self.headers()[ix];
        let selected = self.order.rank(ix).is_some();
        row()
            .id(("column", ix))
            .when(ix < 2, |button| {
                self.guide
                    .mark(if ix == 0 { Step::Order } else { Step::Line }, button)
            })
            .w_full()
            .h(px(if self.compact { 36. } else { 43. }))
            .cursor_pointer()
            .border_b_1()
            .border_color(ui.paint(FAINT))
            .bg(ui.paint(if selected { SELECTED } else { PAPER }))
            .hover(|s| s.bg(ui.paint(HOVER)))
            .on_click(cx.listener(move |app, _, w, cx| {
                if !app.column_query.focus.is_focused(w) {
                    app.focus.focus(w, cx);
                }
                app.toggle(ix, cx);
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
                    .pl(px(15.))
                    .pr(px(18.))
                    .gap(px(12.))
                    .child(
                        row()
                            .flex_1()
                            .gap(px(12.))
                            .child(ui.check(selected))
                            .child(self.scope_label(ix, h, if selected { GREEN } else { INK })),
                    )
                    .children(self.sources.iter().enumerate().map(|(side, slot)| {
                        let source_name = self.source_name(side, ix);
                        let cell = slot
                            .as_ref()
                            .and_then(|src| src.sample_value(source_name, self.preview_index));
                        let blank = slot
                            .as_ref()
                            .is_some_and(|s| s.blank(source_name, self.preview_index));
                        let repeated = self.checks[side].repeated & (1 << self.preview_index) != 0;
                        let affected = selected && (blank || repeated);
                        let label = if blank {
                            "空值"
                        } else {
                            cell.unwrap_or("—")
                        };
                        row()
                            .flex_1()
                            .gap(px(5.))
                            .when(affected, |r| {
                                r.child(ui.icon(i::CIRCLE_ALERT, 14.).text_color(ui.paint(AMBER)))
                            })
                            .child(
                                ui.text(
                                    label.to_owned(),
                                    14.,
                                    if affected {
                                        AMBER
                                    } else if blank || cell.is_none() {
                                        MUTED
                                    } else {
                                        TEXT
                                    },
                                )
                                .truncate(),
                            )
                    })),
            )
            .when(!self.guide.showing(), |row| {
                row.tooltip(ui.tip(self.header_tip(ix)))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_follow_header_names_after_reordering() {
        let dir = sample::create().unwrap();
        let first = Source::open(Input::new(dir.path().join(sample::BEFORE)));
        let second = Source::open(Input::new(dir.path().join(sample::AFTER)));
        assert!(mismatch(&first, &second).is_none());
        assert_eq!(first.sample_value("商品名称", 0), Some("白瓷手冲壶"));
        assert_eq!(second.sample_value("商品名称", 0), Some("旅行笔记本"));
        assert_eq!(second.sample_value("数量", 0), Some("1"));
        assert_eq!(first.sample_value("未知列", 0), None);
        assert_eq!(first.sample_value("商品名称", 8), None);
        let headers = &first.preview.as_ref().unwrap().headers;
        for source in [&first, &second] {
            assert_eq!(source.check(headers, &[0]).groups, 2);
            assert_eq!(source.check(headers, &[1, 0]).groups, 0);
        }
        // The ninth after-record repeats row 8, outside the preview.
        assert_eq!(second.check(headers, &[0, 1]).rows, SAMPLES);
        let position = |label| headers.iter().position(|h| h == label).unwrap();
        assert_eq!(second.check(headers, &[position("商品名称")]).groups, 0);
        assert_eq!(second.check(headers, &[position("数量")]).groups, 3);
    }

    #[test]
    fn checks_unclipped_samples_without_reading_the_source_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.csv");
        let prefix = "编号".repeat(1_000);
        std::fs::write(
            &path,
            format!("id|line\n{prefix}01|01\n{prefix}02|01\n{prefix}01|02\n{prefix}01|\n"),
        )
        .unwrap();
        let source = Source::open(Input::new(path.clone()));
        std::fs::remove_file(path).unwrap();
        let headers = &source.preview.as_ref().unwrap().headers;
        assert_eq!(source.sample_value("id", 0), source.sample_value("id", 1));
        assert_eq!(source.check(headers, &[0]).repeated, 0b1101);
        let pair = source.check(headers, &[0, 1]);
        assert_eq!(pair.repeated, 0);
        assert_eq!(pair.blank, 0b1000);
        assert_eq!(pair.next_issue(3), Some(3));
        assert!(!source.blank("id", 3));
        assert!(source.blank("line", 3));
    }

    #[test]
    fn mismatch_reports_both_missing_header_sets() {
        let dir = tempfile::tempdir().unwrap();
        let sample = |name: &str, header: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, header).unwrap();
            Source::open(Input::new(path))
        };
        let a = sample("a.csv", "订单号,金额,城市\n");
        let b = sample("b.csv", "订单号,金额,门店\n");
        let diagnostic = mismatch(&a, &b).unwrap();
        assert!(diagnostic.contains("原表缺少「门店」"));
        assert!(diagnostic.contains("新表缺少「城市」"));
    }
}
