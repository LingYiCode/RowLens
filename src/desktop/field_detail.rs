//! Compare a single pair on demand. The dialog keeps bounded excerpts while
//! copy always retrieves the original, unmodified field from the current row.
use super::{Desk, dialogs::Dialog, icons as i, style::*};
use gpui::{
    ClipboardItem, Context, Div, FocusHandle, FontWeight, SharedString, Window, prelude::*, px,
};

pub(super) struct FieldDetail {
    pub previous: FocusHandle,
    pub scroll: gpui::ScrollHandle,
    index: usize,
    preview: [Preview; 2],
    different: Option<FirstDifference>,
}

struct Preview {
    text: SharedString,
    truncated: bool,
    present: bool,
}

impl Preview {
    fn new(value: Option<&str>, has_row: bool) -> Self {
        let (raw, truncated) = match value {
            None if !has_row => ("无对应记录", false),
            None => ("缺少字段", false),
            Some("") => ("空值", false),
            Some(s) => match s.char_indices().nth(4_000) {
                Some((end, _)) => (&s[..end], true),
                None => (s, false),
            },
        };
        Self {
            text: raw.to_owned().into(),
            truncated,
            present: value.is_some(),
        }
    }
}

struct FirstDifference {
    position: usize,
    prefix: String,
    sides: [Excerpt; 2],
}

struct Excerpt {
    marker: String,
    code: String,
    suffix: String,
}

fn direction_control(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn marker(c: char) -> String {
    match c {
        ' ' => "空格",
        '\t' => "制表 TAB",
        '\n' => "换行 LF",
        '\r' => "回车 CR",
        '\u{a0}' => "不换行空格",
        '\u{ad}' => "软连字符",
        '\u{3000}' => "全角空格",
        '\u{200b}' => "零宽空格",
        '\u{200c}' => "零宽非连接符",
        '\u{200d}' => "零宽连接符",
        '\u{2060}' => "单词连接符",
        '\u{feff}' => "BOM",
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' => "变体选择符",
        '\u{0300}'..='\u{036f}' => "组合符",
        _ if direction_control(c) => "方向控制符",
        _ if c.is_control() => "控制符",
        _ if c.is_whitespace() => "空白符",
        _ => return c.to_string(),
    }
    .into()
}

fn context(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || direction_control(c) || matches!(c, '\u{2028}' | '\u{2029}') {
                '·'
            } else {
                c
            }
        })
        .collect()
}

fn excerpt(value: &str, offset: usize) -> Excerpt {
    let mut chars = value[offset..].chars();
    let Some(c) = chars.next() else {
        return Excerpt {
            marker: if offset == 0 {
                "空值"
            } else {
                "字段结束"
            }
            .into(),
            code: String::new(),
            suffix: String::new(),
        };
    };
    let tail = chars.as_str();
    let suffix = match tail.char_indices().nth(8) {
        Some((end, _)) => format!("{}…", context(&tail[..end])),
        None => context(tail),
    };
    Excerpt {
        marker: marker(c),
        code: format!("U+{:04X}", c as u32),
        suffix,
    }
}

fn first_difference([a, b]: [Option<&str>; 2]) -> Option<FirstDifference> {
    let (a, b) = (a?, b?);
    let limit = a.len().min(b.len());
    // Skip matching blocks with byte comparisons. Back up if the first
    // mismatched byte is inside a multi-byte scalar such as an emoji.
    let mut byte = 0;
    while byte + 256 <= limit && a.as_bytes()[byte..byte + 256] == b.as_bytes()[byte..byte + 256] {
        byte += 256;
    }
    while byte < limit && a.as_bytes()[byte] == b.as_bytes()[byte] {
        byte += 1;
    }
    if byte == a.len() && byte == b.len() {
        return None;
    }
    let offset = a.floor_char_boundary(byte);
    let common = &a[..offset];
    let prefix = match common.char_indices().rev().nth(6) {
        Some((start, c)) => format!("…{}", context(&common[start + c.len_utf8()..])),
        None => context(common),
    };
    Some(FirstDifference {
        position: common.chars().count() + 1,
        prefix,
        sides: [excerpt(a, offset), excerpt(b, offset)],
    })
}

