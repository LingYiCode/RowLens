use gpui::{
    ClipboardEntry, Context, Div, ExternalPaths, FontWeight, ScrollStrategy,
    UniformListScrollHandle, Window, div, img, prelude::*, px, rgb, uniform_list,
};
use reconcile::{Input, Preview};
use std::{collections::HashMap, path::PathBuf};

use super::{
    Desk,
    dialogs::Dialog,
    icons as i,
    style::*,
    work::{Output, TaskType},
};
use crate::sample;

const LABELS: [&str; 2] = ["原表", "新表"];

pub(super) struct Source {
    pub(super) input: Input,
    preview: Result<Preview, String>,
    // Resolve matching column names once, even when the two input orders differ.
    positions: HashMap<String, usize>,
}

impl Source {
    fn open(input: Input) -> Self {
        let mut preview = if input.path.is_file() {
            reconcile::preview(&input, 8).map_err(|e| e.to_string())
        } else {
            Err("请提供可读取的普通文件，不能使用目录或设备。".to_string())
        };
        let mut positions = HashMap::new();
        if let Ok(data) = &mut preview {
            for (i, name) in data.headers.iter().enumerate() {
                positions.insert(name.clone(), i);
            }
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
            positions,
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

    fn sample_value(&self, name: &str, index: usize) -> Option<&str> {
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
        "{}。请检查表头与分隔符，两表列名应一致。",
        issues.join("，")
    ))
}

impl Desk {
    fn browse(&mut self, side: usize, multiple: bool, w: &mut Window, cx: &mut Context<Self>) {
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
        if self.job.is_some() || self.native_dialog {
            return;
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

    pub(super) fn change_delimiter(
        &mut self,
        side: usize,
        delim: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        self.dialog = None;
        if let Some(source) = &self.sources[side] {
            let mut input = source.input.clone();
            input.delimiter = delim;
            self.load(vec![(side, input)], false, cx);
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
        let error = sources
            .iter()
            .find_map(|(_, s)| s.preview.as_ref().err().cloned());
        for (side, source) in sources {
            self.sources[side] = Some(source)
        }
        self.keys.clear();
        self.reset_preview();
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
            if original == 2 {
                let headings = self.headers();
                self.keys = sample::KEYS
                    .iter()
                    .filter_map(|key| headings.iter().position(|h| h == key))
                    .collect();
            }
        }
        if let Some(problem) = error {
            self.error(problem, cx);
        } else if auto {
            self.compare(cx);
        }
    }

    fn headers(&self) -> &[String] {
        self.sources
            .iter()
            .flatten()
            .find_map(|s| s.preview.as_ref().ok())
            .map_or(&[], |p| p.headers.as_slice())
    }

    pub(super) fn reset_preview(&mut self) {
        self.preview_index = 0;
        self.preview_cursor = 0;
        self.preview_scroll = UniformListScrollHandle::default();
        self.header_error = match &self.sources {
            [Some(a), Some(b)] => mismatch(a, b),
            _ => None,
        };
    }

    pub(super) fn key_names(&self) -> Vec<String> {
        let headers = self.headers();
        self.keys
            .iter()
            .filter_map(|&i| headers.get(i))
            .cloned()
            .collect()
    }

    pub(super) fn key_description(&self) -> String {
        let headers = self.headers();
        let mut names = self
            .keys
            .iter()
            .take(3)
            .filter_map(|&i| headers.get(i))
            .map(|s| compact(s, 32))
            .collect::<Vec<_>>()
            .join("  +  ");
        if self.keys.len() > 3 {
            names.push_str(&format!(" 等 {} 列", self.keys.len()));
        }
        names
    }

    pub(super) fn ready_to_compare(&self) -> bool {
        self.job.is_none()
            && !self.keys.is_empty()
            && self.header_error.is_none()
            && self
                .sources
                .iter()
                .all(|s| s.as_ref().is_some_and(|x| x.preview.is_ok()))
    }

    fn swap(&mut self, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let names = self.key_names();
        self.sources.swap(0, 1);
        self.reset_preview();
        if let Some(src) = self.sources.iter().flatten().find(|s| s.preview.is_ok()) {
            self.keys = names
                .iter()
                .filter_map(|h| src.positions.get(h).copied())
                .collect();
        }
        cx.notify();
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.headers().len() || self.job.is_some() {
            return;
        }
        self.preview_cursor = index;
        if let Some(old) = self.keys.iter().position(|&v| v == index) {
            self.keys.remove(old);
        } else {
            self.keys.push(index);
        }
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
        let count = self.headers().len();
        match key {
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
            "up" | "down" if count > 0 => {
                self.focus.focus(w, cx);
                self.preview_cursor = if key == "down" {
                    (self.preview_cursor + 1).min(count - 1)
                } else {
                    self.preview_cursor.saturating_sub(1)
                };
                self.preview_scroll
                    .scroll_to_item(self.preview_cursor, ScrollStrategy::Nearest);
                cx.notify();
            }
            "space" if self.focus.is_focused(w) => self.toggle(self.preview_cursor, cx),
            "enter" if cmd => self.compare(cx),
            _ => (),
        }
    }
}

impl Desk {
    pub(super) fn setup_view(&self, cx: &mut Context<Self>) -> Div {
        let is_empty = self.sources.iter().all(Option::is_none);
        let dense = self.compact;
        let content = col()
            .w_full()
            .flex_1()
            .items_center()
            .px(px(32.))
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
                .max_w(px(1060.))
                .flex_1()
                .gap(px(if dense { 10. } else { 18. }))
                .child(
                    row()
                        .flex_none()
                        .gap(px(10.))
                        .child(self.file_panel(0, cx))
                        .child(
                            symbol("swap", i::ARROW_RIGHT_LEFT, "交换原表和新表")
                                .on_click(cx.listener(|view, _, _, cx| view.swap(cx))),
                        )
                        .child(self.file_panel(1, cx)),
                )
                .child(self.preview_panel(cx))
                .child(
                    row()
                        .flex_none()
                        .gap(px(9.))
                        .text_color(rgb(GREEN))
                        .child(icon(i::KEY_ROUND, 17.).text_color(rgb(GREEN)))
                        .when(self.keys.is_empty(), |line| {
                            line.child(text("至少选择一列作为匹配键", 13., MUTED))
                        })
                        .when(!self.keys.is_empty(), |line| {
                            line.child(
                                title(format!("已选 {} 列", self.keys.len()), 14.).flex_none(),
                            )
                            .child(text(self.key_description(), 14., GREEN).truncate())
                            .child(
                                ghost("clear").child("清空").on_click(cx.listener(
                                    |app, _, _, cx| {
                                        app.keys.clear();
                                        cx.notify();
                                    },
                                )),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            ghost("restart")
                                .child(icon(i::ROTATE_CCW, 15.))
                                .child("重新选择")
                                .on_click(cx.listener(|view, _, _, cx| view.reset(cx))),
                        )
                        .child(
                            primary("compare", ready)
                                .child("开始对账")
                                .child(icon(i::ARROW_RIGHT, 16.).text_color(rgb(if ready {
                                    PAPER
                                } else {
                                    MUTED
                                })))
                                .when(ready, |b| {
                                    b.on_click(cx.listener(|app, _, _, cx| app.compare(cx)))
                                }),
                        ),
                ),
        )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> Div {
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
                            .child(title("选择两份表格", if dense { 24. } else { 29. }))
                            .child(text("按匹配列对齐记录，行和列的顺序可以不同。", 14., MUTED)),
                    )
                    .child(
                        button("open-pair")
                            .child(icon(i::FOLDER_OPEN, 16.))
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
                    .border_color(rgb(LINE))
                    .bg(rgb(0xecf2ef))
                    .child(
                        row()
                            .size(px(38.))
                            .justify_center()
                            .bg(rgb(PAPER))
                            .rounded(px(9.))
                            .text_color(rgb(GREEN))
                            .child(icon(i::TABLE2, 19.).text_color(rgb(GREEN))),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(3.))
                            .child(title("试用订单示例", 14.))
                            .child(text(
                                "用两份订单练习组合键匹配，查看价格变动和重复记录。",
                                13.,
                                MUTED,
                            )),
                    )
                    .child(
                        button("sample")
                            .child("载入示例")
                            .child(icon(i::ARROW_RIGHT, 15.))
                            .on_click(cx.listener(|view, _, _, cx| view.open_sample(false, cx))),
                    ),
            )
    }

    fn privacy(&self) -> Div {
        let pending = self.job.is_some();
        row()
            .flex_none()
            .mt(px(if self.compact { 14. } else { 26. }))
            .gap(px(7.))
            .text_color(rgb(MUTED))
            .child(icon(
                if pending {
                    i::FILE_SEARCH
                } else {
                    i::SHIELD_CHECK
                },
                15.,
            ))
            .child(text(
                if pending {
                    "正在读取表头和样本…"
                } else {
                    "文件仅在本机处理，不修改原文件"
                },
                13.,
                MUTED,
            ))
    }

    fn drop_area(&self, side: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let dense = self.compact;
        let art = if side == 0 { "before.svg" } else { "after.svg" };
        let accent = if side == 0 { PURPLE } else { GREEN };
        let tint = if side == 0 { LILAC } else { MINT };
        clickable(("drop", side))
            .relative()
            .flex_1()
            .flex_col()
            .justify_center()
            .gap(px(if dense { 6. } else { 12. }))
            .h(px(if dense { 222. } else { 294. }))
            .rounded(px(16.))
            .border_1()
            .bg(rgb(PAPER))
            .border_color(rgb(LINE))
            .shadow_sm()
            .hover(move |style| style.border_color(rgb(accent)))
            .active(move |style| style.bg(rgb(tint)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(rgb(accent)).bg(rgb(tint)))
            .on_drop(cx.listener(move |app, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                app.place_files(side, files.paths().to_vec(), cx);
            }))
            .on_click(cx.listener(move |app, _, w, cx| app.browse(side, false, w, cx)))
            .child(div().absolute().top(px(16.)).left(px(16.)).child(tag(
                if side == 0 {
                    "A   原表"
                } else {
                    "B   新表"
                },
                side,
            )))
            .child(
                img(art)
                    .w(px(if dense { 128. } else { 168. }))
                    .h(px(if dense { 80. } else { 104. })),
            )
            .child(
                col()
                    .items_center()
                    .gap(px(4.))
                    .child(title(format!("拖入{}", LABELS[side]), 18.))
                    .child(text("UTF-8 编码的 CSV 或 TSV 文件", 13., MUTED)),
            )
            .child(
                row()
                    .mt(px(4.))
                    .h(px(34.))
                    .gap(px(7.))
                    .rounded(px(8.))
                    .px(px(14.))
                    .bg(rgb(tint))
                    .text_color(rgb(accent))
                    .child(icon(i::PLUS, 15.).text_color(rgb(accent)))
                    .child(text("选择文件", 13., accent).font_weight(FontWeight::MEDIUM)),
            )
    }

    fn file_panel(&self, side: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let accent = if side == 0 { PURPLE } else { GREEN };
        let tint = if side == 0 { LILAC } else { MINT };
        let file = self.sources[side].as_ref();
        let h = if self.compact { 68. } else { 82. };
        clickable(("file", side))
            .flex_1()
            .gap(px(12.))
            .h(px(h))
            .px(px(14.))
            .border_1()
            .rounded(px(11.))
            .border_color(rgb(LINE))
            .bg(rgb(PAPER))
            .hover(move |s| s.border_color(rgb(accent)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(rgb(accent)).bg(rgb(tint)))
            .on_drop(cx.listener(move |app, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                app.place_files(side, files.paths().to_vec(), cx);
            }))
            .on_click(cx.listener(move |app, _, w, cx| app.browse(side, false, w, cx)))
            .child(tag(
                if side == 0 {
                    "A   原表"
                } else {
                    "B   新表"
                },
                side,
            ))
            .when(file.is_none(), |panel| {
                panel
                    .child(icon(i::PLUS, 16.))
                    .child(text("点击选择，或拖入文件", 14., TEXT))
            })
            .when_some(file, |panel, s| {
                let (summary, delim, fg) = match &s.preview {
                    Ok(p) => (
                        format!("{}  ·  {} 列", bytes(p.bytes), p.headers.len()),
                        Some(p.delimiter),
                        MUTED,
                    ),
                    Err(_) => ("无法预览".to_string(), s.input.delimiter, RED),
                };
                panel
                    .child(
                        col().flex_1().child(title(s.name(), 14.).truncate()).child(
                            row()
                                .gap(px(9.))
                                .child(text(summary, 12., fg).truncate())
                                .child(
                                    ghost(("delimiter", side))
                                        .h(px(23.))
                                        .gap(px(3.))
                                        .px(px(5.))
                                        .child(text(delimiter_name(delim), 12., MUTED))
                                        .child(icon(i::CHEVRON_DOWN, 12.))
                                        .tooltip(tip("设置分隔符"))
                                        .on_click(cx.listener(move |view, _, w, cx| {
                                            cx.stop_propagation();
                                            view.show_dialog(Dialog::Delimiter(side), w, cx);
                                        })),
                                ),
                        ),
                    )
                    .child(
                        symbol(("remove", side), i::X, "移除此文件").on_click(cx.listener(
                            move |view, _, _, cx| {
                                cx.stop_propagation();
                                if view.job.is_none() {
                                    view.sources[side] = None;
                                    view.keys.clear();
                                    view.reset_preview();
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .tooltip(tip(compact(&s.input.path.to_string_lossy(), 180)))
            })
    }

    fn preview_panel(&self, cx: &mut Context<Self>) -> Div {
        let n = self.headers().len();
        let samples = self
            .sources
            .iter()
            .flatten()
            .filter_map(|s| s.preview.as_ref().ok())
            .map(|p| p.rows.len())
            .max()
            .unwrap_or_default();
        let index = self.preview_index;
        let hint = if self.job.is_some() {
            "正在读取文件…"
        } else if self.sources.iter().any(Option::is_none) {
            "还需选择另一份文件"
        } else if self.sources.iter().flatten().any(|s| s.preview.is_err()) {
            "请检查文件与分隔符"
        } else {
            "选择能唯一识别记录的一列或多列"
        };
        col()
            .flex_1()
            .gap(px(8.))
            .child(
                row()
                    .flex_none()
                    .gap(px(10.))
                    .h(px(32.))
                    .child(title("选择匹配列", 18.))
                    .child(text(hint, 13., MUTED).truncate())
                    .child(div().flex_1())
                    .when(samples > 0, |r| {
                        r.child(
                            symbol("sample-prev", i::CHEVRON_LEFT, "上一条样本")
                                .opacity(if index > 0 { 1. } else { 0.3 })
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.preview_index = app.preview_index.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(text(format!("样本 {} / {}", index + 1, samples), 13., TEXT))
                        .child(
                            symbol("sample-next", i::CHEVRON_RIGHT, "下一条样本")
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
                        .bg(rgb(SAND))
                        .px(px(12.))
                        .py(px(6.))
                        .text_color(rgb(AMBER))
                        .child(icon(i::CIRCLE_ALERT, 15.).text_color(rgb(AMBER)))
                        .child(text(e.clone(), 13., AMBER).truncate())
                        .tooltip(tip(e.clone())),
                )
            })
            .child(
                col()
                    .flex_1()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded(px(11.))
                    .bg(rgb(PAPER))
                    .child(
                        row()
                            .flex_none()
                            .bg(rgb(0xeff3f1))
                            .h(px(36.))
                            .px(px(18.))
                            .gap(px(12.))
                            .child(text(format!("列名  ·  {n}"), 13., TEXT).flex_1())
                            .child(text("A   原表样本", 13., PURPLE).flex_1())
                            .child(text("B   新表样本", 13., GREEN).flex_1()),
                    )
                    .when(n == 0, |d| {
                        d.child(row().flex_1().justify_center().child(text(
                            "暂无可预览的列",
                            14.,
                            MUTED,
                        )))
                    })
                    .when(n > 0, |d| {
                        d.child(
                            uniform_list(
                                "columns",
                                n,
                                cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                                    range.map(|ix| app.preview_row(ix, cx)).collect()
                                }),
                            )
                            .track_scroll(&self.preview_scroll)
                            .with_decoration(super::scroll::Scrollbar::new(
                                &self.preview_scroll,
                                cx,
                            ))
                            .flex_1()
                            .min_h_0()
                            .w_full(),
                        )
                    }),
            )
    }

    fn preview_row(&self, ix: usize, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let h = &self.headers()[ix];
        let selected = self.keys.contains(&ix);
        let focus = self.from_keyboard && self.preview_cursor == ix;
        row()
            .id(("column", ix))
            .w_full()
            .h(px(if self.compact { 36. } else { 43. }))
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(FAINT))
            .bg(rgb(if selected { 0xeff9f4 } else { PAPER }))
            .hover(|s| s.bg(rgb(0xe7f1ec)))
            .on_click(cx.listener(move |app, _, w, cx| {
                app.focus.focus(w, cx);
                app.toggle(ix, cx);
            }))
            .child(div().w(px(3.)).h_full().when(focus, |d| d.bg(rgb(GREEN))))
            .child(
                row()
                    .flex_1()
                    .pl(px(15.))
                    .pr(px(18.))
                    .gap(px(12.))
                    .child(
                        row().flex_1().gap(px(12.)).child(check(selected)).child(
                            text(compact(h, 110), 14., if selected { GREEN } else { INK })
                                .font_weight(FontWeight::MEDIUM)
                                .truncate(),
                        ),
                    )
                    .children(self.sources.iter().map(|slot| {
                        let cell = slot
                            .as_ref()
                            .and_then(|src| src.sample_value(h, self.preview_index));
                        let label = match cell {
                            None => "—",
                            Some("") => "空值",
                            Some(s) => s,
                        };
                        text(
                            label.to_owned(),
                            14.,
                            if matches!(cell, None | Some("")) {
                                MUTED
                            } else {
                                TEXT
                            },
                        )
                        .flex_1()
                        .truncate()
                    })),
            )
            .tooltip(tip(compact(h, 200)))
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
