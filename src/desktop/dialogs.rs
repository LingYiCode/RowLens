//! Modal actions share a focus boundary, Escape handling, and a fixed title bar.
use gpui::{ClipboardItem, Context, Div, FontWeight, Window, div, prelude::*, px};

use super::{
    Desk, icons as i,
    preferences::Storage,
    setup::delimiter_name,
    style::*,
    work::{Output, TaskType},
};

pub(super) enum Dialog {
    Error(String),
    Preferences(gpui::FocusHandle),
    Shortcuts,
    Delimiter(usize),
    Field(usize),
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
        self.dialog = Some(dialog);
        self.modal_focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.native_dialog {
            return;
        }
        if let Some(Dialog::Preferences(previous)) = self.dialog.take() {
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
        match key {
            "escape" => self.dismiss(w, cx),
            "enter" if cmd && matches!(self.dialog, Some(Dialog::Export { .. })) => {
                self.save(w, cx)
            }
            "enter"
                if self.modal_focus.is_focused(w)
                    && matches!(self.dialog, Some(Dialog::Error(_))) =>
            {
                self.dismiss(w, cx)
            }
            _ => (),
        }
    }

    pub(super) fn open_export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = &self.review
            && r.comparison.summary.total_differences() > 0
        {
            let all = r.kind.is_none() || r.rows.is_empty();
            self.show_dialog(Dialog::Export { html: false, all }, w, cx);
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
                    view.launch(TaskType::Export, cx, move |stop, progress| {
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

    fn choose_temp(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.native_dialog {
            return;
        }
        let folder = rfd::AsyncFileDialog::new()
            .set_parent(w)
            .set_title("选择存放临时数据的文件夹");
        self.native_dialog = true;
        cx.spawn(async move |view, cx| {
            let dest = folder.pick_folder().await;
            let _ = view.update(cx, |view, cx| {
                view.native_dialog = false;
                if let Some(folder) = dest {
                    view.settings.temp_dir = Some(folder.path().to_owned());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn dialog_view(&self, dialog: &Dialog, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let (heading, content) = match dialog {
            Dialog::Shortcuts => ("快捷键", self.shortcuts()),
            Dialog::Preferences(_) => ("偏好设置", self.preferences(cx)),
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
            Dialog::Delimiter(idx) => ("设置分隔符", self.delimiters(*idx, cx)),
            Dialog::Field(idx) => ("字段详情", self.field_dialog(*idx, cx)),
            Dialog::Export { html, all } => ("导出结果", self.export_options(*html, *all, cx)),
        };
        let panel = col()
            .w(px(480.))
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
                    .child(
                        ui.symbol("close-modal", i::X, "关闭   Esc")
                            .on_click(cx.listener(|view, _, w, cx| view.dismiss(w, cx))),
                    ),
            )
            .child(
                col()
                    .id("modal-inner")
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

    fn shortcuts(&self) -> Div {
        let ui = self.theme;
        let cmd = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let entries = [
            ("选择文件", format!("{cmd} + O")),
            ("分别选择原表、新表", format!("{cmd} + 1 / 2")),
            ("粘贴文件或路径", format!("{cmd} + V")),
            ("打开订单示例", format!("{cmd} + Shift + O")),
            ("上下移动或勾选匹配列", "↑  ↓     Space".to_owned()),
            ("搜索列名，回车勾选", format!("{cmd} + F")),
            ("切换匹配顺序面板", "F6".to_owned()),
            ("调整顺序或移除选中列", "Shift + ↑ ↓   /   Del".to_owned()),
            ("开始对账", format!("{cmd} + Enter")),
            ("查找匹配键或按列表序号跳转", format!("{cmd} + F / G")),
            ("查找下一条或上一条", "F3  /  Shift + F3".to_owned()),
            ("筛选字段名", format!("{cmd} + Shift + F")),
            ("切换差异分类", "1  –  5".to_owned()),
            ("切换记录", "↑  ↓".to_owned()),
            ("上一页或下一页", "Page Up / Down".to_owned()),
            ("复制所选匹配键", format!("{cmd} + C")),
            ("导出结果", format!("{cmd} + E")),
            ("新建对账", format!("{cmd} + N")),
            ("外观与偏好设置", format!("{cmd} + ,")),
            ("关闭查找或弹窗、取消处理、调整对账", "Esc".to_owned()),
        ];
        col()
            .gap(px(if self.compact { 1. } else { 3. }))
            .children(entries.into_iter().map(|(name, key)| {
                row()
                    .h(px(if self.compact { 22. } else { 25. }))
                    .flex_none()
                    .justify_between()
                    .child(ui.text(name, 14., TEXT))
                    .child(ui.keycap(key))
            }))
    }

    fn preferences(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let display = self.preferences.values.get();
        let (hint, hint_color) = match self.preferences.storage.get() {
            Storage::Local => ("仅保存外观与动效，其他设置仅本次有效", MUTED),
            Storage::Temporary => ("示例模式下的设置仅本次有效", MUTED),
            Storage::Unavailable => ("偏好文件不可用，改动仅本次有效", AMBER),
        };
        let path = self.settings.temp_dir.as_ref().map_or_else(
            || "系统临时目录".into(),
            |p| p.to_string_lossy().into_owned(),
        );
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
            .child(
                col()
                    .gap(px(8.))
                    .child(ui.title("临时文件位置", 14.))
                    .child(
                        row()
                            .id("directory")
                            .gap(px(8.))
                            .text_color(ui.paint(MUTED))
                            .child(ui.icon(i::HARD_DRIVE, 16.))
                            .child(ui.text(path.clone(), 13., TEXT).truncate().flex_1())
                            .tooltip(ui.tip(path))
                            .when(self.settings.temp_dir.is_some(), |d| {
                                d.child(
                                    ui.symbol("clear-directory", i::ROTATE_CCW, "恢复默认")
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.settings.temp_dir = None;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                ui.button("folder")
                                    .child("选择文件夹")
                                    .on_click(cx.listener(|v, _, w, cx| v.choose_temp(w, cx))),
                            ),
                    ),
            )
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

    fn delimiters(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let Some(source) = &self.sources[side] else {
            return col();
        };
        let opts = [None, Some(b','), Some(b'\t'), Some(b';'), Some(b'|')];
        col()
            .gap(px(6.))
            .child(ui.text(source.name(), 14., TEXT).truncate().mb(px(7.)))
            .children(opts.into_iter().enumerate().map(|(ix, delim)| {
                let selected = delim == source.input.delimiter;
                ui.ghost(("separator", ix))
                    .justify_between()
                    .h(px(38.))
                    .child(delimiter_name(delim))
                    .when(selected, |d| {
                        d.bg(ui.paint(MINT))
                            .text_color(ui.paint(GREEN))
                            .child(ui.icon(i::CHECK, 16.).text_color(ui.paint(GREEN)))
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.dismiss(w, cx);
                        if !selected {
                            app.change_delimiter(side, delim, cx);
                        }
                    }))
            }))
    }

    fn field_dialog(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let Some(r) = &self.review else { return col() };
        col()
            .gap(px(12.))
            .child(ui.title(r.field_name(ix), 15.).truncate())
            .children(
                r.field_values(ix)
                    .into_iter()
                    .enumerate()
                    .map(|(side, value)| {
                        // Bound layout work; copying always uses the entire cell.
                        let raw = value.unwrap_or_default();
                        let mut chars = raw.chars();
                        let mut content = chars.by_ref().take(4000).collect::<String>();
                        if chars.next().is_some() {
                            content.push_str(" …（已截断显示，复制可获取完整内容）");
                        }
                        if content.is_empty() {
                            content = if value.is_none() {
                                "无对应记录"
                            } else {
                                "空值"
                            }
                            .into();
                        }
                        col()
                            .gap(px(5.))
                            .child(
                                row()
                                    .justify_between()
                                    .child(ui.tag(
                                        if side == 0 {
                                            "A   原表"
                                        } else {
                                            "B   新表"
                                        },
                                        side,
                                    ))
                                    .when(value.is_some(), |d| {
                                        d.child(
                                            ui.ghost(("copy-value", side))
                                                .child(ui.icon(i::COPY, 14.))
                                                .child("复制原值")
                                                .on_click(cx.listener(move |app, _, w, cx| {
                                                    if let Some(raw) = app
                                                        .review
                                                        .as_ref()
                                                        .and_then(|r| r.field_values(ix)[side])
                                                    {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                raw.to_string(),
                                                            ),
                                                        );
                                                        app.dismiss(w, cx);
                                                        app.notice(
                                                            i::CIRCLE_CHECK,
                                                            "已复制原值",
                                                            None,
                                                            cx,
                                                        );
                                                    }
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                col()
                                    .id(("cell-content", side))
                                    .max_h(px(118.))
                                    .overflow_y_scroll()
                                    .rounded(px(8.))
                                    .bg(ui.paint(CANVAS))
                                    .p(px(12.))
                                    .child(ui.text(content, 14., TEXT)),
                            )
                    }),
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
                        ui.text(format!("选中 {} 条", number(count)), 13., TEXT)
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
