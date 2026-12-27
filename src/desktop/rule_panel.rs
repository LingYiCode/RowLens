//! A and B remain explicit even when a rule is opened before either table.
use super::{
    Desk, icons as i,
    rule_flow::{RuleDraft, SIDES, filename},
    setup::delimiter_name,
    style::*,
};
use gpui::{Context, Div, ExternalPaths, Stateful, prelude::*, px};
use reconcile::{InputSide, RuleSet};

fn summary(ui: Theme, rule: &RuleSet, details: Stateful<Div>) -> Div {
    let columns = rule.columns();
    let count = rule.headers(InputSide::Left).len() - columns.ignored_left.len();
    let mut keys = rule
        .keys()
        .iter()
        .take(3)
        .map(|s| visible(s, 18))
        .collect::<Vec<_>>()
        .join("  +  ");
    if rule.keys().len() > 3 {
        keys.push_str(" …");
    }
    col()
        .gap(px(5.))
        .child(
            row()
                .gap(px(8.))
                .child(ui.icon(i::KEY_ROUND, 15.).text_color(ui.paint(GREEN)))
                .child(
                    ui.text(
                        format!("匹配顺序  ·  {} 列", number(rule.keys().len() as u64)),
                        13.,
                        MUTED,
                    )
                    .flex_none(),
                )
                .child(ui.title(keys, 14.).truncate().flex_1())
                .child(details),
        )
        .child(ui.text(
            format!(
                "保留 {} 对   ·   指定配对 {} 对   ·   排除 A {} 列、B {} 列",
                number(count as u64),
                number(columns.mappings.len() as u64),
                number(columns.ignored_left.len() as u64),
                number(columns.ignored_right.len() as u64)
            ),
            13.,
            TEXT,
        ))
}

fn rule_format(rule: &RuleSet, side: InputSide) -> String {
    format!(
        "{}  ·  {}  ·  {} 列",
        rule.encoding(side).label(),
        delimiter_name(rule.delimiter(side)),
        number(rule.headers(side).len() as u64)
    )
}

impl Desk {
    fn rule_details(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = self.theme;
        ui.ghost("rule-details")
            .track_focus(&self.rule_scope_focus)
            .text_color(ui.paint(GREEN))
            .child("查看明细")
            .child(ui.icon(i::CHEVRON_RIGHT, 14.))
            .tooltip(ui.tip("查看完整键序、配对和排除项    Ctrl / Cmd + Shift + M"))
            .on_click(cx.listener(|app, _, w, cx| app.view_rule_scope(w, cx)))
    }

    pub(super) fn rule_actions(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let cmd = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        row()
            .gap(px(4.))
            .child(
                ui.ghost("load-rule")
                    .child(ui.icon(i::FOLDER_OPEN, 16.))
                    .child("载入规则")
                    .tooltip(ui.tip(format!("载入本地对账规则    {cmd} + Shift + L")))
                    .on_click(cx.listener(|app, _, w, cx| app.choose_rule(w, cx))),
            )
            .when(self.ready_to_compare(), |r| {
                r.child(
                    ui.ghost("save-rule")
                        .child(ui.icon(i::FILE_CHECK2, 16.))
                        .child("保存规则")
                        .tooltip(ui.tip(format!("另存为本地对账规则    {cmd} + Shift + S")))
                        .on_click(cx.listener(|app, _, w, cx| app.offer_save_rule(w, cx))),
                )
            })
            .child(ui.rule().mx(px(5.)))
    }

    fn cancel_rule(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.theme
            .button("rule-cancel")
            .child("取消")
            .on_click(cx.listener(|app, _, w, cx| app.dismiss(w, cx)))
    }

    pub(super) fn save_rule_panel(&self, rule: &RuleSet, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        col().gap(px(14.))
            .child(summary(ui,rule,self.rule_details(cx)))
            .children(SIDES.into_iter().enumerate().map(|(index,side)|row().gap(px(12.))
                .child(ui.tag(if index==0{"A   原表"}else{"B   新表"},index))
                .child(ui.text(rule_format(rule,side),14.,TEXT))))
            .child(ui.text("仅保存两侧读取格式、列名、匹配顺序、配对和排除项。文件路径和样本值不会写入规则。列名可能含有敏感信息，分享前请检查。",13.,MUTED))
            .child(row().justify_end().gap(px(9.))
                .child(self.cancel_rule(cx))
                .child(ui.primary("rule-save-as",true).child("另存为…")
                    .on_click(cx.listener(|app,_,w,cx|app.save_rule(w,cx)))))
    }

