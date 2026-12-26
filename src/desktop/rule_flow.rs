//! A rule proposes a new setup. Both source previews stay separate from the
//! active work until the user confirms, including when a native picker closes.
use super::{
    Desk,
    column_model::Projection,
    dialogs::Dialog,
    icons as i,
    setup::Source,
    style::{number, visible},
    work::{Output, TaskType},
};
use gpui::{Context, Window};
use reconcile::{Error, HeaderChange, InputSide, RuleSet};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

pub(super) const SIDES: [InputSide; 2] = [InputSide::Left, InputSide::Right];

impl Dialog {
    pub(super) fn profile(&self) -> Option<&RuleSet> {
        match self {
            Self::Rule(draft) => Some(&draft.rule),
            Self::SaveRule(rule) => Some(rule),
            _ => None,
        }
    }
}

pub(super) fn is_json(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
}

pub(super) fn is_rule_drop(path: &Path) -> bool {
    is_json(path)
        && path.file_stem().is_some_and(|stem| {
            Path::new(stem)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rowlens"))
        })
}

pub(super) fn filename(path: &Path) -> String {
    visible(&path.file_name().unwrap_or_default().to_string_lossy(), 255)
}

fn save_path(mut path: PathBuf) -> anyhow::Result<PathBuf> {
    if path
        .extension()
        .is_none_or(|ext| ext.eq_ignore_ascii_case("rowlens"))
    {
        path.set_extension("rowlens.json");
    }
    anyhow::ensure!(
        is_json(&path),
        "请将规则保存为 .rowlens.json 或 .json 文件。"
    );
    Ok(path)
}

pub(super) fn changes(change: &HeaderChange) -> String {
    [("缺少", &change.missing), ("新增", &change.added)]
        .into_iter()
        .filter_map(|(label, names)| {
            let first = names.first()?;
            Some(format!(
                "{label} {} 列「{}」{}",
                number(names.len() as u64),
                visible(first, 16),
                if names.len() > 1 { "等" } else { "" }
            ))
        })
        .collect::<Vec<_>>()
        .join("，")
}

pub(super) struct Checked {
    pub sources: [Source; 2],
    projection: Option<Projection>,
}

pub(super) struct RuleDraft {
    pub name: String,
    pub rule: RuleSet,
    pub paths: [Option<PathBuf>; 2],
    pub issues: [Option<String>; 2],
    pub checked: Option<Checked>,
    pub warning: Option<&'static str>,
    pub same_headers: bool,
    first_alias: Option<usize>,
}

impl RuleDraft {
    fn load(path: &Path, paths: [Option<PathBuf>; 2]) -> anyhow::Result<Self> {
        anyhow::ensure!(is_json(path), "请选择 JSON 格式的对账规则。");
        let rule = RuleSet::load(path)?;
        Ok(Self {
            name: filename(path),
            same_headers: rule.same_headers(),
            first_alias: rule
                .columns()
                .mappings
                .iter()
                .position(|m| m.left == rule.keys()[0]),
            rule,
            paths,
            issues: [None, None],
            checked: None,
            warning: None,
        })
    }

    fn inspect(&mut self) -> anyhow::Result<()> {
        self.warning = None;
        self.checked = None;
        self.issues = [None, None];
        let [Some(left), Some(right)] = &self.paths else {
            return Ok(());
        };
        let (a, b) = self.rule.inputs(left, right);
        let sources = [Source::open(a), Source::open(b)];
        let [a, b] = std::array::from_fn(|i| match &sources[i].preview {
            Ok(p) => p.headers.as_slice(),
            Err(err) => {
                self.issues[i] = Some(err.clone());
                // Still check the readable side for drift in the same pass.
                self.rule.headers(SIDES[i])
            }
        });
        match self.rule.check_headers(a, b) {
            Ok(()) => (),
            Err(Error::RuleHeaders(diff)) => {
                for d in diff {
                    self.issues[usize::from(d.side == InputSide::Right)] = Some(changes(&d));
                }
            }
            Err(error) => return Err(error.into()),
        }
        if self.issues.iter().all(Option::is_none) {
            let projection =
                Projection::resolve([a, b], self.rule.keys(), self.rule.columns().clone())
                    .map_err(anyhow::Error::msg)?;
            self.checked = Some(Checked {
                sources,
                projection,
            });
        }
        Ok(())
    }

    pub fn first_key(&self, side: usize) -> &str {
        let key = &self.rule.keys()[0];
        if side == 0 {
            return key;
        }
        self.first_alias
            .map_or(key, |index| &self.rule.columns().mappings[index].right)
    }

    fn select(&mut self, side: usize, files: Vec<PathBuf>) -> bool {
        match files.as_slice() {
            [path] if !is_json(path) => self.paths[side] = Some(path.to_owned()),
            [a, b] if !is_json(a) && !is_json(b) => self.paths = [Some(a.clone()), Some(b.clone())],
            _ => return false,
        }
        true
    }
}

