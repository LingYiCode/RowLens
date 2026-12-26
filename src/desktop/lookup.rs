//! Column filters and both lookup modes share a native single-line editor. GPUI gives the IME
//! UTF-16 offsets, while Rust strings, selection and shaped glyphs use byte indices.
use std::ops::Range;

use super::{Desk, dialogs::Dialog, icons as i, style::*};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Div, ElementInputHandler, EntityInputHandler,
    FocusHandle, MouseButton, Pixels, Point, ShapedLine, TextAlign, TextRun, UTF16Selection,
    Window, canvas, div, fill, point, prelude::*, px, rgb,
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

fn key_parts(value: &str, count: usize) -> Option<Vec<String>> {
    let parts = value.split('\t').map(str::to_owned).collect::<Vec<_>>();
    (!value.is_empty() && parts.len() <= count).then_some(parts)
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

    fn paint(&mut self, bounds: Bounds<Pixels>, placeholder: &str, w: &mut Window, cx: &mut App) {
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
            color: rgb(if blank { MUTED } else { INK }).into(),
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
                rgb(if sel.is_empty() { GREEN } else { 0xc3e9dc }),
            ));
            if let Some(mark) = &self.marked {
                w.paint_quad(fill(
                    Bounds::from_corners(
                        point(x(mark.start), bounds.bottom() - px(1.)),
                        point(x(mark.end), bounds.bottom()),
                    ),
                    rgb(GREEN),
                ));
            }
        }
        let _ = line.paint(origin, bounds.size.height, TextAlign::Left, None, w, cx);
        self.layout = Some((Bounds::new(origin, bounds.size), line));
    }
}

impl Desk {
    fn editor(&self) -> &Query {
        if self.review.is_some() {
            &self.query
        } else {
            &self.column_query
        }
    }
    fn editor_mut(&mut self) -> &mut Query {
        if self.review.is_some() {
            &mut self.query
        } else {
            &mut self.column_query
        }
    }

    pub(super) fn open_lookup(&mut self, key: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() || self.review.as_ref().is_none_or(|r| r.rows.is_empty()) {
            return;
        }
        self.query = Query::new(self.query.focus.clone());
        self.show_dialog(Dialog::Lookup(key), w, cx);
        self.query.focus.focus(w, cx);
        w.notify_text_input_changed(&self.query.focus);
    }

