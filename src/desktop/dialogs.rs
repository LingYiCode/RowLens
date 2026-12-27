//! Modal actions share a focus boundary, Escape handling, and a fixed title bar.
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px};

use super::{
    Desk,
    field_detail::FieldDetail,
    icons as i,
    preferences::Storage,
    read_format::ReadFormat,
    style::*,
    work::{Output, TaskType},
};

pub(super) enum Dialog {
    Error(String),
    Exit(TaskType),
    Preferences(gpui::FocusHandle),
    Workspace(gpui::FocusHandle),
    WorkspaceFull,
    OutputFull(TaskType),
    Shortcuts,
    Reading(ReadFormat),
    Rule(Box<super::rule_flow::RuleDraft>),
    SaveRule(std::sync::Arc<reconcile::RuleSet>),
    Field(Box<FieldDetail>),
    Export { html: bool, all: bool },
}

impl Desk {
    pub(super) fn open_preferences(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if [&self.query, &self.column_query, &self.field_query]
            .iter()
            .any(|input| input.focus.is_focused(w) && input.marked.is_some())
        {
            return;
        }
        let previous = w.focused(cx).unwrap_or_else(|| self.focus.clone());
        self.show_dialog(Dialog::Preferences(previous), w, cx);
    }

    pub(super) fn show_dialog(&mut self, dialog: Dialog, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() || self.native_dialog {
            return;
        }
        self.notice = None;
        if matches!(dialog, Dialog::Shortcuts)
            && (self.from_keyboard || self.guide.previous_focus.is_none())
        {
            self.guide.previous_focus = w.focused(cx);
        }
        if matches!(dialog, Dialog::Preferences(_) | Dialog::Workspace(_)) {
            self.check_capacity(cx);
        }
        self.dialog = Some(dialog);
        self.modal_focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.native_dialog {
            return;
        }
        let dialog = self.dialog.take();
        if matches!(dialog, Some(Dialog::Field(_)))
            && self.guide.step == super::guide::Step::Complete
        {
            self.leave_guide(w, cx);
            return;
        }
        if let Some(Dialog::Preferences(previous)) = dialog {
            previous.focus(w, cx);
            let save = self.preferences.save(cx);
            cx.spawn(async move |this, cx| {
                if !save.await {
                    let _ = this.update(cx, |view, cx| {
                        view.preferences.storage.set(Storage::Unavailable);
                        view.notice(i::CIRCLE_ALERT, "无法保存偏好，改动仅本次有效", None, cx);
                    });
                }
            })
            .detach();
        } else if let Some(Dialog::Workspace(previous)) = dialog {
            previous.focus(w, cx);
        } else if let Some(Dialog::Field(detail)) = dialog {
            detail.previous.focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn dialog_key(
        &mut self,
        key: &str,
        cmd: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.dialog, Some(Dialog::Reading(_))) {
            return self.read_key(key, cmd, w, cx);
        }
        match key {
            "escape" => self.dismiss(w, cx),
            "pageup" | "pagedown" | "home" | "end"
                if matches!(self.dialog, Some(Dialog::Field(_))) =>
            {
                let Some(Dialog::Field(detail)) = &self.dialog else {
                    return;
                };
                let handle = &detail.scroll;
                let step = (handle.bounds().size.height - px(32.)).max(px(1.));
                let mut offset = handle.offset();
                offset.y = match key {
                    "home" => px(0.),
                    "end" => -handle.max_offset().y,
                    "pageup" => offset.y + step,
                    _ => offset.y - step,
                }
                .clamp(-handle.max_offset().y, px(0.));
                handle.set_offset(offset);
                w.prevent_default();
                cx.notify();
            }
            "enter" if cmd && matches!(self.dialog, Some(Dialog::Export { .. })) => {
                self.save(w, cx)
            }
            "enter" if cmd || self.modal_focus.is_focused(w) => match &self.dialog {
                Some(Dialog::Rule(_)) => self.confirm_rule(w, cx),
                Some(Dialog::SaveRule(_)) => self.save_rule(w, cx),
                Some(Dialog::OutputFull(_)) => self.retry_output(w, cx),
                Some(Dialog::WorkspaceFull) => self.dismiss(w, cx),
                Some(Dialog::Error(_) | Dialog::Exit(_) | Dialog::Workspace(_)) => {
                    self.dismiss(w, cx)
                }
                Some(Dialog::Field(_)) if self.guide.step == super::guide::Step::Complete => {
                    self.dismiss(w, cx)
                }
                _ => (),
            },
            _ => (),
        }
    }

    pub(super) fn open_export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = &self.review
            && (r.comparison.summary.total_differences() > 0 || r.comparison.column_scope.is_some())
        {
            let all = r.kind.is_none() || r.rows.is_empty();
            self.show_dialog(
                Dialog::Export {
                    html: r.comparison.summary.total_differences() == 0,
                    all,
                },
                w,
                cx,
            );
        }
    }

    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.native_dialog {
            return;
        }
        let Some(Dialog::Export { html, all }) = self.dialog else {
            return;
        };
        let Some(r) = &self.review else { return };
        let comparison = r.comparison.clone();
        let scope = if all { None } else { r.kind };
        let ext = if html { "html" } else { "csv" };
        self.native_dialog = true;
        let save = rfd::AsyncFileDialog::new()
            .set_parent(w)
            .set_title("选择新的导出文件")
            .set_file_name(format!("rowlens-diff.{ext}"))
            .add_filter(if html { "HTML 报告" } else { "CSV 表格" }, &[ext]);
        cx.spawn(async move |view, cx| {
            let dest = save.save_file().await;
            let _ = view.update(cx, |view, cx| {
                view.native_dialog = false;
                if let Some(file) = dest {
                    let mut path = file.path().to_owned();
                    if path.extension().is_none() {
                        path.set_extension(ext);
                    }
                    view.launch(TaskType::Export { html, all }, cx, move |stop, progress| {
                        if html {
                            crate::report::export_html(&comparison, &path, scope, stop, progress)?;
                        } else {
                            comparison.export_csv(&path, scope, true, stop, progress)?;
                        }
                        Ok(Output::Export(path))
                    });
                }
            });
        })
        .detach();
    }

    fn retry_output(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::OutputFull(action)) = self.dialog else {
            return;
        };
        if self.native_dialog {
            return;
        }
        // Restore the same choice underneath the native picker. Cancelling
        // that picker must keep the format, scope and current review.
        if let TaskType::Export { html, all } = action {
            self.show_dialog(Dialog::Export { html, all }, w, cx);
            self.save(w, cx);
        } else if action == TaskType::SaveRule {
            self.dismiss(w, cx);
            self.offer_save_rule(w, cx);
            self.save_rule(w, cx);
        }
    }

    fn output_full(&self, exporting: bool, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let message = if exporting {
            "导出位置的可用空间或配额不足。已保留对账结果、筛选与导出选项。请释放空间或另选磁盘保存。"
        } else {
            "规则保存位置的可用空间或配额不足。已保留当前配置。请释放空间或另选磁盘保存。"
        };
        col().gap(px(18.)).child(ui.text(message, 14., TEXT)).child(
            row()
                .justify_end()
                .gap(px(9.))
                .child(
                    ui.ghost("space-back")
                        .child("返回")
                        .on_click(cx.listener(|desk, _, w, cx| desk.dismiss(w, cx))),
                )
                .child(
                    ui.primary("space-choose", true)
                        .child(ui.icon(i::FOLDER_OPEN, 16.).text_color(ui.paint(ON_GREEN)))
                        .child("重新选择保存位置")
                        .on_click(cx.listener(|desk, _, w, cx| desk.retry_output(w, cx))),
                ),
        )
    }

    pub(super) fn dialog_view(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ui = self.theme;
        let (heading, content) = match dialog {
            Dialog::Shortcuts => ("快捷键", self.shortcuts()),
            Dialog::Preferences(_) => ("偏好设置", self.preferences(cx)),
            Dialog::Workspace(_) => ("工作盘", self.workspace_panel(false, cx)),
            Dialog::WorkspaceFull => ("工作盘空间不足", self.workspace_panel(true, cx)),
            Dialog::OutputFull(action) => (
                "保存位置空间不足",
                self.output_full(matches!(action, TaskType::Export { .. }), cx),
            ),
            Dialog::Exit(mode) => self.exit_options(*mode, cx),
            Dialog::Error(message) => (
                "操作未完成",
                col()
                    .gap(px(16.))
                    .child(
                        col()
                            .id("message")
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .child(ui.text(compact(message, 2500), 14., TEXT)),
                    )
                    .child(
                        row().justify_end().child(
                            ui.primary("ack", true)
                                .child("知道了")
                                .on_click(cx.listener(|view, _, w, cx| view.dismiss(w, cx))),
                        ),
                    ),
            ),
            Dialog::Reading(settings) => ("读取格式", self.read_panel(settings, window, cx)),
            Dialog::Rule(draft) => ("载入对账规则", self.rule_panel(draft, cx)),
            Dialog::SaveRule(rule) => ("保存对账规则", self.save_rule_panel(rule, cx)),
            Dialog::Field(detail) => ("字段详情", self.field_dialog(detail, cx)),
            Dialog::Export { html, all } => ("导出结果", self.export_options(*html, *all, cx)),
        };
        let panel = col()
            .w(px(
                if matches!(dialog, Dialog::Rule(_) | Dialog::SaveRule(_)) {
                    536.
                } else {
                    480.
                },
            ))
            .max_h(px(if self.compact { 535. } else { 630. }))
            .rounded(px(15.))
            .shadow_lg()
            .bg(ui.paint(PAPER))
            .child(
                row()
                    .flex_none()
                    .pt(px(16.))
                    .px(px(21.))
                    .justify_between()
                    .child(ui.title(heading, 19.))
                    .when(matches!(dialog, Dialog::Shortcuts), |bar| {
                        bar.child(div().flex_1()).child(
                            ui.ghost("start-guide")
                                .mr(px(8.))
                                .child(ui.icon(i::BOOK, 16.))
                                .child("操作引导")
                                .on_click(cx.listener(|desk, _, w, cx| desk.start_guide(w, cx))),
                        )
                    })
                    .when(
                        matches!(dialog,Dialog::Field(d) if d.scroll.max_offset().y>px(0.)),
                        |r| r.child(ui.text("上下滚动查看  ·  Page Up / Down", 12., MUTED)),
                    )
                    .child(
                        ui.symbol("close-modal", i::X, "关闭   Esc")
                            .on_click(cx.listener(|view, _, w, cx| view.dismiss(w, cx))),
                    ),
            )
            .child(
                col()
                    .id("modal-inner")
                    .map(|body| {
                        if let Dialog::Field(detail) = dialog {
                            body.track_scroll(&detail.scroll)
                        } else {
                            body
                        }
                    })
                    .overflow_y_scroll()
                    .px(px(23.))
                    .py(px(18.))
                    .child(content),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("backdrop")
                    .bg(ui.scrim())
                    .on_click(cx.listener(|view, _, w, cx| view.dismiss(w, cx))),
            )
            .child(
                col()
                    .id("modal")
                    .tab_group()
                    .tab_index(0)
                    .tab_stop(false)
                    .track_focus(&self.modal_focus)
                    .occlude()
                    .child(self.animate(panel, "modal-entry", 150)),
            )
    }

    fn exit_options(&self, mode: TaskType, cx: &mut Context<Self>) -> (&'static str, Div) {
        let ui = self.theme;
        let (heading, stop, keep, note) = match mode {
            TaskType::Export { .. } => (
                "导出仍在进行",
                "取消导出并退出",
                "继续导出",
                "退出会取消本次导出，并清理未完成的文件。已保存的文件会保留。",
            ),
            TaskType::SaveRule => (
                "规则仍在保存",
                "取消保存并退出",
                "继续保存",
                "退出会取消这次保存。已保存的规则文件会保留。",
            ),
            _ => (
                "对账仍在进行",
                "取消对账并退出",
                "继续对账",
                "退出会丢失本次进度。行鉴将清理临时文件，保留两份原始表格。",
            ),
        };
        (
            heading,
            col().gap(px(22.)).child(ui.text(note, 14., TEXT)).child(
                row()
                    .justify_end()
                    .gap(px(10.))
                    .child(
                        ui.button("confirm-exit")
                            .h(px(38.))
                            .text_color(ui.paint(RED))
                            .child(stop)
                            .on_click(cx.listener(|app, _, _, cx| app.confirm_exit(cx))),
                    )
                    .child(
                        ui.primary("continue-job", true)
                            .child(keep)
                            .child(ui.keycap("Esc"))
                            .on_click(cx.listener(|app, _, window, cx| app.dismiss(window, cx))),
                    ),
            ),
        )
    }

    fn shortcuts(&self) -> Div {
        let ui = self.theme;
        let cmd = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let entries = [
            ("选择文件", format!("{cmd} + O")),
            ("分别选择原表、新表", format!("{cmd} + 1 / 2")),
            ("原表、新表的编码和分隔符", "F7 / F8".to_owned()),
            ("粘贴文件或路径", format!("{cmd} + V")),
            ("打开订单示例", format!("{cmd} + Shift + O")),
            ("载入 / 保存对账规则", format!("{cmd} + Shift + L / S")),
            ("打开对比范围或规则明细", format!("{cmd} + Shift + M")),
            ("上下移动或勾选匹配列", "上下键     Space".to_owned()),
            ("搜索列名，回车勾选", format!("{cmd} + F")),
            ("切换匹配顺序面板", "F6".to_owned()),
            (
                "调整顺序或移除选中列",
                "Shift + 上下键   /   Del".to_owned(),
            ),
            ("开始对账", format!("{cmd} + Enter")),
            ("查找匹配键或按列表序号跳转", format!("{cmd} + F / G")),
            ("查找下一条或上一条", "F3  /  Shift + F3".to_owned()),
            ("筛选字段名", format!("{cmd} + Shift + F")),
            ("筛选到一列时打开字段详情", format!("{cmd} + Enter")),
            ("切换差异分类", "1  –  5".to_owned()),
            ("切换记录", "上下键".to_owned()),
            ("上一页或下一页", "Page Up / Down".to_owned()),
            ("复制所选匹配键", format!("{cmd} + C")),
            ("导出结果", format!("{cmd} + E")),
            ("新建对账", format!("{cmd} + N")),
            ("外观与偏好设置", format!("{cmd} + ,")),
            ("关闭查找或弹窗、取消处理、调整对账", "Esc".to_owned()),
        ];
        let scope_shortcuts = [
            ("切换列表与列名搜索", "F6".to_owned()),
            ("搜索两侧列名", format!("{cmd} + F")),
            ("移动或翻页", "上下键   Page Up / Down".to_owned()),
            ("跳到首列或末列", "Home / End".to_owned()),
            ("切换待处理、已配对、已排除", format!("{cmd} + 1 / 2 / 3")),
            ("选对应列、配对、拆开或恢复", "Enter".to_owned()),
            ("排除当前列或两侧配对列", "Del".to_owned()),
            ("撤销操作", format!("{cmd} + Z")),
            ("应用范围或返回审阅", format!("{cmd} + Enter")),
            ("清空搜索、返回或取消", "Esc".to_owned()),
        ];
        let read_only = [
            ("切换列表与列名搜索", "F6".to_owned()),
            ("搜索两侧列名", format!("{cmd} + F")),
            ("切换匹配键、已配对、已排除", format!("{cmd} + 1 / 2 / 3")),
            ("移动或翻页", "上下键   Page Up / Down".to_owned()),
            ("跳到首列或末列", "Home / End".to_owned()),
            ("清空搜索或返回", "Esc".to_owned()),
        ];
        let entries = if self.scope_editor.is_some() && self.scope_readonly() {
            read_only.as_slice()
        } else if self.scope_editor.is_some() {
            scope_shortcuts.as_slice()
        } else {
            entries.as_slice()
        };
        col()
            .gap(px(if self.compact { 1. } else { 3. }))
            .children(entries.iter().map(|(name, key)| {
                row()
                    .h(px(if self.compact { 22. } else { 25. }))
                    .flex_none()
                    .justify_between()
                    .child(ui.text(*name, 14., TEXT))
                    .child(ui.keycap(key.clone()))
            }))
    }

    fn preferences(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let display = self.preferences.values.get();
        let (hint, hint_color) = match self.preferences.storage.get() {
            Storage::Local => ("工作盘与排序缓冲区仅本次有效", MUTED),
            Storage::Temporary => ("示例模式下的设置仅本次有效", MUTED),
            Storage::Unavailable => ("偏好文件不可用，改动仅本次有效", AMBER),
        };
        col()
            .gap(px(if self.compact { 14. } else { 19. }))
            .child(
                col().gap(px(8.)).child(ui.title("外观", 14.)).child(
                    row().gap(px(9.)).children(
                        [
                            (Appearance::System, "跟随系统", i::MONITOR),
                            (Appearance::Light, "浅色", i::SUN),
                            (Appearance::Dark, "深色", i::MOON),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (appearance, label, glyph))| {
                            let active = display.appearance == appearance;
                            let color = ui.paint(if active { GREEN } else { TEXT });
                            ui.button(("appearance", index))
                                .flex_1()
                                .h(px(38.))
                                .text_color(color)
                                .child(ui.icon(glyph, 16.).text_color(color))
                                .child(label)
                                .when(active, |button| {
                                    button
                                        .bg(ui.paint(MINT))
                                        .border_color(color)
                                        .child(ui.icon(i::CHECK, 14.).text_color(color))
                                })
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.set_appearance(appearance, cx);
                                }))
                        }),
                    ),
                ),
            )
            .child(
                col()
                    .gap(px(8.))
                    .child(ui.title("排序缓冲区", 14.))
                    .child(ui.text(
                        "仅控制排序内存。大文件还需要充足的临时磁盘空间。",
                        13.,
                        MUTED,
                    ))
                    .child(
                        row()
                            .gap(px(9.))
                            .children([24, 48, 96, 192].into_iter().map(|m| {
                                ui.button(("budget", m))
                                    .flex_1()
                                    .child(format!("{m} MiB"))
                                    .when(self.settings.memory_mib == m, |b| {
                                        b.bg(ui.paint(MINT))
                                            .text_color(ui.paint(GREEN))
                                            .border_color(ui.paint(GREEN))
                                    })
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.settings.memory_mib = m;
                                        cx.notify();
                                    }))
                            })),
                    ),
            )
            .child(self.workspace_controls(cx))
            .child(
                row()
                    .justify_between()
                    .h(px(32.))
                    .child(
                        ui.clickable("motion")
                            .gap(px(9.))
                            .rounded(px(5.))
                            .p(px(4.))
                            .child(ui.check(self.settings.reduce_motion))
                            .child(ui.text("减少动态效果", 14., TEXT))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.preferences
                                    .update(|p| p.reduce_motion = Some(!v.settings.reduce_motion));
                                cx.notify();
                            })),
                    )
                    .when(display.reduce_motion.is_some(), |row| {
                        row.child(
                            ui.ghost("motion-reset")
                                .child(ui.icon(i::ROTATE_CCW, 15.))
                                .child("恢复跟随系统")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.preferences.update(|p| p.reduce_motion = None);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(display.reduce_motion.is_none(), |row| {
                        row.child(ui.text("跟随系统", 13., MUTED))
                    }),
            )
            .child(
                row()
                    .justify_between()
                    .pt(px(13.))
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .child(ui.text(hint, 13., hint_color))
                    .child(
                        ui.primary("pref-ok", true)
                            .child("完成")
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss(w, cx))),
                    ),
            )
    }

    fn export_options(&self, html: bool, all: bool, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let Some(r) = &self.review else { return col() };
        let kind = if all { None } else { r.kind };
        let count = r.comparison.summary.count(kind);
        col()
            .gap(px(14.))
            .child(ui.title("导出格式", 14.))
            .children(
                [
                    (
                        false,
                        "CSV 表格",
                        "导出所选范围的全部记录，转义可能的公式。",
                        i::FILE_SPREADSHEET,
                    ),
                    (
                        true,
                        "交互式 HTML 报告",
                        "可离线浏览，最多 5,000 条、16 MiB 数据。",
                        i::FILE_CODE2,
                    ),
                ]
                .into_iter()
                .filter(|(html, _, _, _)| *html || r.comparison.summary.total_differences() > 0)
                .map(|(as_html, label, help, glyph)| {
                    let selected = as_html == html;
                    ui.clickable(("format", usize::from(as_html)))
                        .p(px(13.))
                        .gap(px(12.))
                        .border_1()
                        .rounded(px(9.))
                        .border_color(ui.paint(if selected { GREEN } else { LINE }))
                        .bg(ui.paint(if selected { SELECTED } else { PAPER }))
                        .text_color(ui.paint(GREEN))
                        .hover(|s| s.border_color(ui.paint(GREEN)))
                        .child(ui.icon(glyph, 24.).text_color(ui.paint(GREEN)))
                        .child(
                            col()
                                .flex_1()
                                .gap(px(3.))
                                .child(ui.title(label, 14.))
                                .child(ui.text(help, 13., MUTED)),
                        )
                        .when(selected, |d| {
                            d.child(ui.icon(i::CIRCLE_CHECK, 17.).text_color(ui.paint(GREEN)))
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dialog = Some(Dialog::Export { html: as_html, all });
                            cx.notify();
                        }))
                }),
            )
            .when_some(r.kind.filter(|_| !r.rows.is_empty()), |d, k| {
                d.child(
                    ui.clickable("export-scope")
                        .gap(px(8.))
                        .py(px(4.))
                        .child(ui.check(!all))
                        .child(ui.text(format!("仅导出当前分类「{}」", k.label()), 14., TEXT))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dialog = Some(Dialog::Export { html, all: !all });
                            cx.notify();
                        })),
                )
            })
            .child(
                row()
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .pt(px(15.))
                    .gap(px(8.))
                    .child(
                        ui.text(
                            if r.comparison.summary.total_differences() == 0 {
                                "无差异，报告含对比范围".into()
                            } else {
                                format!("选中 {} 条", number(count))
                            },
                            13.,
                            TEXT,
                        )
                        .truncate()
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        ui.button("export-cancel")
                            .child("取消")
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss(w, cx))),
                    )
                    .child(
                        ui.primary("save", true)
                            .child("选择保存位置")
                            .child(ui.icon(i::ARROW_RIGHT, 15.).text_color(ui.paint(ON_GREEN)))
                            .on_click(cx.listener(|app, _, w, cx| app.save(w, cx))),
                    ),
            )
    }
}