    fn rule_source(&self, draft: &RuleDraft, side: usize, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let slot = SIDES[side];
        let issue = draft.issues[side].as_ref();
        let file = draft.paths[side].as_deref().map(filename);
        let format = rule_format(&draft.rule, slot);
        let label = if side == 0 {
            "A   原表"
        } else {
            "B   新表"
        };
        let info = if let Some(pair) = &draft.checked {
            let src = &pair.sources[side];
            let key = draft.first_key(side);
            let sample = src.sample_value(key, 0).map_or_else(
                || "无数据行".to_owned(),
                |v| {
                    if v.is_empty() {
                        "空值".to_owned()
                    } else {
                        visible(v, 32)
                    }
                },
            );
            let actual = src.preview.as_ref().ok().map(|p| p.delimiter);
            format!(
                "{}  ·  {}  ·  首条「{}」{}",
                src.input.encoding.label(),
                delimiter_name(actual),
                visible(key, 15),
                sample
            )
        } else {
            format!("规则要求  ·  {format}")
        };
        let title = file.as_deref().unwrap_or("选择文件，或拖入表格");
        let hint = format!(
            "{title}\n{format}\n{}",
            issue.map_or_else(|| info.clone(), |s| visible(s, 180))
        );
        col()
            .flex_none()
            .gap(px(4.))
            .child(
                ui.clickable(("rule-input", side))
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(ui.paint(if issue.is_some() { AMBER } else { LINE }))
                    .bg(ui.paint(PAPER))
                    .hover(move |s| s.border_color(ui.paint(CONTROL)).bg(ui.paint(CANVAS)))
                    .drag_over::<ExternalPaths>(move |s, _, _, _| {
                        s.border_color(ui.paint(GREEN)).bg(ui.paint(MINT))
                    })
                    .tooltip(ui.tip(hint))
                    .child(ui.tag(label, side))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(2.))
                            .child(ui.title(title.to_owned(), 14.).truncate())
                            .child(ui.text(info, 12., MUTED).truncate()),
                    )
                    .child(
                        ui.text(if file.is_some() { "更换" } else { "选择" }, 13., GREEN)
                            .flex_none(),
                    )
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.choose_sources(Some(side), w, cx)),
                    )
                    .on_drop(cx.listener(move |app, paths: &ExternalPaths, _, cx| {
                        cx.stop_propagation();
                        app.change_rule_sources(side, paths.paths().to_vec(), cx);
                    })),
            )
            .when_some(issue, |c, err| {
                c.child(
                    ui.text(visible(err, 80), 12., AMBER)
                        .truncate()
                        .id(("rule-issue", side))
                        .tooltip(ui.tip(visible(err, 180))),
                )
            })
    }

    pub(super) fn rule_panel(&self, draft: &RuleDraft, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let ready = draft.checked.is_some();
        let missing = draft.paths.iter().filter(|s| s.is_none()).count();
        let same_source = ready && draft.paths[0] == draft.paths[1];
        let (hint, action) = if same_source {
            ("当前两侧是同一个文件，请核对。", "应用规则")
        } else if ready && draft.same_headers {
            ("两侧列名相同，请核对 A / B 方向。", "应用规则")
        } else if ready {
            ("两侧表头匹配，应用后请核对样本。", "应用规则")
        } else if missing == 2 {
            ("选择两份表格，按规则试读。", "选择两份")
        } else if missing == 1 {
            (
                "还需另一份表格。",
                if draft.paths[0].is_none() {
                    "选择原表"
                } else {
                    "选择新表"
                },
            )
        } else {
            ("请检查文件与列名，原有设置未改动。", "重新选择")
        };
        col()
            .flex_none()
            .gap(px(12.))
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        ui.text(draft.name.clone(), 13., MUTED)
                            .truncate()
                            .flex_1()
                            .id("rule-name")
                            .tooltip(ui.tip(draft.name.clone())),
                    )
                    .when(missing == 0, |r| {
                        r.child(
                            ui.ghost("rule-swap")
                                .child(ui.icon(i::ARROW_RIGHT_LEFT, 15.))
                                .child("交换文件")
                                .on_click(cx.listener(|app, _, _, cx| app.swap_rule_sources(cx))),
                        )
                    }),
            )
            .child(summary(ui, &draft.rule, self.rule_details(cx)))
            .child(self.rule_source(draft, 0, cx))
            .child(self.rule_source(draft, 1, cx))
            .child(
                row()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .pt(px(12.))
                    .child(
                        ui.text(
                            draft.warning.unwrap_or(hint),
                            12.,
                            if draft.warning.is_some() || same_source || ready && draft.same_headers
                            {
                                AMBER
                            } else if ready {
                                GREEN
                            } else {
                                MUTED
                            },
                        )
                        .flex_1(),
                    )
                    .child(self.cancel_rule(cx))
                    .child(
                        ui.primary("rule-apply", true)
                            .child(action)
                            .on_click(cx.listener(|app, _, w, cx| app.confirm_rule(w, cx))),
                    ),
            )
    }
}
