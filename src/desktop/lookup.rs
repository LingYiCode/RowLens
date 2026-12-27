//! Column filters and both lookup modes share a native single-line editor. GPUI gives the IME
//! UTF-16 offsets, while Rust strings, selection and shaped glyphs use byte indices.
use std::ops::Range;

use super::{Desk, icons as i, review::Review, style::*, work::Navigation};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Div, ElementInputHandler, EntityInputHandler,
    FocusHandle, MouseButton, Pixels, Point, ShapedLine, TextAlign, TextRun, UTF16Selection,
    Window, canvas, fill, point, prelude::*, px,
};

const INPUT_LIMIT: usize = 8192;

fn byte_index(value: &str, units: usize) -> usize {
    let mut seen = 0;
    for (index, c) in value.char_indices() {
        seen += c.len_utf16();
        if seen > units {
            return index;
        }
    }
    value.len()
}

fn from_utf16(value: &str, range: Range<usize>) -> Range<usize> {
    byte_index(value, range.start)..byte_index(value, range.end.max(range.start))
}

fn to_utf16(value: &str, range: Range<usize>) -> Range<usize> {
    value[..range.start].encode_utf16().count()..value[..range.end].encode_utf16().count()
}

fn ordinal(input: &str, total: u64) -> Option<u64> {
    let input = input.trim();
    if !input.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    input
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0 && n <= total)
        .map(|n| n - 1)
}