    fn submit_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Lookup(by_key)) = self.dialog else {
            return;
        };
        let Some(r) = &self.review else { return };
        if self.query.marked.is_some() || self.query.error.is_some() {
            return;
        }
        if by_key {
            let Some(values) = key_parts(&self.query.value, r.comparison.keys.len()) else {
                return;
            };
            self.dismiss(w, cx);
            self.search(values, cx);
        } else {
            let kind = r.kind;
            let Some(target) = ordinal(&self.query.value, r.comparison.summary.count(kind)) else {
                return;
            };
            self.dismiss(w, cx);
            self.fetch(kind, target, false, cx);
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
        // During composition, Enter (and navigation) belongs to the IME.
        if self.query.marked.is_some() {
            return;
        }
        match key {
            "escape" => self.dismiss(w, cx),
            "enter" => self.submit_lookup(w, cx),
            "g" | "f" if cmd => self.open_lookup(key == "f", w, cx),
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
        let q = self.editor_mut();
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
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn column_field(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        self.query_field(
            "搜索列名".into(),
            i::SEARCH,
            self.column_query.error.is_some(),
            cx,
        )
    }

    fn query_field(
        &self,
        placeholder: String,
        glyph: &'static [u8],
        invalid: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let inline = self.review.is_none();
        let entity = cx.entity();
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let focus = entity.read(cx).editor().focus.clone();
                w.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                entity.update(cx, |app, cx| {
                    app.editor_mut().paint(bounds, &placeholder, w, cx)
                });
            },
        )
        .w_full()
        .h(px(23.));
        row()
            .id(if inline {
                "column-filter"
            } else {
                "lookup-input"
            })
            .track_focus(&self.editor().focus)
            .tab_index(0)
            .h(px(if inline { 34. } else { 44. }))
            .bg(rgb(PAPER))
            .border_1()
            .border_color(rgb(if invalid { RED } else { CONTROL }))
            .rounded(px(8.))
            .focus(move |s| s.border_color(rgb(if invalid { RED } else { GREEN })))
            .cursor(CursorStyle::IBeam)
            .px(px(11.))
            .gap(px(8.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, event: &gpui::MouseDownEvent, w, cx| {
                    let q = app.editor_mut();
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
            .on_mouse_move(cx.listener(|app, event: &gpui::MouseMoveEvent, w, cx| {
                if event.dragging()
                    && let Some(index) = app.editor().index_at(event.position.x)
                {
                    app.editor_mut().caret = index;
                    w.notify_text_selection_changed(&app.editor().focus);
                    cx.notify();
                }
            }))
            .child(icon(glyph, 16.).text_color(rgb(MUTED)))
            .child(row().flex_1().overflow_hidden().child(input))
            .when(inline, |d| {
                if self.column_query.value.is_empty() && !invalid {
                    d.child(text(
                        if cfg!(target_os = "macos") {
                            "⌘ F"
                        } else {
                            "Ctrl F"
                        },
                        12.,
                        MUTED,
                    ))
                } else {
                    d.child(
                        symbol("clear-column-filter", i::X, "清除搜索  Esc")
                            .size(px(26.))
                            .on_click(cx.listener(|app, _, w, cx| {
                                cx.stop_propagation();
                                app.clear_filter(w, cx);
                            })),
                    )
                }
            })
    }

    pub(super) fn lookup_panel(&self, key: bool, cx: &mut Context<Self>) -> Div {
        let Some(r) = &self.review else { return col() };
        let count = r.comparison.summary.count(r.kind);
        let label = r.kind.map_or("全部差异", reconcile::Kind::label);
        let keys = &r.comparison.keys;
        let placeholder = if key {
            format!("输入或粘贴「{}」", compact(&keys[0], 25))
        } else {
            format!("请输入 1 至 {} 的序号", number(count))
        };
        let correct = if key {
            key_parts(&self.query.value, keys.len()).is_some()
        } else {
            ordinal(&self.query.value, count).is_some()
        };
        let enabled = correct && self.query.marked.is_none() && self.query.error.is_none();
        let err = self.query.error.or_else(|| {
            (!correct && !self.query.value.is_empty()).then_some(if key {
                "粘贴的列数超过匹配列数量。"
            } else {
                "请输入范围内的整数，不含千位分隔符。"
            })
        });
        let help = if key && keys.len() > 1 {
            format!(
                "输入首列的完整值，或按 {} 的顺序粘贴多列，用制表符分隔。",
                self.key_description()
            )
        } else if key {
            "匹配键需完全相同，保留大小写、前导零和空格。".to_string()
        } else {
            "按当前分类的差异序号定位，表格中的行号可能不同。".to_string()
        };
        col()
            .gap(px(14.))
            .child(
                row()
                    .gap(px(6.))
                    .children([(true, "按匹配键"), (false, "按序号")].into_iter().map(
                        |(mode, label)| {
                            ghost(("lookup-mode", usize::from(mode)))
                                .child(label)
                                .when(mode == key, |d| d.bg(rgb(MINT)).text_color(rgb(GREEN)))
                                .on_click(
                                    cx.listener(move |app, _, w, cx| app.open_lookup(mode, w, cx)),
                                )
                        },
                    ))
                    .child(div().flex_1())
                    .child(text(
                        format!("{label}  ·  {} 条", number(count)),
                        13.,
                        MUTED,
                    )),
            )
            .child(self.query_field(
                placeholder,
                if key { i::SEARCH } else { i::HASH },
                err.is_some(),
                cx,
            ))
            .child(text(
                err.map_or(help, str::to_owned),
                13.,
                if err.is_some() { RED } else { MUTED },
            ))
            .child(
                row()
                    .justify_end()
                    .gap(px(10.))
                    .child(
                        button("lookup-cancel")
                            .child("取消")
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss(w, cx))),
                    )
                    .child(
                        primary("lookup-go", enabled)
                            .child(if key { "查找" } else { "跳转" })
                            .when(enabled, |d| {
                                d.on_click(cx.listener(|app, _, w, cx| app.submit_lookup(w, cx)))
                            }),
                    ),
            )
    }
}

impl EntityInputHandler for Desk {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = from_utf16(&self.editor().value, range);
        *actual = Some(to_utf16(&self.editor().value, range.clone()));
        Some(self.editor().value[range].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: to_utf16(&self.editor().value, self.editor().selection()),
            reversed: self.editor().anchor > self.editor().caret,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = from_utf16(&self.editor().value, range);
        self.editor_mut().anchor = selected.start;
        self.editor_mut().caret = selected.end;
        w.notify_text_selection_changed(&self.editor().focus);
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.editor().value.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor()
            .marked
            .clone()
            .map(|r| to_utf16(&self.editor().value, r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor_mut().marked = None;
        w.notify_text_input_changed(&self.editor().focus);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        value: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor_mut().change(range, value, false, None);
        w.notify_text_input_changed(&self.editor().focus);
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
        self.editor_mut().change(range, value, true, selected);
        w.notify_text_input_changed(&self.editor().focus);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (b, line) = self.editor().layout.as_ref()?;
        let selection = from_utf16(&self.editor().value, range);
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
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.editor()
            .index_at(p.x)
            .map(|ix| self.editor().value[..ix].encode_utf16().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
