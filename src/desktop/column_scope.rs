//! Editing never mutates the active projection. Escape restores the original
//! key search, and a read-only visit from the review keeps the record anchor.
use super::{
    Desk,
    column_model::{Category, Draft, Field, Headers, Link, Projection},
    dialogs::Dialog,
    icons as i,
    lookup::Query,
    setup::Source,
};
use gpui::{Context, FocusHandle, ScrollStrategy, UniformListScrollHandle, Window};

struct Picker {
    origin: Field,
    prior_query: Query,
    prior_cursor: usize,
}

pub(super) struct ScopeEditor {
    pub draft: Draft,
    pub category: Category,
    pub rows: Vec<Field>,
    pub cursor: usize,
    pub scroll: UniformListScrollHandle,
    term: String,
    picker: Option<Picker>,
    saved_query: Query,
    prior_focus: FocusHandle,
}

fn tables<'a>(
    sources: &'a [Option<Source>; 2],
    rule_parent: Option<&'a Dialog>,
) -> Option<Headers<'a>> {
    if let Some(rule) = rule_parent.and_then(Dialog::profile) {
        // Rule details must never blend in the open files' names or samples.
        return Some(super::rule_flow::SIDES.map(|s| rule.headers(s)));
    }
    let [Some(a), Some(b)] = sources else {
        return None;
    };
    Some([
        &a.preview.as_ref().ok()?.headers,
        &b.preview.as_ref().ok()?.headers,
    ])
}

impl ScopeEditor {
    pub fn origin(&self) -> Option<Field> {
        self.picker.as_ref().map(|p| p.origin)
    }

    fn reveal(&self) {
        if !self.rows.is_empty() {
            self.scroll
                .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        }
    }

    fn update(&mut self, headers: Headers<'_>, term: &str, preferred: Option<Field>) {
        self.term.clear();
        self.term.push_str(term);
        self.draft
            .filter(headers, self.category, self.origin(), term, &mut self.rows);
        self.cursor = preferred
            .and_then(|item| self.rows.iter().position(|row| *row == item))
            .unwrap_or(self.cursor.min(self.rows.len().saturating_sub(1)));
        self.scroll = UniformListScrollHandle::default();
        self.reveal();
    }

    fn select(&mut self, field: Field) {
        self.category = match self.draft.link(field) {
            Link::Paired(_) => Category::Pairs,
            Link::Pending => Category::Pending,
            Link::Excluded => Category::Excluded,
        };
    }
}

impl Desk {
    pub(super) fn scope_readonly(&self) -> bool {
        self.review.is_some() || self.rule_parent.is_some()
    }

    pub(super) fn view_rule_scope(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.as_ref().and_then(Dialog::profile).is_none() || self.native_dialog {
            return;
        }
        self.rule_parent = self.dialog.take();
        self.open_scope(w, cx);
        if self.scope_editor.is_none() {
            self.dialog = self.rule_parent.take();
        }
    }