impl Desk {
    pub(super) fn current_rule(&self) -> anyhow::Result<RuleSet> {
        let ([Some(a), Some(b)], Some([left, right])) = (&self.sources, self.tables()) else {
            anyhow::bail!("请先完成两份表的预览。");
        };
        let empty = Default::default();
        let columns = self.projection.as_ref().map_or(&empty, |p| &p.rules);
        Ok(RuleSet::capture(
            &a.input,
            &b.input,
            left,
            right,
            &self.key_names(),
            columns,
        )?)
    }

    fn accepts_rule(&self) -> bool {
        self.review.is_none()
            && self.scope_editor.is_none()
            && self.job.is_none()
            && !self.native_dialog
            && self.column_query.marked.is_none()
    }

    pub(super) fn load_rule(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.accepts_rule() {
            return;
        }
        let paths = self
            .sources
            .each_ref()
            .map(|s| s.as_ref().map(|s| s.input.path.clone()));
        self.launch(TaskType::Preview, cx, move |_, _| {
            let mut draft = Box::new(RuleDraft::load(&path, paths)?);
            draft.inspect()?;
            Ok(Output::Rule(draft))
        });
    }

    pub(super) fn choose_rule(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_rule()
            || self.dialog.is_some() && !matches!(self.dialog, Some(Dialog::Reading(_)))
        {
            return;
        }
        self.native_dialog = true;
        let picker = rfd::AsyncFileDialog::new()
            .set_parent(w)
            .set_title("载入对账规则")
            .add_filter("对账规则 (.rowlens.json / .json)", &["json"]);
        cx.spawn(async move |this, cx| {
            let file = picker.pick_file().await;
            let _ = this.update(cx, |desk, cx| {
                desk.native_dialog = false;
                if let Some(file) = file {
                    desk.load_rule(file.path().to_owned(), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn choose_sources(
        &mut self,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.native_dialog || !matches!(self.dialog, Some(Dialog::Rule(_))) {
            return;
        }
        self.native_dialog = true;
        let picker = rfd::AsyncFileDialog::new()
            .set_parent(w)
            .set_title(match index {
                Some(0) => "选择 A 原表",
                Some(_) => "选择 B 新表",
                None => "选择原表和新表",
            })
            .add_filter("CSV、TSV 文件", &["csv", "tsv", "txt", "psv"])
            .add_filter("所有文件", &["*"]);
        cx.spawn(async move |this, cx| {
            let chosen = if index.is_some() {
                picker.pick_file().await.map(|p| vec![p])
            } else {
                picker.pick_files().await
            };
            let _ = this.update(cx, |desk, cx| {
                desk.native_dialog = false;
                if let Some(files) = chosen {
                    desk.change_rule_sources(
                        index.unwrap_or(0),
                        files.into_iter().map(|p| p.path().to_owned()).collect(),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn change_rule_sources(
        &mut self,
        side: usize,
        files: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.native_dialog || self.job.is_some() {
            return;
        }
        let Some(Dialog::Rule(draft)) = &mut self.dialog else {
            return;
        };
        if !draft.select(side, files) {
            draft.warning = Some("未更换文件。请只选一到两份表格。");
            cx.notify();
            return;
        }
        self.refresh_rule(cx);
    }

    pub(super) fn swap_rule_sources(&mut self, cx: &mut Context<Self>) {
        if self.native_dialog || self.job.is_some() {
            return;
        }
        if let Some(Dialog::Rule(draft)) = &mut self.dialog {
            draft.paths.swap(0, 1);
            self.refresh_rule(cx);
        }
    }

    fn refresh_rule(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Rule(mut draft)) = self.dialog.take() else {
            return;
        };
        self.launch(TaskType::Preview, cx, move |_, _| {
            draft.inspect()?;
            Ok(Output::Rule(draft))
        });
    }

    pub(super) fn confirm_rule(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Rule(draft)) = &self.dialog else {
            return;
        };
        if draft.checked.is_none() {
            let side = match draft.paths {
                [None, Some(_)] => Some(0),
                [Some(_), None] => Some(1),
                _ => None,
            };
            return self.choose_sources(side, w, cx);
        }
        let Some(Dialog::Rule(mut draft)) = self.dialog.take() else {
            return;
        };
        let Some(checked) = draft.checked.take() else {
            return;
        };
        self.sources = checked.sources.map(Some);
        self.set_projection(checked.projection);
        self.restore_keys(draft.rule.keys());
        self.release_unused_sample();
        self.focus.focus(w, cx);
        self.notice(
            i::CIRCLE_CHECK,
            "规则已应用。请核对样本和匹配顺序，再开始对账。",
            None,
            cx,
        );
    }

    pub(super) fn offer_save_rule(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_rule() || self.dialog.is_some() {
            return;
        }
        if !self.ready_to_compare() {
            return self.notice(i::KEY_ROUND, "请先选好两份表、对比范围和匹配键。", None, cx);
        }
        match self.current_rule() {
            Ok(rule) => self.show_dialog(Dialog::SaveRule(Arc::new(rule)), w, cx),
            Err(error) => self.error(error.to_string(), cx),
        }
    }

    pub(super) fn save_rule(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.native_dialog {
            return;
        }
        let Some(Dialog::SaveRule(rule)) = &self.dialog else {
            return;
        };
        let rule = rule.clone();
        self.native_dialog = true;
        let picker = rfd::AsyncFileDialog::new()
            .set_parent(w)
            .set_title("另存为对账规则")
            .set_file_name("对账规则.rowlens.json")
            .add_filter("JSON 规则文件", &["json"]);
        cx.spawn(async move |this, cx| {
            let file = picker.save_file().await;
            let _ = this.update(cx, |desk, cx| {
                desk.native_dialog = false;
                if let Some(file) = file {
                    desk.launch(TaskType::SaveRule, cx, move |stop, _| {
                        let path = save_path(file.path().to_owned())?;
                        if stop.load(Ordering::Relaxed) {
                            return Err(Error::Cancelled.into());
                        }
                        rule.save(&path)?;
                        Ok(Output::SavedRule(path))
                    });
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reconcile::{ColumnPair, ColumnRules, Input};
    use std::fs;

    #[test]
    fn reserves_json_for_explicit_open_or_one_recognizable_rule() {
        for name in ["月度.rowlens.json", "x.WIP.ROWLENS.JSON"] {
            assert!(is_rule_drop(Path::new(name)));
        }
        for name in ["rows.json", "a.rowlens.json.bak", "x.rowlens.csv"] {
            assert!(!is_rule_drop(Path::new(name)));
        }
        assert!(is_json(Path::new("rules.JSON")));
        assert_eq!(
            save_path("核对".into()).unwrap(),
            Path::new("核对.rowlens.json")
        );
        assert_eq!(
            save_path("核对.rowlens".into()).unwrap(),
            Path::new("核对.rowlens.json")
        );
        assert_eq!(
            save_path("月报.json".into()).unwrap(),
            Path::new("月报.json")
        );
        assert!(save_path("A.csv".into()).is_err());
    }

    #[test]
    fn displays_untrusted_punctuation_and_controls_without_interpreting_them() {
        assert_eq!(
            visible("../文件\r\n\t\u{202E}exe\u{200B}", 50),
            "../文件[CR][LF][TAB][U+202E]exe[U+200B]"
        );
        assert_eq!(visible("列🙂12", 2), "列🙂…");
        assert_eq!(visible(" 001 ", 5), " 001 ");
    }

    #[test]
    fn checks_both_inputs_without_reusing_a_previous_success_after_drift() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rule.json");
        let a = dir.path().join("a.csv");
        let b = dir.path().join("b.csv");
        fs::write(&a, "id,line,amount\n001,09,42\n").unwrap();
        fs::write(&b, "row,amount,id\n09,43,001\n").unwrap();
        let columns = ColumnRules {
            mappings: vec![ColumnPair {
                left: "line".into(),
                right: "row".into(),
            }],
            ..Default::default()
        };
        RuleSet::from_files(
            &Input::new(&a),
            &Input::new(&b),
            &["line".into(), "id".into()],
            &columns,
        )
        .unwrap()
        .save(&path)
        .unwrap();
        let mut draft = RuleDraft::load(&path, [None, None]).unwrap();
        assert!(!draft.select(0, vec![a.clone(), path.clone()]));
        assert_eq!(draft.paths, [None, None]);
        assert!(draft.select(0, vec![a.clone()]));
        draft.inspect().unwrap();
        assert!(draft.checked.is_none());
        fs::write(&b, "id,row,amount\n001,09,43\n").unwrap();
        assert!(draft.select(1, vec![b.clone()]));
        draft.inspect().unwrap();
        let checked = draft.checked.as_ref().unwrap();
        assert_eq!(checked.projection.as_ref().unwrap().columns.keys, [1, 0]);
        for (side, source) in checked.sources.iter().enumerate() {
            assert_eq!(source.sample_value(draft.first_key(side), 0), Some("09"));
            assert_eq!(source.sample_value("id", 0), Some("001"));
        }
        fs::write(&a, "id,id,amount\n").unwrap();
        fs::write(&b, "id,row,total\n").unwrap();
        draft.inspect().unwrap();
        assert!(draft.checked.is_none());
        assert!(draft.issues[0].as_deref().unwrap().contains("重复"));
        let warning = draft.issues[1].as_ref().unwrap();
        assert!(warning.contains("amount") && warning.contains("total"));
        fs::write(&a, "id,line,amount\n").unwrap();
        fs::write(&b, "row,amount,id\n").unwrap();
        draft.inspect().unwrap();
        assert_eq!(draft.issues, [None, None]);
        assert!(draft.checked.is_some());
    }
}