impl FirstDifference {
    fn render(&self, ui: Theme) -> Div {
        col()
            .gap(px(5.))
            .rounded(px(9.))
            .bg(ui.paint(CANVAS))
            .px(px(12.))
            .py(px(9.))
            .child(
                row()
                    .justify_between()
                    .child(ui.title("首处不同", 14.))
                    .child(
                        ui.text(
                            format!("第 {} 位", number(self.position as u64)),
                            13.,
                            MUTED,
                        )
                        .id("difference-position")
                        .tooltip(ui.tip("从 1 开始，按 Unicode 码点计数")),
                    ),
            )
            .children(self.sides.iter().enumerate().map(|(side, excerpt)| {
                let (label, fg, bg) = if side == 0 {
                    ("原表", PURPLE, LILAC)
                } else {
                    ("新表", GREEN, MINT)
                };
                row()
                    .gap(px(8.))
                    .child(ui.text(label, 13., fg).flex_none())
                    .child(
                        row()
                            .flex_1()
                            .gap(px(3.))
                            .overflow_hidden()
                            .child(ui.text(self.prefix.clone(), 14., TEXT).flex_none())
                            .child(
                                ui.text(excerpt.marker.clone(), 14., fg)
                                    // Keep the source glyph's regular face. Some emoji
                                    // fonts only provide color for the regular weight.
                                    .when(excerpt.marker.chars().nth(1).is_some(), |label| {
                                        label.font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .flex_none()
                                    .bg(ui.paint(bg))
                                    .rounded(px(5.))
                                    .px(px(6.))
                                    .py(px(2.)),
                            )
                            .child(ui.text(excerpt.suffix.clone(), 14., TEXT).truncate()),
                    )
                    .child(ui.text(excerpt.code.clone(), 12., MUTED).flex_none())
            }))
    }
}

impl Desk {
    pub(super) fn open_field(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() || self.native_dialog {
            return;
        }
        let Some(r) = &self.review else { return };
        let Some(row) = r.current() else { return };
        let fields = r.field_values(index);
        let detail = FieldDetail {
            index,
            scroll: gpui::ScrollHandle::new(),
            previous: w.focused(cx).unwrap_or_else(|| self.focus.clone()),
            different: first_difference(fields),
            preview: [
                Preview::new(fields[0], row.left.is_some()),
                Preview::new(fields[1], row.right.is_some()),
            ],
        };
        if index == super::guide::PRICE
            && self.guide.step == super::guide::Step::Price
            && r.position() == 0
        {
            self.guide.step = super::guide::Step::Complete;
        }
        self.show_dialog(Dialog::Field(Box::new(detail)), w, cx);
    }

    pub(super) fn field_dialog(&self, detail: &FieldDetail, cx: &mut Context<Self>) -> Div {
        let Some(r) = &self.review else { return col() };
        let ui = self.theme;
        let index = detail.index;
        col()
            .flex_none()
            .gap(px(11.))
            .when(self.guide.step == super::guide::Step::Complete, |body| {
                body.child(
                    row()
                        .gap(px(8.))
                        .justify_between()
                        .child(ui.text(
                            {
                                let [old, new] = r.field_values(index);
                                format!(
                                    "单价从 {} 变为 {}",
                                    compact(old.unwrap_or_default(), 12),
                                    compact(new.unwrap_or_default(), 12)
                                )
                            },
                            14.,
                            GREEN,
                        ))
                        .child(
                            ui.primary("finish-guide", true)
                                .child(if self.guide.is_practice() {
                                    "返回工作区"
                                } else {
                                    "完成引导"
                                })
                                .on_click(cx.listener(|v, _, w, cx| v.dismiss(w, cx))),
                        ),
                )
            })
            .when(r.renamed(index).is_none(), |d| {
                d.child(ui.title(r.field_name(index), 15.).truncate())
            })
            .when_some(r.renamed(index), |d, pair| {
                d.children(
                    [&pair.left, &pair.right]
                        .into_iter()
                        .enumerate()
                        .map(|(side, name)| {
                            row()
                                .gap(px(8.))
                                .flex_none()
                                .child(ui.tag(if side == 0 { "A 原表" } else { "B 新表" }, side))
                                .child(ui.text(compact(name, 360), 14., INK).flex_1())
                                .child(
                                    ui.symbol(("copy-column-name", side), i::COPY, "复制完整列名")
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if let Some(pair) =
                                                app.review.as_ref().and_then(|r| r.renamed(index))
                                            {
                                                let name = if side == 0 {
                                                    &pair.left
                                                } else {
                                                    &pair.right
                                                };
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    name.clone(),
                                                ));
                                                app.notice(
                                                    i::CIRCLE_CHECK,
                                                    "已复制完整列名",
                                                    None,
                                                    cx,
                                                );
                                            }
                                        })),
                                )
                        }),
                )
            })
            .when_some(detail.different.as_ref(), |panel, change| {
                panel.child(change.render(ui))
            })
            .children(detail.preview.iter().enumerate().map(|(side, preview)| {
                col()
                    .gap(px(5.))
                    .child(
                        row()
                            .gap(px(9.))
                            .child(ui.tag(
                                if side == 0 {
                                    "A   原表"
                                } else {
                                    "B   新表"
                                },
                                side,
                            ))
                            .when(preview.truncated, |bar| {
                                bar.child(ui.text("仅预览前 4,000 位", 12., MUTED))
                            })
                            .child(gpui::div().flex_1())
                            .when(preview.present, |bar| {
                                bar.child(
                                    ui.ghost(("copy-value", side))
                                        .child(ui.icon(i::COPY, 14.))
                                        .child("复制原值")
                                        .on_click(cx.listener(move |app, _, w, cx| {
                                            if let Some(raw) = app
                                                .review
                                                .as_ref()
                                                .and_then(|r| r.field_values(index)[side])
                                            {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    raw.to_string(),
                                                ));
                                                app.dismiss(w, cx);
                                                app.notice(i::CIRCLE_CHECK, "已复制原值", None, cx);
                                            }
                                        })),
                                )
                            }),
                    )
                    .child(
                        col()
                            .rounded(px(8.))
                            .bg(ui.paint(CANVAS))
                            .px(px(12.))
                            .py(px(10.))
                            .child(
                                col()
                                    .id(("cell-content", side))
                                    .max_h(px(if self.compact { 80. } else { 100. }))
                                    .overflow_y_scroll()
                                    .child(
                                        ui.text(preview.text.clone(), 14., TEXT)
                                            .line_height(px(20.)),
                                    ),
                            ),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_same_unicode_positions_and_labels_as_the_report() {
        #[derive(serde::Deserialize)]
        struct Case {
            a: Option<String>,
            b: Option<String>,
            at: Option<usize>,
            markers: Option<[String; 2]>,
            codes: Option<[String; 2]>,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../tests/fixtures/field_differences.json"))
                .unwrap();
        for case in cases {
            let diff = first_difference([case.a.as_deref(), case.b.as_deref()]);
            assert_eq!(diff.as_ref().map(|d| d.position), case.at);
            if let Some(diff) = diff {
                assert_eq!(
                    diff.sides.each_ref().map(|s| s.marker.clone()),
                    case.markers.unwrap()
                );
                assert_eq!(diff.sides.map(|s| s.code), case.codes.unwrap());
            }
        }
    }

    #[test]
    fn bounds_the_preview_and_keeps_an_emoji_crossing_a_block_boundary() {
        let prefix = "📦".repeat(1_048_510) + "文字";
        let a = prefix.clone() + "😀";
        let b = prefix + "😃";
        let difference = first_difference([Some(&a), Some(&b)]).unwrap();
        assert_eq!(difference.position, 1_048_513);
        assert_eq!(difference.prefix, "…📦📦📦📦文字");
        assert_eq!(difference.sides[0].marker, "😀");
        let preview = Preview::new(Some(&a), true);
        assert!(preview.truncated);
        assert_eq!(preview.text.chars().count(), 4_000);
        assert_eq!(Preview::new(None, true).text.as_ref(), "缺少字段");
        assert_eq!(Preview::new(None, false).text.as_ref(), "无对应记录");
    }
}