    pub(super) fn tables(&self) -> Option<Headers<'_>> {
        tables(&self.sources, self.rule_parent.as_ref())
    }

    pub(super) fn source_name(&self, side: usize, index: usize) -> &str {
        if side == 1
            && let Some(alias) = self.projection.as_ref().and_then(|p| p.aliases.get(&index))
        {
            return alias;
        }
        &self.headers()[index]
    }

    pub(super) fn open_scope(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.scope_editor.is_some()
            || self.job.is_some()
            || self.native_dialog
            || (self.review.is_some() && self.projection.is_none())
            || [&self.column_query, &self.query, &self.field_query]
                .iter()
                .any(|q| q.focus.is_focused(w) && q.marked.is_some())
        {
            return;
        }
        let Some(headers) = self.tables() else { return };
        let draft = if let Some(rule) = self.rule_parent.as_ref().and_then(Dialog::profile) {
            let Ok(projection) = Projection::resolve(headers, rule.keys(), rule.columns().clone())
            else {
                return;
            };
            Draft::new(headers, projection.as_ref(), rule.keys())
        } else {
            Draft::new(headers, self.projection.as_ref(), &self.key_names())
        };
        let category = if draft.pending == [0, 0] {
            Category::Pairs
        } else {
            Category::Pending
        };
        let mut rows = Vec::new();
        draft.filter(headers, category, None, "", &mut rows);
        self.scope_editor = Some(ScopeEditor {
            draft,
            category,
            rows,
            cursor: 0,
            scroll: Default::default(),
            term: String::new(),
            picker: None,
            saved_query: std::mem::replace(&mut self.column_query, Query::new(cx.focus_handle())),
            prior_focus: w.focused(cx).unwrap_or_else(|| self.focus.clone()),
        });
        self.focus.focus(w, cx);
        self.notice = None;
        self.begin_transition();
        cx.notify();
    }

    pub(super) fn sync_scope(&mut self) {
        if let Some(editor) = &mut self.scope_editor
            && editor.term != self.column_query.value
            && let Some(tables) = tables(&self.sources, self.rule_parent.as_ref())
        {
            let current = editor.rows.get(editor.cursor).copied();
            editor.cursor = 0;
            editor.update(tables, &self.column_query.value, current);
        }
    }

    pub(super) fn close_scope(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.scope_editor.take() {
            self.column_query = editor.saved_query;
            if let Some(dialog) = self.rule_parent.take() {
                self.dialog = Some(dialog);
                self.rule_scope_focus.focus(w, cx);
            } else {
                editor.prior_focus.focus(w, cx);
            }
            self.begin_transition();
            cx.notify();
        }
    }

    pub(super) fn apply_scope(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.scope_editor else {
            return;
        };
        if self.scope_readonly() {
            return self.close_scope(w, cx);
        }
        if editor.origin().is_some() || !editor.draft.valid() || self.column_query.marked.is_some()
        {
            return;
        }
        let Some(headers) = self.tables() else { return };
        let keys = self.key_names();
        let projection = editor
            .draft
            .rules(headers)
            .and_then(|rules| Projection::resolve(headers, &keys, rules));
        match projection {
            Ok(projection) => {
                self.set_projection(projection);
                self.restore_keys(&keys);
                self.close_scope(w, cx);
                self.sync_columns();
                self.focus.focus(w, cx);
                cx.notify();
            }
            Err(error) => self.error(error, cx),
        }
    }

    pub(super) fn scope_tab(&mut self, category: Category, w: &mut Window, cx: &mut Context<Self>) {
        if (self.scope_readonly() && category == Category::Pending)
            || (!self.scope_readonly() && category == Category::Keys)
        {
            return;
        }
        let Some(editor) = &mut self.scope_editor else {
            return;
        };
        if editor.origin().is_some() {
            return;
        }
        editor.category = category;
        editor.cursor = 0;
        let Some(tables) = tables(&self.sources, self.rule_parent.as_ref()) else {
            return;
        };
        editor.update(tables, &self.column_query.value, None);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn scope_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.scope_editor else {
            return;
        };
        let Some(picker) = editor.picker.take() else {
            return self.close_scope(w, cx);
        };
        self.column_query = picker.prior_query;
        editor.cursor = picker.prior_cursor;
        if let Some(tables) = tables(&self.sources, self.rule_parent.as_ref()) {
            editor.update(tables, &self.column_query.value, Some(picker.origin));
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn scope_undo(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.scope_readonly() {
            return;
        }
        let Some(editor) = &mut self.scope_editor else {
            return;
        };
        if editor.picker.is_some() {
            return;
        }
        if let Some(field) = editor.draft.undo()
            && let Some(tables) = tables(&self.sources, self.rule_parent.as_ref())
        {
            editor.select(field);
            self.column_query = Query::new(self.column_query.focus.clone());
            editor.update(tables, "", Some(field));
            self.focus.focus(w, cx);
            cx.notify();
        }
    }

    pub(super) fn scope_action(
        &mut self,
        index: usize,
        exclude: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.scope_editor else {
            return;
        };
        let Some(&field) = editor.rows.get(index) else {
            return;
        };
        let Some(tables) = tables(&self.sources, self.rule_parent.as_ref()) else {
            return;
        };
        if self.review.is_some() || self.rule_parent.is_some() || self.column_query.marked.is_some()
        {
            return;
        }
        editor.cursor = index;
        if let Some(picker) = editor.picker.take() {
            editor.draft.pair(picker.origin, field);
            editor.cursor = picker.prior_cursor;
            self.column_query = picker.prior_query;
        } else if exclude {
            if !editor.draft.exclude(field) {
                self.notice(
                    i::KEY_ROUND,
                    "匹配键不能排除，请先在匹配顺序中移除。",
                    None,
                    cx,
                );
                return;
            }
        } else if editor.draft.link(field) == Link::Pending {
            if editor.draft.pending[1 - field.side] == 0 {
                self.notice(
                    i::CIRCLE_ALERT,
                    "另一侧没有待处理列。可先拆开已有配对，或排除本列。",
                    None,
                    cx,
                );
                return;
            }
            editor.picker = Some(Picker {
                origin: field,
                prior_cursor: index,
                prior_query: std::mem::replace(
                    &mut self.column_query,
                    Query::new(cx.focus_handle()),
                ),
            });
            editor.cursor = 0;
            editor.update(tables, "", None);
            self.column_query.focus.focus(w, cx);
            cx.notify();
            return;
        } else {
            editor.draft.disconnect(field);
            editor.select(field);
            editor.cursor = 0;
            self.column_query = Query::new(self.column_query.focus.clone());
            editor.update(tables, "", Some(field));
            self.focus.focus(w, cx);
            cx.notify();
            return;
        }
        // Pairs are indexed by A, even when the picker was opened from A
        // and the selected candidate came from the right-hand list.
        let mut preferred = None;
        if editor.category == Category::Pending && editor.draft.pending == [0, 0] {
            editor.category = if editor.draft.pairs > 0 {
                Category::Pairs
            } else {
                Category::Excluded
            };
            preferred = if field.side == 0 || editor.category == Category::Excluded {
                Some(field)
            } else {
                editor.draft.partner(field)
            };
            editor.cursor = 0;
            self.column_query = Query::new(self.column_query.focus.clone());
        }
        editor.update(tables, &self.column_query.value, preferred);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn scope_key(
        &mut self,
        key: &str,
        cmd: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = self.column_query.focus.is_focused(w);
        if editing && self.column_query.marked.is_some() {
            return;
        }
        self.sync_scope();
        let readonly = self.scope_readonly();
        let Some(editor) = &mut self.scope_editor else {
            return;
        };
        let cursor = editor.cursor;
        match key {
            "f6" => {
                if editing {
                    self.focus.focus(w, cx);
                } else {
                    self.column_query.focus.focus(w, cx);
                }
            }
            "f" if cmd => {
                self.column_query.focus.focus(w, cx);
                return self.edit_query_key("a", true, false, w, cx);
            }
            "f1" => self.show_dialog(Dialog::Shortcuts, w, cx),
            "escape"
                if !self.column_query.value.is_empty() || self.column_query.error.is_some() =>
            {
                self.clear_filter(w, cx)
            }
            "escape" => self.scope_back(w, cx),
            "m" if cmd && shift => self.close_scope(w, cx),
            "1" if cmd => self.scope_tab(
                if readonly {
                    Category::Keys
                } else {
                    Category::Pending
                },
                w,
                cx,
            ),
            "2" if cmd => self.scope_tab(Category::Pairs, w, cx),
            "3" if cmd => self.scope_tab(Category::Excluded, w, cx),
            "z" if cmd => self.scope_undo(w, cx),
            "enter" if cmd => self.apply_scope(w, cx),
            "up" | "down" | "pageup" | "pagedown" | "home" | "end"
                if !editing || !matches!(key, "home" | "end") =>
            {
                let last = editor.rows.len().saturating_sub(1);
                editor.cursor = match key {
                    "home" => 0,
                    "end" => last,
                    "up" => cursor.saturating_sub(1),
                    "pageup" => cursor.saturating_sub(8),
                    "pagedown" => (cursor + 8).min(last),
                    _ => (cursor + 1).min(last),
                };
                editor.reveal();
                if !editing {
                    self.focus.focus(w, cx);
                }
            }
            "enter" if editing || self.focus.is_focused(w) => {
                if readonly {
                    self.focus.focus(w, cx);
                } else if self.column_query.error.is_none() {
                    self.scope_action(cursor, false, w, cx);
                }
            }
            "delete"
                if !editing
                    && editor.origin().is_none()
                    && editor.category != Category::Excluded =>
            {
                self.scope_action(cursor, true, w, cx)
            }
            _ if editing => return self.edit_query_key(key, cmd, shift, w, cx),
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}
