//! Exercise the built-in CSV demo across real GPUI frames, including keyboard
//! navigation, IME composition and superseded searches on each native OS.
use super::{
    Desk,
    column_model::Category,
    dialogs::Dialog,
    guide::Step,
    lookup::Mode,
    theme::{Appearance, Theme},
    work::TaskType,
};
use gpui::{Context, EntityInputHandler, FontWeight, Window, px};
use reconcile::Kind;

// Measure the field cell styles without logging the selected font or any data.
// A proportional system font only changes the reported numbers.
fn report_digit_widths(w: &Window, font: &gpui::Font) {
    let mut run = w.text_style().to_run(1);
    run.font = font.clone();
    for (label, weight) in [
        ("normal", FontWeight::NORMAL),
        ("medium", FontWeight::MEDIUM),
    ] {
        run.font.weight = weight;
        let width = |value: &str, size| {
            let mut run = run.clone();
            run.len = value.len();
            let line =
                w.text_system()
                    .layout_line(value, px(size), std::slice::from_ref(&run), None);
            f32::from(line.width)
        };
        let mut min = f32::INFINITY;
        let mut max = 0_f32;
        for digit in '0'..='9' {
            let width = width(&digit.to_string(), 14.);
            min = min.min(width);
            max = max.max(width);
        }
        eprintln!(
            "Digit advances (14px {label}): {min:.3}..{max:.3}px, uniform={}, amounts={}, records={}",
            max - min < 0.01,
            (width("111.11", 14.) - width("888.88", 14.)).abs() < 0.01,
            (width("#1,111", 13.) - width("#8,888", 13.)).abs() < 0.01,
        );
    }
}

