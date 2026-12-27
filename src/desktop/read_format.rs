//! A retry is provisional. Only a successful preview replaces the current
//! source, so a wrong decoder cannot discard key order or column mappings.
use super::{
    Desk,
    dialogs::Dialog,
    icons as i,
    setup::{Source, delimiter_name},
    style::*,
    work::{Output, TaskType},
};
use gpui::{Context, Div, Window, prelude::*, px};
use reconcile::{Encoding, Error, Input, InputSide};

const SEPARATORS: [Option<u8>; 5] = [None, Some(b','), Some(b'\t'), Some(b';'), Some(b'|')];
const SIDES: [&str; 2] = ["A   原表", "B   新表"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Format {
    encoding: Encoding,
    separator: Option<u8>,
}
impl From<&Input> for Format {
    fn from(input: &Input) -> Self {
        Self {
            encoding: input.encoding,
            separator: input.delimiter,
        }
    }
}

pub(super) struct ReadFormat {
    side: usize,
    choice: Format,
    separator_active: bool,
    issue: Option<String>,
}

impl ReadFormat {
    fn new(side: usize, input: &Input, issue: Option<String>) -> Self {
        Self {
            side,
            choice: input.into(),
            separator_active: false,
            issue,
        }
    }

    fn selected(&self, separator: bool) -> usize {
        if separator {
            SEPARATORS.iter().position(|v| *v == self.choice.separator)
        } else {
            Encoding::ALL
                .iter()
                .position(|v| *v == self.choice.encoding)
        }
        .unwrap_or_default()
    }

    fn select(&mut self, separator: bool, index: usize) {
        self.separator_active = separator;
        if separator {
            self.choice.separator = SEPARATORS[index]
        } else {
            self.choice.encoding = Encoding::ALL[index]
        }
    }

    fn candidate(&self, input: &Input) -> Input {
        let mut next = input.clone();
        next.encoding = self.choice.encoding;
        next.delimiter = self.choice.separator;
        next
    }

    fn help(&self) -> &'static str {
        match self.choice.encoding {
            Encoding::Utf8 => "默认使用 UTF-8。若文字显示异常，请按文件来源选择编码。",
            Encoding::Gb18030 => "按 WHATWG GB18030 读取 GBK 和 GB18030。旧版扩展字符可能不同。",
            Encoding::Big5 => "WHATWG Big5 与 Windows CP950 部分字符不同，请核对样本。",
            Encoding::Utf16Le => "小端字节序。若有文件标记，应为 FF FE。",
            Encoding::Utf16Be => "大端字节序。若有文件标记，应为 FE FF。",
        }
    }
}

pub(super) fn preview_error(error: &Error) -> String {
    match error {
        Error::Decoding {
            encoding,
            record,
            byte,
            message,
            ..
        } => format!(
            "{}  ·  来源记录 #{}，原文件第 {} 字节。{}",
            encoding.label(),
            number(*record),
            number(*byte),
            message
        ),
        other => other.to_string(),
    }
}

pub(super) fn card_format(encoding: Encoding, delimiter: Option<u8>) -> String {
    let name = if encoding == Encoding::Gb18030 {
        "GB18030"
    } else {
        encoding.label()
    };
    format!("{name}  ·  {}", delimiter_name(delimiter))
}

impl Desk {
    pub(super) fn read_settings(&mut self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_some()
            || self.scope_editor.is_some()
            || self.review.is_some()
            || self.column_query.marked.is_some()
            || self.job.is_some()
            || self.native_dialog
        {
            return;
        }
        if let Some(source) = &self.sources[side]
            && source.regular_file
        {
            let issue = source.preview.as_ref().err().cloned();
            let settings = ReadFormat::new(side, &source.input, issue);
            self.show_dialog(Dialog::Reading(settings), w, cx);
        }
    }

