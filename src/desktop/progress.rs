//! Render measured progress for the current phase. Reading is measured in
//! source bytes, merging can visit a record more than once, and output counts
//! don't include the final flush and publication of the file.
use super::{
    Desk, icons as i,
    style::*,
    work::{Job, TaskType},
};
use gpui::{Context, Div, FontWeight, div, prelude::*, px, relative};
use reconcile::{Phase, Progress, StorageUsage};

impl Job {
    pub(super) fn title(&self) -> &'static str {
        match self.mode {
            TaskType::SaveRule => "保存规则",
            TaskType::Export { html: true, .. } => "导出 HTML 报告",
            TaskType::Export { .. } => "导出 CSV 表格",
            _ => "对账进度",
        }
    }
}

// Never round a nearly-complete phase up to 100%. A finished counter can
// still be followed by sorting, syncing, publication, or an I/O error.
fn percent(done: u64, total: u64) -> Option<u8> {
    (done < total).then(|| (u128::from(done) * 100 / u128::from(total)) as u8)
}

// Only the last pass through the sorted runs corresponds to source records.
fn final_pass(done: u64, total: u64, records: u64) -> Option<u64> {
    done.checked_sub(total.checked_sub(records)?)
        .filter(|&n| n <= records)
}

fn clock(seconds: u64) -> String {
    let (minutes, seconds) = (seconds / 60, seconds % 60);
    if minutes < 60 {
        format!("{minutes:02}:{seconds:02}")
    } else {
        format!("{}:{:02}:{seconds:02}", minutes / 60, minutes % 60)
    }
}

fn detail(job: &Job, state: Option<Progress>) -> (&'static str, String) {
    if job.stopping() {
        return ("正在取消", "正在结束当前操作并清理临时文件。".into());
    }
    let Some(p) = state else {
        return match job.mode {
            TaskType::SaveRule => ("正在保存规则", "正在写入读取格式、表头和匹配设置。".into()),
            TaskType::Export { .. } => ("正在准备导出", "正在检查输出位置与导出范围。".into()),
            _ => ("正在准备对账", "正在核对表头并准备临时目录。".into()),
        };
    };
    match p.phase {
        Phase::ReadLeft | Phase::ReadRight => {
            let heading = if p.phase == Phase::ReadLeft {
                "正在整理原表"
            } else {
                "正在整理新表"
            };
            let info = if p.done >= p.total {
                "已读取本表，正在完成排序。".into()
            } else {
                format!("已读取 {} / {}", bytes(p.done), bytes(p.total))
            };
            (heading, info)
        }
        Phase::Merge => {
            let records = p.left_rows.saturating_add(p.right_rows);
            if p.done >= p.total {
                ("核对收尾", "正在准备差异列表。".into())
            } else if let Some(done) = final_pass(p.done, p.total, records) {
                (
                    "正在核对记录",
                    format!("已核对 {} / {} 条来源记录", number(done), number(records)),
                )
            } else {
                ("正在合并排序分段", "本阶段进度包含多轮归并。".into())
            }
        }
        Phase::Export if p.done >= p.total => ("正在完成导出", "正在保存文件，请稍候。".into()),
        Phase::Export => (
            "正在导出差异",
            format!("已处理 {} / {} 条差异", number(p.done), number(p.total)),
        ),
    }
}

