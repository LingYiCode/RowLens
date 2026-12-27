use super::{
    Desk,
    column_model::{Category, Field, Link},
    column_scope::ScopeEditor,
    icons as i,
    scroll::Scrollbar,
    setup::header_label,
    style::*,
};
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px, uniform_list};

impl Desk {
    pub(super) fn scope_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = self.theme;
        let recheck = self.recheck_scope && self.review.is_none();
        let alert = self.header_error.is_some() || recheck;
        let scoped = self.projection.as_ref();
        let tone = if alert { AMBER } else { GREEN };
        let summary = scoped
            .map(|p| {
                format!(
                    "保留 {} 对 · 排除原表 {} 列 / 新表 {} 列",
                    p.names.len(),
                    p.rules.ignored_left.len(),
                    p.rules.ignored_right.len()
                )
            })
            .unwrap_or_else(|| "按列名配对或排除".into());
        ui.ghost("scope")
            .bg(ui.paint(if alert { SAND } else { MINT }))
            .text_color(ui.paint(tone))
            .child(ui.icon(i::TABLE2, 15.).text_color(ui.paint(tone)))
            .child(if recheck {
                "复核范围"
            } else {
                "对比范围"
            })
            .when_some(scoped, |b, p| {
                b.child(format!("{} 对", number(p.names.len() as u64)))
            })
            .tooltip(ui.tip(format!("{summary}   Ctrl / Cmd + Shift + M")))
            .on_click(cx.listener(|view, _, w, cx| view.open_scope(w, cx)))
    }

    pub(super) fn scope_label(&self, index: usize, h: &str, tone: Tone) -> Div {
        let ui = self.theme;
        let Some(alias) = self.projection.as_ref().and_then(|p| p.aliases.get(&index)) else {
            return header_label(ui, h, tone);
        };
        row()
            .flex_1()
            .gap(px(4.))
            .child(header_label(ui, h, tone))
            .child(ui.icon(i::ARROW_RIGHT, 13.).text_color(ui.paint(MUTED)))
            .child(header_label(ui, alias, GREEN))
    }

    pub(super) fn scope_view(&self, e: &ScopeEditor, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let searching = !self.column_query.value.trim().is_empty();
        let draft = &e.draft;
        let editing = !self.scope_readonly();
        let [a, b] = draft.pending;
        let [x, y] = draft.excluded;
        let origin = e.origin();
        let valid = draft.valid();
        let dense = self.compact;
        let heading = if self.rule_parent.is_some() {
            "规则明细"
        } else if !editing {
            "本次对比范围"
        } else if let Some(item) = origin {
            if item.side == 0 {
                "选择对应的新表列"
            } else {
                "选择对应的原表列"
            }
        } else {
            "配对与排除列"
        };
        let info = if self.rule_parent.is_some() {
            "只读 · 以下列名和顺序来自规则。"
        } else if !editing {
            "仅保留配对列的值。已排除列只列出名称。"
        } else if origin.is_some() {
            "仅显示另一侧尚未配对的列。"
        } else if dense {
            "按列名配对，样本取自各表首条记录。"
        } else {
            "同名列已自动配对。可拆开重新指定，或排除无需比较的列。样本取自各表首条记录。"
        };
        let tabs = [
            if editing {
                ("待处理", Category::Pending, a + b)
            } else {
                ("匹配键", Category::Keys, draft.key_count)
            },
            ("已配对", Category::Pairs, draft.pairs),
            ("已排除", Category::Excluded, x + y),
        ];
        let list = col()
            .flex_1()
            .w_full()
            .rounded(px(12.))
            .overflow_hidden()
            .bg(ui.paint(PAPER))
            .border_1()
            .border_color(ui.paint(LINE))
            .child(
                row()
                    .flex_none()
                    .h(px(39.))
                    .bg(ui.paint(HEADER))
                    .rounded_t(px(11.))
                    .px(px(18.))
                    .gap(px(12.))
                    .child(ui.text("原表  A", 13., PURPLE).flex_1())
                    .child(div().w(px(20.)))
                    .child(ui.text("新表  B", 13., GREEN).flex_1())
                    .child(
                        ui.text(if editing { "操作" } else { "用途" }, 13., MUTED)
                            .w(px(if editing { 180. } else { 92. })),
                    ),
            )
            .when(!e.rows.is_empty(), |d| {
                d.child(
                    uniform_list(
                        "scope-list",
                        e.rows.len(),
                        cx.processor(|desk, range: std::ops::Range<usize>, _, cx| {
                            range.map(|index| desk.scope_row(index, cx)).collect()
                        }),
                    )
                    .track_scroll(&e.scroll)
                    .with_decoration(Scrollbar::new(ui, &e.scroll, cx))
                    .flex_1()
                    .min_h_0()
                    .w_full(),
                )
            })
            .when(e.rows.is_empty(), |d| {
                d.child(
                    col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap(px(9.))
                        .child(ui.text(
                            if searching {
                                "没有匹配的列名"
                            } else {
                                match e.category {
                                    Category::Pending => "所有列均已配对或排除",
                                    Category::Keys => "尚无匹配键",
                                    Category::Pairs => "尚无已配对列",
                                    Category::Excluded => "未排除任何列",
                                }
                            },
                            14.,
                            MUTED,
                        ))
                        .when(searching, |d| {
                            d.child(
                                ui.ghost("scope-clear")
                                    .child("清空搜索")
                                    .on_click(cx.listener(|app, _, w, cx| app.clear_filter(w, cx))),
                            )
                        }),
                )
            });
        let blocked = origin.is_some() || !valid;
        let status = if !valid && (a + b) > 0 {
            format!("待处理  A {a} 列 / B {b} 列")
        } else if !valid {
            "至少保留一对列".into()
        } else {
            format!(
                "保留 {} 对  ·  排除 A {x} 列 / B {y} 列",
                number(draft.pairs as u64)
            )
        };
        let footer = row()
            .flex_none()
            .gap(px(12.))
            .child(
                ui.text(status, 14., if valid { TEXT } else { AMBER })
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(div().flex_1())
            .when(editing && origin.is_none(), |d| {
                d.child(
                    ui.ghost("scope-cancel")
                        .child("取消")
                        .on_click(cx.listener(|app, _, w, cx| app.close_scope(w, cx))),
                )
            })
            .when(origin.is_some(), |d| {
                d.child(
                    ui.button("scope-back")
                        .child(ui.icon(i::ARROW_LEFT, 15.))
                        .child("返回待处理")
                        .on_click(cx.listener(|app, _, w, cx| app.scope_back(w, cx))),
                )
            })
            .when(origin.is_none(), |d| {
                d.child(
                    ui.primary("scope-apply", !blocked)
                        .child(if editing {
                            "应用范围"
                        } else if self.rule_parent.is_some() {
                            "返回规则"
                        } else {
                            "返回审阅"
                        })
                        .when(!blocked, |b| {
                            b.on_click(cx.listener(|app, _, w, cx| app.apply_scope(w, cx)))
                        })
                        .tooltip(ui.tip(if blocked {
                            "请先配对或排除所有待处理列"
                        } else {
                            "确认并返回   Ctrl / Cmd + Enter"
                        })),
                )
            });
        let content = col()
            .w_full()
            .max_w(px(1160.))
            .flex_1()
            .gap(px(if dense { 11. } else { 17. }))
            .child(
                row()
                    .gap(px(13.))
                    .flex_none()
                    .child(ui.title(heading, 19.).flex_none())
                    .child(ui.text(info, 13., MUTED).truncate())
                    .child(div().flex_1())
                    .when(editing && origin.is_none() && draft.can_undo(), |d| {
                        d.child(
                            ui.ghost("scope-undo")
                                .child(ui.icon(i::ROTATE_CCW, 14.))
                                .child("撤销")
                                .tooltip(ui.tip("撤销上一步   Ctrl / Cmd + Z"))
                                .on_click(cx.listener(|app, _, w, cx| app.scope_undo(w, cx))),
                        )
                    }),
            )
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .when(origin.is_none(), |r| {
                        r.children(tabs.into_iter().enumerate().map(|(index, (name, cat, n))| {
                            let active = cat == e.category;
                            ui.ghost(("scope-tab", index))
                                .child(name)
                                .child(number(n as u64))
                                .when(active, |b| {
                                    b.bg(ui.paint(MINT))
                                        .text_color(ui.paint(GREEN))
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .tooltip(ui.tip(format!("{name}   Ctrl / Cmd + {}", index + 1)))
                                .on_click(
                                    cx.listener(move |app, _, w, cx| app.scope_tab(cat, w, cx)),
                                )
                        }))
                    })
                    .when_some(origin, |r, f| {
                        let name = self
                            .tables()
                            .map(|t| compact(f.name(t), 90))
                            .unwrap_or_default();
                        r.child(ui.tag(if f.side == 0 { "A" } else { "B" }, f.side))
                            .child(ui.title(name, 14.).truncate())
                            .child(
                                ui.text(format!("· {} 个候选", e.rows.len()), 13., MUTED)
                                    .flex_none(),
                            )
                    })
                    .child(div().flex_1())
                    .child(self.column_field(cx).w(px(if dense { 224. } else { 300. }))),
            )
            .child(list)
            .child(footer);
        col()
            .items_center()
            .flex_1()
            .w_full()
            .px(px(if dense { 20. } else { 32. }))
            .py(px(if dense { 16. } else { 26. }))
            .child(content)
    }

    fn scope_cell(&self, field: Option<Field>, sample: bool, key: Option<usize>) -> Div {
        let ui = self.theme;
        let Some(f) = field else {
            return row().flex_1().child(ui.text("—", 13., MUTED));
        };
        let Some(tables) = self.tables() else {
            return div();
        };
        let name = f.name(tables);
        let cell = if sample {
            self.sources[f.side]
                .as_ref()
                .and_then(|src| src.sample_value(name, 0))
        } else {
            None
        };
        row()
            .flex_1()
            .gap(px(8.))
            .child(
                ui.text(format!("#{}", f.index + 1), 12., MUTED)
                    .flex_none()
                    .min_w(px(30.)),
            )
            .child(
                col()
                    .flex_1()
                    .child(
                        row()
                            .gap(px(6.))
                            .child(header_label(ui, name, INK))
                            .when_some(key, |r, rank| {
                                r.child(
                                    ui.text(format!("键 {rank}"), 12., GREEN)
                                        .flex_none()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                            }),
                    )
                    .when_some(cell, |c, value| {
                        c.child(
                            ui.text(
                                if value.is_empty() {
                                    "空值".into()
                                } else {
                                    compact(value, 110)
                                },
                                12.,
                                MUTED,
                            )
                            .truncate(),
                        )
                    }),
            )
    }

    fn scope_row(&self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = self.theme;
        let e = self.scope_editor.as_ref().expect("visible column scope");
        let f = e.rows[index];
        let origin = e.origin();
        let other = origin.or_else(|| e.draft.partner(f));
        let [a, b] = if f.side == 0 {
            [Some(f), other]
        } else {
            [other, Some(f)]
        };
        let key = a.and_then(|field| e.draft.key(field));
        let editing = !self.scope_readonly();
        let sample = editing && e.category != Category::Excluded;
        let label = match (origin, e.draft.link(f)) {
            (Some(_), _) => "配对",
            (_, Link::Paired(_)) => "拆开",
            (_, Link::Excluded) => "恢复",
            (_, Link::Pending) => "选择对应列",
        };
        let values = self.tables().expect("visible column scope");
        let tip = |item: Option<Field>| {
            item.map_or_else(|| "—".into(), |item| visible(item.name(values), 180))
        };
        let status = if e.category == Category::Excluded {
            "已排除"
        } else if key.is_some() {
            "匹配键"
        } else if a
            .zip(b)
            .is_some_and(|(l, r)| l.name(values) != r.name(values))
        {
            "异名"
        } else {
            "同名"
        };
        let selected = e.cursor == index;
        let can_pair =
            origin.is_some() || e.category != Category::Pending || e.draft.pending[1 - f.side] > 0;
        row()
            .id(("scope-field", index))
            .h(px(if sample {
                if self.compact { 53. } else { 61. }
            } else {
                44.
            }))
            .w_full()
            .bg(ui.paint(if selected { SELECTED } else { PAPER }))
            .border_b_1()
            .border_color(ui.paint(FAINT))
            .hover(|s| s.bg(ui.paint(HOVER)))
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, w, cx| {
                if let Some(e) = &mut app.scope_editor {
                    e.cursor = index;
                }
                app.focus.focus(w, cx);
                cx.notify();
            }))
            .child(
                div()
                    .w(px(3.))
                    .h_full()
                    .when(selected, |d| d.bg(ui.paint(GREEN))),
            )
            .child(
                row()
                    .flex_1()
                    .pl(px(15.))
                    .pr(px(18.))
                    .gap(px(12.))
                    .child(self.scope_cell(a, sample, key))
                    .child(
                        row()
                            .w(px(20.))
                            .justify_center()
                            .when(other.is_some(), |d| {
                                d.child(ui.icon(i::ARROW_RIGHT, 15.).text_color(ui.paint(MUTED)))
                            }),
                    )
                    .child(self.scope_cell(b, sample, None))
                    .when(!editing, |r| {
                        r.child(
                            ui.text(status, 13., if key.is_some() { GREEN } else { MUTED })
                                .w(px(92.)),
                        )
                    })
                    .when(editing, |r| {
                        r.child(
                            row()
                                .gap(px(5.))
                                .w(px(180.))
                                .when(can_pair, |d| {
                                    let primary = if origin.is_some() && selected {
                                        ui.primary(("scope-primary", index), true)
                                            .h(px(31.))
                                            .px(px(15.))
                                    } else {
                                        ui.ghost(("scope-primary", index))
                                            .text_color(ui.paint(GREEN))
                                            .when(e.category == Category::Pending, |b| {
                                                b.bg(ui.paint(MINT)).font_weight(FontWeight::MEDIUM)
                                            })
                                    };
                                    d.child(primary.child(label).on_click(cx.listener(
                                        move |app, _, w, cx| {
                                            cx.stop_propagation();
                                            app.scope_action(index, false, w, cx)
                                        },
                                    )))
                                })
                                .when(
                                    origin.is_none()
                                        && e.category != Category::Excluded
                                        && key.is_none(),
                                    |d| {
                                        d.child(
                                            ui.ghost(("scope-drop", index))
                                                .text_color(ui.paint(MUTED))
                                                .child(if other.is_some() {
                                                    "排除两侧"
                                                } else {
                                                    "排除"
                                                })
                                                .on_click(cx.listener(move |app, _, w, cx| {
                                                    cx.stop_propagation();
                                                    app.scope_action(index, true, w, cx)
                                                })),
                                        )
                                    },
                                )
                                .when(!can_pair && key.is_some(), |d| {
                                    d.child(ui.text("需先拆开对应列", 12., AMBER))
                                }),
                        )
                    }),
            )
            .tooltip(ui.tip(format!("原表   {}\n新表   {}", tip(a), tip(b))))
    }
}