    pub(super) fn retry_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        if let Some(Error::RuleHeaders(changes)) = error.downcast_ref::<Error>() {
            let detail = changes
                .iter()
                .map(|d| format!("{} · {}", d.side.label(), super::rule_flow::changes(d)))
                .collect::<Vec<_>>()
                .join("\n");
            return self.error(
                format!("预览后表头发生变化，请重新载入文件或规则。\n{detail}"),
                cx,
            );
        }
        if let Some(
            decode @ Error::Decoding {
                side: Some(side), ..
            },
        ) = error.downcast_ref::<Error>()
        {
            let index = usize::from(*side == InputSide::Right);
            if let Some(source) = &self.sources[index] {
                self.dialog = Some(Dialog::Reading(ReadFormat::new(
                    index,
                    &source.input,
                    Some(preview_error(decode)),
                )));
                cx.notify();
                return;
            }
        }
        self.error(format!("{error:#}"), cx);
    }

    pub(super) fn show_failed_source(&mut self, cx: &mut Context<Self>) -> bool {
        for (side, source) in self.sources.iter().enumerate() {
            if let Some(source) = source
                && let Err(issue) = &source.preview
            {
                if !source.regular_file {
                    self.error(format!("{} · {}\n{issue}", SIDES[side], source.name()), cx);
                    return true;
                }
                self.dialog = Some(Dialog::Reading(ReadFormat::new(
                    side,
                    &source.input,
                    Some(issue.clone()),
                )));
                cx.notify();
                return true;
            }
        }
        false
    }

    fn apply_read_format(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Reading(settings)) = &self.dialog else {
            return;
        };
        let side = settings.side;
        let Some(source) = &self.sources[side] else {
            return;
        };
        if source.preview.is_ok() && settings.choice == Format::from(&source.input) {
            return self.dismiss(w, cx);
        }
        let input = settings.candidate(&source.input);
        self.dismiss(w, cx);
        self.launch(TaskType::Preview, cx, move |_, _| {
            Ok(Output::Reformatted(side, Box::new(Source::open(input))))
        });
    }

    pub(super) fn reformatted(&mut self, side: usize, source: Source, cx: &mut Context<Self>) {
        let Some(previous) = &self.sources[side] else {
            return;
        };
        if let Err(issue) = &source.preview {
            if !source.regular_file {
                return self.error(format!("{} · {}\n{issue}", SIDES[side], source.name()), cx);
            }
            self.dialog = Some(Dialog::Reading(ReadFormat::new(
                side,
                &source.input,
                Some(issue.clone()),
            )));
            cx.notify();
            return;
        }
        let (Ok(old), Ok(new)) = (&previous.preview, &source.preview) else {
            // Repairing the first failed read can expose a second failed file.
            self.ready(vec![(side, source)], false, cx);
            return;
        };
        let same = old.headers == new.headers;
        let changed =
            old.delimiter != new.delimiter || source.input.encoding != previous.input.encoding;
        self.sources[side] = Some(source);
        if same {
            let rows = self
                .sources
                .iter()
                .flatten()
                .filter_map(|src| src.preview.as_ref().ok()?.rows.len().checked_sub(1))
                .max()
                .unwrap_or_default();
            self.preview_index = self.preview_index.min(rows);
            self.update_checks();
            self.recheck_scope |= changed && self.projection.is_some();
            let note = if self.recheck_scope {
                "表头一致，已保留匹配键和对比范围，请复核样本。"
            } else {
                "已更新读取格式，请核对样本和分隔符。"
            };
            self.notice(i::CIRCLE_CHECK, note, None, cx);
        } else {
            self.reset_preview();
            self.notice(
                i::CIRCLE_ALERT,
                "表头已改变，已清除对比范围和匹配键，请重新选择。",
                None,
                cx,
            );
        }
    }

    pub(super) fn read_key(
        &mut self,
        key: &str,
        cmd: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Dialog::Reading(settings)) = &mut self.dialog else {
            return;
        };
        match key {
            "escape" => self.dismiss(w, cx),
            "enter" if cmd || self.modal_focus.is_focused(w) => self.apply_read_format(w, cx),
            "left" | "right" | "up" | "down" | "home" | "end" => {
                let separator = settings.separator_active;
                let index = settings.selected(separator);
                let last = if separator {
                    SEPARATORS.len() - 1
                } else {
                    Encoding::ALL.len() - 1
                };
                match key {
                    "left" | "right" => settings.separator_active = key == "right",
                    "home" => settings.select(separator, 0),
                    "end" => settings.select(separator, last),
                    "up" => settings.select(separator, index.saturating_sub(1)),
                    _ => settings.select(separator, (index + 1).min(last)),
                }
                self.modal_focus.focus(w, cx);
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn read_options(
        &self,
        state: &ReadFormat,
        separator: bool,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let ui = self.theme;
        let active = state.separator_active == separator;
        let current = state.selected(separator);
        let count = if separator {
            SEPARATORS.len()
        } else {
            Encoding::ALL.len()
        };
        col()
            .flex_1()
            .gap(px(3.))
            .child(
                ui.title(
                    if separator {
                        "分隔符"
                    } else {
                        "字符编码"
                    },
                    13.,
                )
                .mb(px(3.)),
            )
            .children((0..count).map(|index| {
                let selected = index == current;
                let name = if separator {
                    delimiter_name(SEPARATORS[index])
                } else {
                    Encoding::ALL[index].label()
                };
                ui.ghost((
                    if separator {
                        "read-delimiter"
                    } else {
                        "read-encoding"
                    },
                    index,
                ))
                .h(px(33.))
                .justify_between()
                .when(selected, |d| {
                    d.bg(ui.paint(MINT)).text_color(ui.paint(GREEN))
                })
                .when(selected && active && keyboard, |d| {
                    d.shadow(ui.focus_ring(GREEN))
                })
                .child(name)
                .when(selected, |d| {
                    d.child(ui.icon(i::CIRCLE_CHECK, 16.).text_color(ui.paint(GREEN)))
                })
                .on_click(cx.listener(
                    move |app, event: &gpui::ClickEvent, w, cx| {
                        if let Some(Dialog::Reading(state)) = &mut app.dialog {
                            state.select(separator, index);
                            // Keep the tab stop on a keyboard selection. Tab then
                            // continues to the next option without starting over.
                            if !event.is_keyboard() {
                                app.modal_focus.focus(w, cx);
                            }
                            cx.notify();
                        }
                    },
                ))
            }))
    }

    pub(super) fn read_panel(
        &self,
        state: &ReadFormat,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(source) = &self.sources[state.side] else {
            return col();
        };
        let ui = self.theme;
        let keyboard = self.from_keyboard && self.modal_focus.is_focused(window);
        let changed = state.choice != Format::from(&source.input);
        let retry = source.preview.is_err() || changed;
        let hint = if state.issue.is_some() && source.preview.is_ok() {
            "已保留原预览和匹配设置，表头变化后需重选。"
        } else if changed && source.preview.is_ok() {
            "表头改变时将清除原有匹配键和对比范围。"
        } else if source.preview.is_err()
            && self.sources[1 - state.side]
                .as_ref()
                .is_some_and(|s| s.preview.is_err())
        {
            "两侧均需检查，修复此侧后将显示另一侧。"
        } else {
            "左右键 切换选项组，上下键 选择。"
        };
        col()
            .flex_none()
            .gap(px(11.))
            .child(
                row()
                    .gap(px(9.))
                    .child(ui.tag(SIDES[state.side], state.side))
                    .child(
                        source
                            .title(ui)
                            .id("read-name")
                            .tooltip(ui.tip(source.description())),
                    ),
            )
            .when_some(state.issue.as_ref(), |d, issue| {
                d.child(
                    ui.text(format!("上次读取 · {}", compact(issue, 130)), 13., AMBER)
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(ui.paint(SAND)),
                )
            })
            .child(
                row()
                    .items_start()
                    .gap(px(18.))
                    .child(self.read_options(state, false, keyboard, cx))
                    .child(self.read_options(state, true, keyboard, cx)),
            )
            .child(ui.text(state.help(), 13., MUTED))
            .child(
                row()
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .pt(px(12.))
                    .gap(px(9.))
                    .child(ui.text(hint, 12., MUTED).flex_1())
                    .child(
                        ui.button("read-cancel")
                            .child("取消")
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss(w, cx))),
                    )
                    .child(
                        ui.primary("read-apply", true)
                            .child(if retry {
                                "重新预览"
                            } else if state.issue.is_some() {
                                "返回检查"
                            } else {
                                "完成"
                            })
                            .tooltip(ui.tip(if retry {
                                "应用读取格式并重新预览    Ctrl / Cmd + Enter"
                            } else {
                                "返回样本预览    Ctrl / Cmd + Enter"
                            }))
                            .on_click(cx.listener(|app, _, w, cx| app.apply_read_format(w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_choices_are_independent_and_leave_the_current_input_untouched() {
        let original = Input::new("orders.csv");
        let mut state = ReadFormat::new(1, &original, None);
        for (i, encoding) in Encoding::ALL.into_iter().enumerate() {
            state.select(false, i);
            for (j, separator) in SEPARATORS.into_iter().enumerate() {
                state.select(true, j);
                let candidate = state.candidate(&original);
                assert_eq!((state.selected(false), state.selected(true)), (i, j));
                assert_eq!(candidate.encoding, encoding);
                assert_eq!(candidate.delimiter, separator);
                assert_eq!(candidate.path, original.path);
                assert_eq!(original.encoding, Encoding::Utf8);
                assert_eq!(original.delimiter, None);
            }
        }
    }

    #[test]
    fn failed_preview_can_be_reopened_in_place_without_leaking_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("订单.csv");
        let body = "编号\t金额\r\nSO-1\t124.50\r\n";
        let bytes: Vec<u8> = "\u{feff}"
            .encode_utf16()
            .chain(body.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect();
        std::fs::write(&file, bytes).unwrap();
        let failed = Source::open(Input::new(&file));
        let issue = failed.preview.as_ref().unwrap_err();
        assert!(issue.contains("UTF-16BE"));
        assert!(issue.contains("#1") && issue.contains("第 1 字节"));
        assert!(!failed.description().contains(dir.path().to_str().unwrap()));
        let mut settings = ReadFormat::new(0, &failed.input, Some(issue.clone()));
        settings.select(false, 4);
        let repaired = Source::open(settings.candidate(&failed.input));
        assert_eq!(repaired.sample_value("金额", 0), Some("124.50"));
        assert_eq!(repaired.preview.unwrap().delimiter, b'\t');
        assert!(failed.preview.is_err());
    }

    #[test]
    fn decoding_issue_reports_physical_bytes_and_logical_records_without_a_file_name() {
        let issue = preview_error(&Error::Decoding {
            side: Some(InputSide::Right),
            encoding: Encoding::Big5,
            record: 63_021,
            byte: 2_500_001,
            name: "sensitive.csv".to_owned(),
            message: "无法解码".to_owned(),
        });
        assert_eq!(
            issue,
            "Big5  ·  来源记录 #63,021，原文件第 2,500,001 字节。无法解码"
        );
    }
}