fn steps(ui: Theme, stage: Phase) -> Div {
    let current = match stage {
        Phase::ReadLeft => 0,
        Phase::ReadRight => 1,
        Phase::Merge => 2,
        Phase::Export => unreachable!("export has no comparison stages"),
    };
    row().gap(px(11.)).children(
        ["整理原表", "整理新表", "核对记录"]
            .into_iter()
            .enumerate()
            .map(|(ix, label)| {
                let active = ix == current;
                let done = ix < current;
                let color = if done || active { GREEN } else { MUTED };
                row()
                    .gap(px(7.))
                    .when(ix < 2, |s| s.flex_1())
                    .child(
                        row()
                            .size(px(22.))
                            .rounded_full()
                            .justify_center()
                            .border_1()
                            .border_color(ui.paint(if active || done { GREEN } else { CONTROL }))
                            .when(active, |s| s.shadow(ui.focus_ring(GREEN)))
                            .when(done, |s| {
                                s.child(ui.icon(i::CHECK, 14.).text_color(ui.paint(GREEN)))
                            })
                            .when(!done, |s| {
                                s.child(
                                    ui.text((ix + 1).to_string(), 12., color)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                            }),
                    )
                    .child(
                        ui.text(label, 13., color)
                            .flex_none()
                            .when(active, |s| s.font_weight(FontWeight::SEMIBOLD)),
                    )
                    .when(ix < 2, |s| {
                        s.child(div().ml(px(4.)).flex_1().h(px(1.)).bg(ui.paint(if done {
                            GREEN
                        } else {
                            LINE
                        })))
                    })
            }),
    )
}

fn storage_row(ui: Theme, usage: StorageUsage) -> impl IntoElement {
    let counters = [
        ("临时文件", bytes(usage.temporary_bytes)),
        ("峰值", bytes(usage.peak_bytes)),
        (
            "工作盘可用",
            usage.available_bytes.map_or_else(|| "未知".into(), bytes),
        ),
    ];
    row()
        .id("storage-usage")
        .h(px(24.))
        .gap(px(8.))
        .child(ui.icon(i::HARD_DRIVE, 16.).text_color(ui.paint(MUTED)))
        .children(counters.into_iter().map(|(label, value)| {
            row()
                .flex_1()
                .gap(px(6.))
                .child(ui.text(label, 13., MUTED).flex_none())
                .child(ui.text(value, 13., TEXT).truncate())
        }))
        .tooltip(ui.tip(
            "临时文件按本次对账的文件长度统计。实际占用受文件系统影响，可用空间取工作盘近期读数。",
        ))
}

impl Desk {
    pub(super) fn progress_view(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let state = job.latest();
        let comparing = job.mode == TaskType::Compare;
        let stopped = job.stopping();
        let (heading, info) = detail(job, state);
        let value = state
            .filter(|_| !stopped)
            .and_then(|p| percent(p.done, p.total));
        let stage = state.map_or(Phase::ReadLeft, |p| p.phase);
        let card = col()
            .w_full()
            .max_w(px(574.))
            .rounded(px(18.))
            .bg(ui.paint(PAPER))
            .border_1()
            .border_color(ui.paint(LINE))
            .p(px(28.))
            .gap(px(19.))
            .when(comparing, |c| c.child(steps(ui, stage)))
            .child(
                col()
                    .gap(px(10.))
                    .child(
                        row()
                            .justify_between()
                            .child(ui.title(heading, 21.))
                            .when_some(value, |r, pct| {
                                r.child(
                                    row()
                                        .gap(px(7.))
                                        .when(comparing, |r| r.child(ui.text("本阶段", 13., MUTED)))
                                        .child(
                                            ui.text(format!("{pct}%"), 20., GREEN)
                                                .font_weight(FontWeight::SEMIBOLD),
                                        ),
                                )
                            }),
                    )
                    // Keep the controls stationary when the counter reaches
                    // its limit and the worker still has files to flush.
                    .child(div().h(px(7.)).rounded_full().overflow_hidden().when_some(
                        value,
                        |bar, pct| {
                            bar.bg(ui.paint(HEADER)).child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(ui.paint(GREEN))
                                    .w(relative(f32::from(pct) / 100.)),
                            )
                        },
                    ))
                    .child(
                        ui.text(info.clone(), if info.len() > 68 { 12. } else { 14. }, TEXT)
                            .line_height(px(21.))
                            .truncate()
                            .id("progress-detail")
                            .tooltip(ui.tip(info)),
                    ),
            )
            .when(comparing, |c| {
                c.child(
                    col()
                        .gap(px(9.))
                        .children(self.sources.iter().enumerate().map(|(side, src)| {
                            let records = state.and_then(|p| match side {
                                0 => Some(p.left_rows),
                                _ if stage != Phase::ReadLeft => Some(p.right_rows),
                                _ => None,
                            });
                            row()
                                .gap(px(10.))
                                .child(ui.tag(if side == 0 { "A  原表" } else { "B  新表" }, side))
                                .child(
                                    row()
                                        .id(("progress-source", side))
                                        .flex_1()
                                        .overflow_hidden()
                                        .when_some(src.as_ref(), |r, source| {
                                            r.child(source.title(ui))
                                                .tooltip(ui.tip(visible(&source.name(), 255)))
                                        }),
                                )
                                .child(
                                    ui.text(
                                        records.map_or_else(
                                            || "等待读取".into(),
                                            |n| format!("{} 条", number(n)),
                                        ),
                                        14.,
                                        if records.is_some() { INK } else { MUTED },
                                    )
                                    .flex_none(),
                                )
                        })),
                )
            })
            .when_some(job.storage.as_ref(), |card, storage| {
                card.child(storage_row(ui, storage.snapshot()))
            })
            .child(
                row()
                    .justify_between()
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .pt(px(16.))
                    .min_h(px(51.))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(ui.icon(i::CLOCK3, 16.).text_color(ui.paint(MUTED)))
                            .child(ui.text(
                                format!("已用时  {}", clock(job.elapsed().as_secs())),
                                14.,
                                MUTED,
                            )),
                    )
                    .when(!stopped, |r| {
                        r.child(
                            ui.button("cancel-progress")
                                .child(match job.mode {
                                    TaskType::SaveRule => "取消保存",
                                    TaskType::Export { .. } => "取消导出",
                                    _ => "取消对账",
                                })
                                .child(ui.keycap("Esc"))
                                .on_click(cx.listener(|app, _, _, cx| app.cancel(cx))),
                        )
                    }),
            );
        col()
            .flex_1()
            .w_full()
            .items_center()
            .justify_center()
            .p(px(20.))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_current_phase_without_rounding_up_to_completion() {
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(0, 100), Some(0));
        assert_eq!(percent(1, 3), Some(33));
        assert_eq!(percent(999, 1000), Some(99));
        assert_eq!(percent(u64::MAX - 1, u64::MAX), Some(99));
        assert_eq!(percent(4, 4), None);
        assert_eq!(percent(5, 4), None);
    }

    #[test]
    fn elapsed_time_does_not_roll_over_after_an_hour_or_day() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(3599), "59:59");
        assert_eq!(clock(86_401), "24:00:01");
        assert_eq!(clock(1_000_000), "277:46:40");
    }

    #[test]
    fn intermediate_merge_work_never_counts_as_distinct_records() {
        assert_eq!(final_pass(23, 43, 19), None);
        assert_eq!(final_pass(24, 43, 19), Some(0));
        assert_eq!(final_pass(42, 43, 19), Some(18));
        assert_eq!(final_pass(43, 43, 19), Some(19));
        assert_eq!(final_pass(44, 43, 19), None);
        assert_eq!(final_pass(4, 19, 19), Some(4));
        assert_eq!(final_pass(4, 17, 19), None);
    }
}