pub(super) fn key_parts(value: &str, count: usize) -> Option<Vec<String>> {
    let parts = value.split('\t').map(str::to_owned).collect::<Vec<_>>();
    (!value.is_empty() && parts.len() <= count).then_some(parts)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Editor {
    Columns,
    Lookup,
    Fields,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Key,
    Ordinal,
}

// A burst of Enter / F3 presses belongs to one search and one focus owner.
// Keep only the signed displacement, never an unbounded list of key events.
pub(super) struct Search {
    owner: FocusHandle,
    _blur: gpui::Subscription,
    pub(super) steps: i64,
}

fn hit_target(hits: &Range<u64>, current: u64, backwards: bool) -> Option<u64> {
    if hits.is_empty() {
        return None;
    }
    Some(if backwards {
        if hits.contains(&current) && current > hits.start {
            current - 1
        } else {
            hits.end - 1
        }
    } else if hits.contains(&current) && current < hits.end - 1 {
        current + 1
    } else {
        hits.start
    })
}

fn hit_counter(hits: &Range<u64>, current: u64) -> String {
    if hits.is_empty() {
        return "没有匹配项".into();
    }
    let total = hits.end - hits.start;
    let format_count = |count: u64| {
        if total >= 100_000_000 {
            count.to_string()
        } else {
            number(count)
        }
    };
    let selected = if hits.contains(&current) {
        format_count(current - hits.start + 1)
    } else {
        "—".into()
    };
    format!("{selected} / {}", format_count(total))
}

pub(super) struct Query {
    pub(super) focus: FocusHandle,
    pub(super) value: String,
    anchor: usize,
    caret: usize,
    pub(super) marked: Option<Range<usize>>,
    layout: Option<(Bounds<Pixels>, ShapedLine)>,
    pub(super) error: Option<&'static str>,
}

impl Query {
    pub(super) fn new(focus: FocusHandle) -> Self {
        Self {
            focus,
            value: String::new(),
            anchor: 0,
            caret: 0,
            marked: None,
            layout: None,
            error: None,
        }
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn index_at(&self, x: Pixels) -> Option<usize> {
        let (bounds, line) = self.layout.as_ref()?;
        if self.value.is_empty() {
            return Some(0);
        }
        (line.text.as_str() == self.value).then(|| line.closest_index_for_x(x - bounds.left()))
    }

    fn change(
        &mut self,
        request: Option<Range<usize>>,
        input: &str,
        composition: bool,
        selected: Option<Range<usize>>,
    ) {
        let range = request
            .map(|r| from_utf16(&self.value, r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let input = input.trim_end_matches(['\r', '\n']);
        self.error = if self.value.len() - range.len() + input.len() > INPUT_LIMIT {
            Some("输入过长，请将查找内容限制在 8 KiB 内。")
        } else if input.contains(['\r', '\n']) {
            Some("请一次输入一条记录。")
        } else {
            None
        };
        if self.error.is_some() {
            return;
        }
        self.value.replace_range(range.clone(), input);
        let end = range.start + input.len();
        self.marked = (composition && !input.is_empty()).then_some(range.start..end);
        let cursor = selected
            .map(|r| from_utf16(input, r))
            .unwrap_or(input.len()..input.len());
        self.anchor = range.start + cursor.start;
        self.caret = range.start + cursor.end;
    }

    fn step(&self, right: bool) -> usize {
        if right {
            self.value[self.caret..]
                .chars()
                .next()
                .map_or(self.caret, |c| self.caret + c.len_utf8())
        } else {
            self.value[..self.caret]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        }
    }

    fn paint(
        &mut self,
        ui: Theme,
        bounds: Bounds<Pixels>,
        placeholder: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        let style = w.text_style();
        let blank = self.value.is_empty();
        let display = if blank {
            placeholder
        } else {
            self.value.as_str()
        };
        let run = TextRun {
            len: display.len(),
            font: style.font(),
            color: ui.paint(if blank { MUTED } else { INK }).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = w
            .text_system()
            .shape_line(display.to_owned().into(), px(15.), &[run], None);
        let cursor = line.x_for_index(self.caret);
        let shift = (cursor - bounds.size.width + px(2.)).max(px(0.));
        let origin = point(bounds.origin.x - shift, bounds.origin.y);
        let x = |index| origin.x + line.x_for_index(index);
        if self.focus.is_focused(w) {
            let sel = self.selection();
            let left = x(sel.start);
            let right = x(sel.end).max(left + px(1.5));
            let rect =
                Bounds::from_corners(point(left, bounds.top()), point(right, bounds.bottom()));
            w.paint_quad(fill(
                rect,
                ui.paint(if sel.is_empty() {
                    GREEN
                } else {
                    TEXT_SELECTION
                }),
            ));
            if let Some(mark) = &self.marked {
                w.paint_quad(fill(
                    Bounds::from_corners(
                        point(x(mark.start), bounds.bottom() - px(1.)),
                        point(x(mark.end), bounds.bottom()),
                    ),
                    ui.paint(GREEN),
                ));
            }
        }
        let _ = line.paint(origin, bounds.size.height, TextAlign::Left, None, w, cx);
        self.layout = Some((Bounds::new(origin, bounds.size), line));
    }
}

impl Desk {
    fn editor(&self, slot: Editor) -> &Query {
        match slot {
            Editor::Columns => &self.column_query,
            Editor::Lookup => &self.query,
            Editor::Fields => &self.field_query,
        }
    }
    fn editor_mut(&mut self, slot: Editor) -> &mut Query {
        match slot {
            Editor::Columns => &mut self.column_query,
            Editor::Lookup => &mut self.query,
            Editor::Fields => &mut self.field_query,
        }
    }
    fn active_editor(&self, w: &Window) -> Editor {
        if self.review.is_none() || self.scope_editor.is_some() {
            Editor::Columns
        } else if self.field_query.focus.is_focused(w) {
            Editor::Fields
        } else {
            Editor::Lookup
        }
    }

    fn active_input(&self, w: &Window) -> &Query {
        self.editor(self.active_editor(w))
    }

    fn editor_changed(&mut self, slot: Editor) {
        match slot {
            Editor::Fields => self.sync_fields(),
            Editor::Lookup => self.query_edited(),
            Editor::Columns => self.sync_columns(),
        }
    }

    pub(super) fn lookup_mode(&self) -> Option<Mode> {
        self.review.as_ref()?.lookup
    }

    pub(super) fn open_lookup(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocking_job()
            || self
                .review
                .as_ref()
                .is_none_or(|r| r.comparison.summary.total_differences() == 0)
        {
            return;
        }
        self.cancel_navigation();
        self.notice = None;
        if let Some(r) = &mut self.review
            && r.lookup != Some(mode)
        {
            self.query = Query::new(self.query.focus.clone());
            r.lookup = Some(mode);
            r.hits = None;
        }
        self.query.focus.focus(w, cx);
        self.query.anchor = 0;
        self.query.caret = self.query.value.len();
        w.notify_text_input_changed(&self.query.focus);
        cx.notify();
    }

    pub(super) fn close_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.query_edited();
        if let Some(r) = &mut self.review {
            r.lookup = None;
        }
        self.query = Query::new(self.query.focus.clone());
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn query_edited(&mut self) {
        if self.searching() {
            self.cancel_navigation();
        }
        if let Some(r) = &mut self.review {
            r.hits = None;
        }
    }

    fn submit_lookup(&mut self, backwards: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.query.marked.is_some() || self.query.error.is_some() {
            return;
        }
        if let Some(search) = &mut self.search {
            if search.owner.is_focused(w) {
                search.steps = search.steps.saturating_add(if backwards { -1 } else { 1 });
                return;
            }
            self.cancel_navigation();
        }
        let Some(r) = &self.review else { return };
        match r.lookup {
            Some(Mode::Key) => {
                if let Some(hits) = &r.hits {
                    if let Some(target) = hit_target(hits, r.position(), backwards) {
                        self.navigate(Navigation::Hit(target), cx);
                    }
                } else if let Some(values) = key_parts(&self.query.value, r.comparison.keys.len()) {
                    self.navigate(Navigation::Find { values, backwards }, cx);
                }
                if self.searching() {
                    let owner = w.focused(cx).unwrap_or_else(|| self.focus.clone());
                    let blur = cx.on_blur(&owner, w, |view, w, cx| {
                        if view.search.as_ref().is_some_and(|s| !s.owner.is_focused(w)) {
                            view.cancel_navigation();
                            cx.notify();
                        }
                    });
                    self.search = Some(Search {
                        owner,
                        _blur: blur,
                        steps: 0,
                    });
                }
            }
            Some(Mode::Ordinal) => {
                if let Some(target) = ordinal(&self.query.value, r.comparison.summary.count(r.kind))
                {
                    self.close_lookup(w, cx);
                    self.fetch(target, false, cx);
                }
            }
            None => (),
        }
    }

    pub(super) fn lookup_key(
        &mut self,
        key: &str,
        cmd: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // During composition, Enter and navigation belong to the IME.
        if self.query.marked.is_some() {
            return;
        }
        match key {
            "escape" => self.close_lookup(w, cx),
            "enter" => self.submit_lookup(shift, w, cx),
            "f3" if self.lookup_mode() != Some(Mode::Key) => self.open_lookup(Mode::Key, w, cx),
            "f3" => self.submit_lookup(shift, w, cx),
            "g" | "f" if cmd => {
                self.open_lookup(if key == "f" { Mode::Key } else { Mode::Ordinal }, w, cx)
            }
            "up" | "down" | "pageup" | "pagedown" => self.review_key(key, cmd, w, cx),
            _ => return self.edit_query_key(key, cmd, shift, w, cx),
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn edit_query_key(
        &mut self,
        key: &str,
        cmd: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot = self.active_editor(w);
        let q = self.editor_mut(slot);
        let selected = q.selection();
        match key {
            "a" if cmd => {
                q.anchor = 0;
                q.caret = q.value.len();
            }
            "c" | "x" if cmd => {
                if !selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(q.value[selected].to_string()));
                    if key == "x" {
                        q.change(None, "", false, None);
                    }
                }
            }
            "v" if cmd => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    q.change(None, &text, false, None);
                }
            }
            "left" | "right" | "home" | "end" => {
                let right = matches!(key, "right" | "end");
                q.caret = if cmd || matches!(key, "home" | "end") {
                    if right { q.value.len() } else { 0 }
                } else if !shift && !selected.is_empty() {
                    if right { selected.end } else { selected.start }
                } else {
                    q.step(right)
                };
                if !shift {
                    q.anchor = q.caret;
                }
            }
            "backspace" | "delete" => {
                if selected.is_empty() {
                    q.anchor = q.step(key == "delete");
                }
                q.change(None, "", false, None);
            }
            _ => return,
        }
        w.prevent_default();
        w.notify_text_input_changed(&q.focus);
        if matches!(key, "backspace" | "delete" | "x" | "v") {
            self.editor_changed(slot);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn column_field(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        self.query_field(
            Editor::Columns,
            "搜索列名".into(),
            i::SEARCH,
            self.column_query.error.is_some(),
            cx,
        )
    }

    pub(super) fn query_field(
        &self,
        slot: Editor,
        placeholder: String,
        glyph: &'static [u8],
        invalid: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let ui = self.theme;
        let column = slot == Editor::Columns;
        let entity = cx.entity();
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let focus = entity.read(cx).editor(slot).focus.clone();
                w.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                entity.update(cx, |app, cx| {
                    app.editor_mut(slot).paint(ui, bounds, &placeholder, w, cx)
                });
            },
        )
        .w_full()
        .h(px(23.));
        row()
            .id(match slot {
                Editor::Columns => "column-filter",
                Editor::Lookup => "lookup-input",
                Editor::Fields => "field-filter",
            })
            .track_focus(&self.editor(slot).focus)
            .tab_index(0)
            .h(px(34.))
            .bg(ui.paint(PAPER))
            .border_1()
            .border_color(ui.paint(if invalid { RED } else { CONTROL }))
            .rounded(px(8.))
            .focus(move |s| s.border_color(ui.paint(if invalid { RED } else { GREEN })))
            .cursor(CursorStyle::IBeam)
            .px(px(11.))
            .gap(px(8.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, event: &gpui::MouseDownEvent, w, cx| {
                    let q = app.editor_mut(slot);
                    q.focus.focus(w, cx);
                    if event.click_count >= 2 {
                        q.anchor = 0;
                        q.caret = q.value.len();
                    } else if let Some(index) = q.index_at(event.position.x) {
                        if !event.modifiers.shift {
                            q.anchor = index;
                        }
                        q.caret = index;
                    }
                    w.notify_text_selection_changed(&q.focus);
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(move |app, event: &gpui::MouseMoveEvent, w, cx| {
                    if event.dragging()
                        && let Some(index) = app.editor(slot).index_at(event.position.x)
                    {
                        app.editor_mut(slot).caret = index;
                        w.notify_text_selection_changed(&app.editor(slot).focus);
                        cx.notify();
                    }
                }),
            )
            .child(ui.icon(glyph, 16.).text_color(ui.paint(MUTED)))
            .child(row().flex_1().overflow_hidden().child(input))
            .when(
                slot == Editor::Fields && (!self.field_query.value.is_empty() || invalid),
                |d| {
                    d.child(
                        ui.ghost("fields-clear")
                            .h(px(26.))
                            .px(px(4.))
                            .child("清空")
                            .tooltip(ui.tip("清空输入，继续筛选字段"))
                            .on_click(cx.listener(|app, _, w, cx| {
                                cx.stop_propagation();
                                app.field_query = Query::new(app.field_query.focus.clone());
                                app.field_query.focus.focus(w, cx);
                                w.notify_text_input_changed(&app.field_query.focus);
                                app.sync_fields();
                                cx.notify();
                            })),
                    )
                },
            )
            .when(column, |d| {
                if self.column_query.value.is_empty() && !invalid {
                    d.child(ui.text(
                        if cfg!(target_os = "macos") {
                            "Cmd + F"
                        } else {
                            "Ctrl F"
                        },
                        12.,
                        MUTED,
                    ))
                } else {
                    d.child(
                        ui.symbol("clear-column-filter", i::X, "清除搜索  Esc")
                            .size(px(26.))
                            .on_click(cx.listener(|app, _, w, cx| {
                                cx.stop_propagation();
                                app.clear_filter(w, cx);
                            })),
                    )
                }
            })
    }

    pub(super) fn lookup_bar(&self, r: &Review, mode: Mode, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let count = r.comparison.summary.count(r.kind);
        let key = mode == Mode::Key;
        let searching = self.searching();
        let value = &self.query.value;
        let placeholder = if key {
            let first = compact(&r.comparison.keys[0], 16);
            if r.comparison.keys.len() > 1 {
                format!("输入「{first}」或粘贴多列")
            } else {
                format!("精确匹配「{first}」")
            }
        } else if count > 0 {
            format!("当前列表序号 1 – {}", number(count))
        } else {
            "当前分类为空".into()
        };
        let invalid = self.query.error.or_else(|| {
            if value.is_empty() || self.query.marked.is_some() {
                None
            } else if key && value.split('\t').count() > r.comparison.keys.len() {
                Some("超出匹配列数量")
            } else if !key && ordinal(value, count).is_none() {
                Some("序号超出范围")
            } else {
                None
            }
        });
        let enabled = invalid.is_none()
            && !value.is_empty()
            && self.query.marked.is_none()
            && !searching
            && r.hits.as_ref().is_none_or(|h| !h.is_empty())
            && count > 0;
        let hint = if let Some(error) = invalid {
            error.to_owned()
        } else if count == 0 {
            "当前分类为空".into()
        } else if searching {
            "正在查找…".into()
        } else if let Some(hits) = &r.hits {
            hit_counter(hits, r.position())
        } else if !key {
            "按当前分类的序号跳转".into()
        } else if r.comparison.keys.len() > 1 {
            "多列用制表符分隔".into()
        } else {
            "保留前导零和空格".into()
        };
        let found = r.hits.as_ref().is_some_and(|h| !h.is_empty());
        let can_step = r
            .hits
            .as_ref()
            .is_some_and(|h| h.end - h.start > 1 || !h.contains(&r.position()));
        let detail = if key {
            format!(
                "按 {} 顺序输入完整列值。可只填前几列，多列用制表符分隔。",
                self.key_description()
            )
        } else {
            "序号从 1 开始，按当前分类内的差异排列。".into()
        };
        row()
            .flex_none()
            .h(px(if self.compact { 46. } else { 50. }))
            .px(px(8.))
            .gap(px(if self.compact { 6. } else { 9. }))
            .bg(ui.paint(PAPER))
            .rounded(px(11.))
            .border_1()
            .border_color(ui.paint(LINE))
            .child(
                row().flex_none().gap(px(2.)).children(
                    [(Mode::Key, "匹配键"), (Mode::Ordinal, "列表序号")]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (action, label))| {
                            ui.ghost(("lookup-mode", index))
                                .child(label)
                                .when(action == mode, |d| {
                                    d.bg(ui.paint(MINT)).text_color(ui.paint(GREEN))
                                })
                                .on_click(
                                    cx.listener(move |app, _, w, cx| {
                                        app.open_lookup(action, w, cx)
                                    }),
                                )
                        }),
                ),
            )
            .child(
                self.query_field(
                    Editor::Lookup,
                    placeholder,
                    if key { i::SEARCH } else { i::HASH },
                    invalid.is_some(),
                    cx,
                )
                .flex_1()
                .tooltip(ui.tip(detail)),
            )
            .child(
                row()
                    .flex_none()
                    .w(px(if self.compact { 248. } else { 270. }))
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        ui.text(
                            hint.clone(),
                            if hint.len() > 18 && found { 12. } else { 13. },
                            if invalid.is_some() {
                                RED
                            } else if found {
                                GREEN
                            } else if r.hits.is_some() {
                                AMBER
                            } else {
                                MUTED
                            },
                        )
                        .id("lookup-status")
                        .tooltip(ui.tip(hint))
                        .truncate()
                        .when(found, |d| {
                            d.bg(ui.paint(MINT)).px(px(8.)).py(px(2.)).rounded(px(5.))
                        }),
                    )
                    .when(found, |bar| {
                        bar.children(
                            [
                                (
                                    "lookup-previous",
                                    i::ARROW_UP,
                                    "上一条匹配项   Shift + Enter 或 Shift + F3",
                                    true,
                                ),
                                (
                                    "lookup-next",
                                    i::ARROW_DOWN,
                                    "下一条匹配项   Enter 或 F3",
                                    false,
                                ),
                            ]
                            .into_iter()
                            .map(|(id, glyph, label, backwards)| {
                                ui.symbol(id, glyph, label)
                                    .when(!enabled || !can_step, |s| {
                                        s.opacity(0.35).cursor_default()
                                    })
                                    .when(enabled && can_step, |s| {
                                        s.on_click(cx.listener(move |view, _, w, cx| {
                                            view.query.focus.focus(w, cx);
                                            view.submit_lookup(backwards, w, cx);
                                        }))
                                    })
                            }),
                        )
                    })
                    .when(!found, |bar| {
                        bar.child(
                            ui.primary("lookup-go", enabled)
                                .h(px(32.))
                                .px(px(14.))
                                .child(if key { "查找" } else { "跳转" })
                                .when(enabled, |b| {
                                    b.on_click(cx.listener(|app, _, w, cx| {
                                        app.query.focus.focus(w, cx);
                                        app.submit_lookup(false, w, cx);
                                    }))
                                }),
                        )
                    }),
            )
            .child(ui.rule())
            .child(
                ui.symbol("lookup-close", i::X, "关闭查找  Esc")
                    .on_click(cx.listener(|app, _, w, cx| app.close_lookup(w, cx))),
            )
    }
}

impl EntityInputHandler for Desk {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = from_utf16(&self.active_input(w).value, range);
        *actual = Some(to_utf16(&self.active_input(w).value, range.clone()));
        Some(self.active_input(w).value[range].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: to_utf16(
                &self.active_input(w).value,
                self.active_input(w).selection(),
            ),
            reversed: self.active_input(w).anchor > self.active_input(w).caret,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let q = self.editor_mut(self.active_editor(w));
        let selected = from_utf16(&q.value, range);
        q.anchor = selected.start;
        q.caret = selected.end;
        w.notify_text_selection_changed(&q.focus);
        cx.notify();
    }
    fn text_length_utf16(&mut self, w: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.active_input(w).value.encode_utf16().count())
    }
    fn marked_text_range(&self, w: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.active_input(w)
            .marked
            .clone()
            .map(|r| to_utf16(&self.active_input(w).value, r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor_mut(self.active_editor(w)).marked = None;
        w.notify_text_input_changed(&self.active_input(w).focus);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        value: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot = self.active_editor(w);
        self.editor_mut(slot).change(range, value, false, None);
        self.editor_changed(slot);
        w.notify_text_input_changed(&self.active_input(w).focus);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        value: &str,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot = self.active_editor(w);
        self.editor_mut(slot).change(range, value, true, selected);
        self.editor_changed(slot);
        w.notify_text_input_changed(&self.active_input(w).focus);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (b, line) = self.active_input(w).layout.as_ref()?;
        let selection = from_utf16(&self.active_input(w).value, range);
        Some(Bounds::from_corners(
            point(b.left() + line.x_for_index(selection.start), b.top()),
            point(b.left() + line.x_for_index(selection.end), b.bottom()),
        ))
    }
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, w, cx)
            .into_iter()
            .collect()
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.active_input(w)
            .index_at(p.x)
            .map(|ix| self.active_input(w).value[..ix].encode_utf16().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steps_through_a_cached_range_across_pages_in_both_directions() {
        let hits = 99..245;
        assert_eq!(hit_target(&hits, 99, false), Some(100));
        assert_eq!(hit_target(&hits, 100, true), Some(99));
        assert_eq!(hit_target(&hits, 244, false), Some(99));
        assert_eq!(hit_target(&hits, 99, true), Some(244));
        assert_eq!(hit_target(&hits, 708, true), Some(244));
        assert_eq!(hit_target(&hits, 0, false), Some(99));
        assert_eq!(hit_counter(&hits, 0), "— / 146");
        assert_eq!(hit_counter(&hits, 100), "2 / 146");
        assert_eq!(
            hit_counter(&(1..1_000_000_000), 999_999_999),
            "999999999 / 999999999"
        );
        assert_eq!(hit_target(&(0..0), 1, true), None);
        assert_eq!(hit_target(&(1..2), 1, true), Some(1));
        assert_eq!(hit_target(&(1..2), 1, false), Some(1));
        assert_eq!(hit_target(&(0..u64::MAX), u64::MAX - 1, false), Some(0));
    }

    #[test]
    fn ordinal_skips_zero_and_out_of_range_entries() {
        assert_eq!(ordinal("0", 300), None);
        assert_eq!(ordinal("201", 300), Some(200));
        assert_eq!(ordinal("301", 300), None);
        assert_eq!(ordinal("1,9", 300), None);
    }
    #[test]
    fn utf16_ranges_do_not_split_chinese_or_supplementary_characters() {
        let s = "号🚉单";
        assert_eq!(from_utf16(s, 1..3), 3..7);
        assert_eq!(to_utf16(s, 3..7), 1..3);
        assert_eq!(from_utf16(s, 2..99), 3..10);
    }
    #[test]
    fn pasted_keys_preserve_whitespace_and_leading_zeroes() {
        assert_eq!(key_parts(" 021\t03", 2).unwrap(), vec![" 021", "03"]);
        assert!(key_parts("one\ttwo\tthree", 2).is_none());
    }
}