impl Desk {
    pub(super) fn smoke_frame(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let Some((step, complete)) = &mut self.smoke else {
            return;
        };
        let current = *step;
        *step += 1;
        if current == 0 {
            report_digit_widths(w, &self.font);
        }
        if let Some(Dialog::Error(message)) = &self.dialog {
            eprintln!("{message}");
            cx.quit();
            return;
        }
        if current >= 28 {
            let complete = complete.clone();
            let ok = if current > 55 {
                self.smoke_storage(current, w, cx)
            } else if current > 44 {
                self.smoke_guide(current, w, cx)
            } else if current > 37 {
                self.smoke_rules(current, w, cx)
            } else if current > 32 {
                self.smoke_reading(current, w, cx)
            } else {
                self.smoke_scope(current, w, cx)
            };
            if !ok {
                eprintln!("桌面对比范围、读取格式、规则、引导或空间恢复自检未通过，步骤 {current}");
                cx.quit();
            } else if current == 60 {
                eprintln!(
                    "Interactive guide: 6 visible targets, price comparison and replay verified"
                );
                complete.set(true);
                cx.quit();
            }
            return;
        }
        if current < 2 {
            if !self.smoke_keys(current, w, cx) {
                eprintln!("桌面选键自检未通过，步骤 {current}");
                cx.quit();
            }
            return;
        }
        let Some(r) = &self.review else {
            cx.quit();
            return;
        };
        let preferences = matches!(self.dialog, Some(Dialog::Preferences(_)));
        let field_detail = matches!(self.dialog, Some(Dialog::Field(_)));
        if !r.painted.get() || self.dialog.is_some() && !preferences && !field_detail {
            cx.quit();
            return;
        }
        let source = r
            .current()
            .and_then(|d| d.right.as_ref())
            .map(|row| row.record);
        match current {
            2 if r.comparison.summary.total_differences() == 14 && r.rows.len() == 14 => {
                self.review_key("2", false, w, cx)
            }
            3 if r.kind == Some(Kind::Changed) && r.rows.len() == 6 => {
                self.review_key("down", false, w, cx)
            }
            4 if r.selected == 1 && r.current().is_some_and(|d| !d.changed.is_empty()) => {
                self.open_lookup(Mode::Key, w, cx);
                self.replace_and_mark_text_in_range(None, "明细", None, w, cx);
                self.lookup_key("enter", false, false, w, cx);
                if self.job.is_some() {
                    cx.quit();
                    return;
                }
                self.replace_text_in_range(None, "SO-240118\t01", w, cx);
                self.lookup_key("enter", false, false, w, cx);
            }
            5 if r.selected == 3
                && r.field_values(0) == [Some("SO-240118"), Some("SO-240118")]
                && r.field_values(2) == [Some("折叠阅读灯"), Some("折叠阅读灯")] =>
            {
                self.filter(None, cx)
            }
            6 if r.selected == 8 && r.hits == Some(8..9) => {
                // Issue both requests before polling either. A stale search
                // would land on record #8 instead of the requested #10.
                self.smoke_query(Mode::Key, "SO-240112", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.smoke_query(Mode::Ordinal, "6", w, cx);
            }
            7 if r.selected == 5 && source == Some(10) && r.hits.is_none() => {
                // A new lookup can itself queue behind an obsolete one.
                // All presses below occur before either result is polled.
                self.smoke_query(Mode::Key, "SO-240116", w, cx);
                self.lookup_key("enter", false, true, w, cx);
                self.smoke_query(Mode::Key, "SO-240112", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.lookup_key("f3", false, false, w, cx);
                self.lookup_key("f3", false, true, w, cx);
            }
            8 if r.selected == 5 && r.hits == Some(3..6) && self.query.focus.is_focused(w) => {
                self.lookup_key("f3", false, false, w, cx);
                self.lookup_key("f3", false, true, w, cx);
                if self.job.is_some() {
                    cx.quit();
                }
            }
            9 if source == Some(10) && r.selected == 5 => self.filter(Some(Kind::Conflict), cx),
            10 if source == Some(10) && r.selected == 2 && r.hits == Some(0..3) => {
                self.filter(None, cx)
            }
            11 if source == Some(10) && r.selected == 5 && r.hits == Some(3..6) => {
                self.open_fields(w, cx);
                self.replace_and_mark_text_in_range(None, "商品", None, w, cx);
                self.fields_key("down", false, false, w, cx);
                self.replace_text_in_range(None, "商品", w, cx);
            }
            12 if source == Some(10)
                && self.field_query.focus.is_focused(w)
                && r.fields.view(r.current()).get(0) == Some(2)
                && self.query.value == "SO-240112" =>
            {
                self.fields_key("down", false, false, w, cx)
            }
            13 if r.selected == 6
                && r.hits == Some(3..6)
                && self.field_query.focus.is_focused(w)
                && r.fields.view(r.current()).get(0) == Some(2) =>
            {
                self.fields_key("up", false, false, w, cx)
            }
            14 if source == Some(10) && r.hits == Some(3..6) => {
                self.fields_key("escape", false, false, w, cx);
                self.smoke_query(Mode::Key, "missing", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.lookup_key("f3", false, true, w, cx);
            }
            15 if source == Some(10) && r.hits == Some(0..0) && self.query.focus.is_focused(w) => {
                self.open_preferences(w, cx);
                self.set_appearance(Appearance::Dark, cx);
            }
            16 if preferences
                && self.theme == Theme::Dark
                && self.modal_focus.contains_focused(w, cx) =>
            {
                self.set_appearance(Appearance::Light, cx);
            }
            17 if preferences && self.theme == Theme::Light => {
                self.set_appearance(Appearance::System, cx);
                self.dismiss(w, cx);
            }
            18 if source == Some(10)
                && r.hits == Some(0..0)
                && self.query.focus.is_focused(w)
                && self.settings.reduce_motion
                && self.preferences.values.get().appearance == Appearance::System =>
            {
                self.filter(Some(Kind::Changed), cx);
            }
            19 if r.kind == Some(Kind::Changed)
                && let Some(index) = r.current().and_then(|row| row.changed.first()) =>
            {
                let field = r.field_name(*index);
                self.open_fields(w, cx);
                self.replace_text_in_range(None, &field, w, cx);
                self.fields_key("enter", true, false, w, cx);
            }
            20 if field_detail && self.modal_focus.contains_focused(w, cx) => {
                self.dismiss(w, cx);
            }
            21 if self.dialog.is_none() && self.field_query.focus.is_focused(w) => {
                self.close_fields(w, cx);
                self.filter(None, cx);
            }
            22 if r.kind.is_none() => {
                self.smoke_query(Mode::Key, "SO-240112", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.open_fields(w, cx);
            }
            23 if self.search.is_none()
                && self.field_query.focus.is_focused(w)
                && r.hits.is_none() =>
            {
                self.close_fields(w, cx);
                self.smoke_query(Mode::Key, "SO-240112", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.replace_and_mark_text_in_range(None, "新", None, w, cx);
                self.lookup_key("enter", false, false, w, cx);
            }
            24 if self.search.is_none() && r.hits.is_none() && self.query.marked.is_some() => {
                self.replace_text_in_range(None, "", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.lookup_key("enter", false, true, w, cx);
            }
            25 if source == Some(10) && r.hits == Some(3..6) => {
                self.smoke_query(Mode::Key, "SO-240112", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.lookup_key("escape", false, false, w, cx);
            }
            26 if source == Some(10)
                && r.hits.is_none()
                && r.lookup.is_none()
                && self.search.is_none() =>
            {
                self.smoke_query(Mode::Key, "SO-240112", w, cx);
                self.lookup_key("enter", false, false, w, cx);
                self.filter(Some(Kind::Conflict), cx);
            }
            27 if source == Some(10)
                && r.kind == Some(Kind::Conflict)
                && r.hits.is_none()
                && self.search.is_none() =>
            {
                self.edit(w, cx);
                self.open_scope(w, cx);
            }
            _ => {
                eprintln!(
                    "桌面自检未通过，步骤 {current}，当前选择第 {} 条",
                    r.position() + 1
                );
                cx.quit();
            }
        }
    }

    // The embedded demo has no special mapping fixture. Intentionally cross
    // two same-name pairs to verify the resulting projection and key order.
    fn smoke_scope(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        match step {
            28 => {
                if !self
                    .scope_editor
                    .as_ref()
                    .is_some_and(|e| e.draft.pairs == 7)
                {
                    return false;
                }
                self.scope_action(2, false, w, cx);
                self.scope_tab(Category::Pairs, w, cx);
                self.scope_action(2, false, w, cx);
                self.scope_action(0, false, w, cx);
                self.replace_and_mark_text_in_range(None, "城", None, w, cx);
                self.scope_key("enter", false, false, w, cx);
                if self.column_query.marked.is_none()
                    || self
                        .scope_editor
                        .as_ref()
                        .and_then(|e| e.origin())
                        .is_none()
                {
                    return false;
                }
                self.replace_text_in_range(None, "城市", w, cx);
                self.column_query.focus.is_focused(w)
                    && self
                        .scope_editor
                        .as_ref()
                        .is_some_and(|e| e.rows.len() == 1)
            }
            29 => {
                for _ in 0..3 {
                    self.scope_key("enter", false, false, w, cx);
                }
                if !self
                    .scope_editor
                    .as_ref()
                    .is_some_and(|e| e.draft.valid() && e.cursor == 3)
                {
                    return false;
                }
                self.scope_key("down", false, false, w, cx);
                self.scope_key("delete", false, false, w, cx);
                self.scope_key("z", true, false, w, cx);
                if !self
                    .scope_editor
                    .as_ref()
                    .is_some_and(|e| e.draft.pairs == 7 && e.cursor == 4)
                {
                    return false;
                }
                self.scope_key("delete", false, false, w, cx);
                self.apply_scope(w, cx);
                self.scope_editor.is_none()
                    && self.projection.is_some()
                    && self.headers().len() == 6
                    && self.source_name(1, 2) == "城市"
                    && self.source_name(1, 3) == "商品名称"
            }
            30 => {
                self.open_scope(w, cx);
                self.scope_action(3, false, w, cx);
                self.scope_key("escape", false, false, w, cx);
                if self.scope_editor.is_some()
                    || self.order.indices() != [0, 1]
                    || self.source_name(1, 2) != "城市"
                {
                    return false;
                }
                self.compare(cx);
                self.job.is_some()
            }
            31 => {
                let Some(scope) = self
                    .review
                    .as_ref()
                    .and_then(|r| r.comparison.column_scope.as_ref())
                else {
                    return false;
                };
                if scope.pairs.len() != 6
                    || scope.keys != ["订单号", "明细编号"]
                    || scope.ignored_right != ["数量"]
                {
                    return false;
                }
                self.open_fields(w, cx);
                self.replace_text_in_range(None, "城市", w, cx);
                self.open_scope(w, cx);
                self.scope_tab(Category::Excluded, w, cx);
                self.scope_editor
                    .as_ref()
                    .is_some_and(|e| e.rows.len() == 2)
            }
            32 => {
                self.scope_action(0, false, w, cx);
                let readonly = self
                    .scope_editor
                    .as_ref()
                    .is_some_and(|e| !e.draft.can_undo());
                self.close_scope(w, cx);
                readonly && self.field_query.focus.is_focused(w) && self.field_query.value == "城市"
            }
            _ => false,
        }
    }

    // Exercise the same actions as the macOS menu on each native runner.
    // Explicit comma keeps the sample schema. TAB changes it to one column.
    fn smoke_reading(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let intact = self.projection.is_some() && self.order.indices() == [0, 1];
        let reading = matches!(self.dialog, Some(Dialog::Reading(_)));
        match step {
            33 if intact => {
                self.edit(w, cx);
                w.dispatch_action(Box::new(super::menu::ReadRight), cx);
                true
            }
            34 if reading => {
                for key in ["right", "down", "enter"] {
                    self.read_key(key, false, w, cx);
                }
                self.job.is_some()
            }
            35 if intact
                && self.sources[1]
                    .as_ref()
                    .is_some_and(|s| s.input.delimiter == Some(b',')) =>
            {
                w.dispatch_action(Box::new(super::menu::ReadLeft), cx);
                true
            }
            36 if reading => {
                // The demo's UTF-8 header contains an invalid GB18030 sequence.
                self.read_key("down", false, w, cx);
                self.read_key("enter", true, w, cx);
                self.job.is_some()
            }
            37 if reading
                && intact
                && self.sources[0].as_ref().is_some_and(|s| {
                    s.input.encoding == reconcile::Encoding::Utf8 && s.preview.is_ok()
                }) =>
            {
                self.read_key("escape", false, w, cx);
                self.setup_key("f7", false, false, w, cx);
                self.read_key("enter", false, w, cx);
                if self.job.is_some() || self.dialog.is_some() || self.order.indices() != [0, 1] {
                    return false;
                }
                let (Some(dir), Ok(rule)) = (&self.sample, self.current_rule()) else {
                    return false;
                };
                if rule.save(&dir.path().join("demo.rowlens.json")).is_err() {
                    return false;
                }
                self.setup_key("f8", false, false, w, cx);
                for key in ["right", "down", "enter"] {
                    self.read_key(key, false, w, cx);
                }
                self.job.is_some()
            }
            _ => false,
        }
    }

    // Load a rule against a deliberately broken setup, inspect the retained
    // draft, cancel it once, then apply it and verify the two original keys.
    fn smoke_rules(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dir) = &self.sample else {
            return false;
        };
        let path = dir.path().join("demo.rowlens.json");
        let unchanged = self.projection.is_none()
            && self.order.indices().is_empty()
            && self.header_error.is_some()
            && self.sources[1]
                .as_ref()
                .is_some_and(|s| s.input.delimiter == Some(b'\t'));
        let checked =
            matches!(&self.dialog, Some(Dialog::Rule(d)) if d.checked.is_some() && d.same_headers);
        match step {
            38 if self.dialog.is_none() && unchanged => {
                self.place_files(0, vec![path], cx);
                self.job.is_some()
            }
            39 if checked && unchanged => {
                self.view_rule_scope(w, cx);
                self.scope_readonly() && self.scope_editor.is_some()
            }
            40 => {
                self.scope_key("1", true, false, w, cx);
                self.scope_key("delete", false, false, w, cx);
                if !self.scope_editor.as_ref().is_some_and(|e| {
                    e.category == Category::Keys && e.rows.len() == 2 && !e.draft.can_undo()
                }) {
                    return false;
                }
                self.scope_key("3", true, false, w, cx);
                if !self
                    .scope_editor
                    .as_ref()
                    .is_some_and(|e| e.rows.len() == 2)
                {
                    return false;
                }
                self.scope_key("escape", false, false, w, cx);
                self.rule_parent.is_none()
            }
            41 if checked && unchanged && self.rule_scope_focus.is_focused(w) => {
                self.dismiss(w, cx);
                self.load_rule(path, cx);
                self.job.is_some()
            }
            42 if checked && unchanged => {
                self.confirm_rule(w, cx);
                self.projection.is_some()
                    && self.order.indices() == [0, 1]
                    && self.source_name(1, 2) == "城市"
                    && self.ready_to_compare()
            }
            43 => {
                self.offer_save_rule(w, cx);
                self.view_rule_scope(w, cx);
                self.scope_editor
                    .as_ref()
                    .is_some_and(|e| e.draft.pairs == 6)
            }
            44 => {
                self.scope_key("enter", true, false, w, cx);
                matches!(self.dialog, Some(Dialog::SaveRule(_)))
                    && self.rule_scope_focus.is_focused(w)
            }
            _ => false,
        }
    }

    fn smoke_guide(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        // The flag is set during prepaint, so merely changing the guide
        // state without a visible target does not pass this check.
        const STEPS: [Step; 6] = [
            Step::Sample,
            Step::Order,
            Step::Line,
            Step::Compare,
            Step::Difference,
            Step::Price,
        ];
        match step {
            45 => {
                self.dismiss(w, cx);
                self.reset(cx);
                self.start_guide(w, cx);
                true
            }
            46..=51 => {
                let expected = STEPS[(step - 46) as usize];
                self.guide.painted.get() == expected && self.guide_key("enter", false, w, cx)
            }
            52 => {
                let ok = matches!(self.dialog, Some(Dialog::Field(_)))
                    && self.guide.step == Step::Complete
                    && self.review.as_ref().is_some_and(|r| {
                        r.kind == Some(Kind::Changed)
                            && r.rows.len() == 6
                            && r.field_values(super::guide::PRICE)
                                == [Some("168.00"), Some("158.00")]
                    });
                self.dismiss(w, cx);
                ok && self.review.is_some() && !self.guide.showing()
            }
            53 => {
                self.start_guide(w, cx);
                self.guide.practice.is_some()
            }
            54 => {
                let shown = self
                    .guide
                    .practice
                    .as_ref()
                    .is_some_and(|v| v.read(cx).guide.painted.get() == Step::Sample);
                shown && !self.close_window(w, cx) && self.guide.practice.is_none()
            }
            55 => {
                self.review
                    .as_ref()
                    .is_some_and(|r| r.kind == Some(Kind::Changed) && r.rows.len() == 6)
                    && self.order.indices() == [0, 1]
                    && self.focus.is_focused(w)
            }
            _ => false,
        }
    }

    // Return synthetic I/O errors from a real worker. Never fill the runner's
    // disk or open a native save picker during a headless smoke test.
    fn smoke_storage(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        const EXPORT: TaskType = TaskType::Export {
            html: true,
            all: false,
        };
        let full = |desk: &mut Self, mode, cx: &mut Context<Self>| {
            desk.launch(mode, cx, |_, _| {
                Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into())
            });
        };
        match step {
            56 => full(self, EXPORT, cx),
            57 => {
                if !matches!(self.dialog, Some(Dialog::OutputFull(EXPORT)))
                    || !self
                        .review
                        .as_ref()
                        .is_some_and(|r| r.kind == Some(Kind::Changed))
                {
                    return false;
                }
                self.dismiss(w, cx);
                self.edit(w, cx);
                self.show_dialog(Dialog::Workspace(self.focus.clone()), w, cx);
            }
            58 if matches!(self.dialog, Some(Dialog::Workspace(_))) => {
                self.dismiss(w, cx);
                full(self, TaskType::Compare, cx);
            }
            59 if matches!(self.dialog, Some(Dialog::WorkspaceFull)) => {
                self.dismiss(w, cx);
                full(self, TaskType::SaveRule, cx);
            }
            60 if matches!(self.dialog, Some(Dialog::OutputFull(TaskType::SaveRule))) => {
                self.dismiss(w, cx);
                return self.ready_to_compare() && self.order.indices() == [0, 1];
            }
            _ => return false,
        }
        true
    }

    fn smoke_query(&mut self, mode: Mode, query: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.open_lookup(mode, w, cx);
        self.replace_text_in_range(None, query, w, cx);
        self.lookup_key("enter", false, false, w, cx);
    }

    // Exercise GPUI's marked text and real focus handles before continuing
    // with the demo. A separate frame paints the duplicate warnings.
    fn smoke_keys(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if step == 0 {
            self.setup_key("f", true, false, w, cx);
            self.replace_and_mark_text_in_range(None, "明细", None, w, cx);
            self.open_preferences(w, cx);
            if self.dialog.is_some() {
                return false;
            }
            self.setup_key("enter", true, false, w, cx);
            self.setup_key("enter", false, false, w, cx);
            if self.job.is_some() || self.order.indices() != [0, 1] {
                return false;
            }
            self.replace_text_in_range(None, "明细", w, cx);
            self.setup_key("enter", false, false, w, cx);
            return self.columns.current() == Some(1) && self.order.indices() == [0];
        }
        if self.checks.iter().any(|s| s.groups != 2) || !self.column_query.focus.is_focused(w) {
            return false;
        }
        self.setup_key("enter", false, false, w, cx);
        self.setup_key("escape", false, false, w, cx);
        self.setup_key("f6", false, false, w, cx);
        self.setup_key("up", false, true, w, cx);
        if self.order.indices() != [1, 0] || self.columns.current() != Some(1) {
            return false;
        }
        self.setup_key("down", false, true, w, cx);
        if self.order.indices() != [0, 1] {
            return false;
        }
        self.setup_key("enter", true, false, w, cx);
        self.job.is_some()
    }
}
