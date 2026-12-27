//! A workspace is a destination for a future comparison, never a setting to
//! persist. Even the capacity probe may touch a network drive, so it runs off
//! the UI thread. Only the last request can update the active panel.
use std::rc::Rc;

use gpui::{Context, Div, Stateful, Window, prelude::*, px};

use super::{Desk, dialogs::Dialog, icons as i, setup::with_suffix, style::*};

#[derive(Default)]
pub(super) enum Capacity {
    Checking(Rc<()>),
    Available(u64),
    Full,
    #[default]
    Unknown,
}

impl Capacity {
    fn start(&mut self) -> Rc<()> {
        let id = Rc::new(());
        *self = Self::Checking(id.clone());
        id
    }

    fn finish(&mut self, id: &Rc<()>, reading: reconcile::Result<u64>) -> bool {
        if !matches!(self, Self::Checking(latest) if Rc::ptr_eq(latest, id)) {
            return false;
        }
        *self = match reading {
            Ok(bytes) => Self::Available(bytes),
            Err(error) if reconcile::storage_full(&error) => Self::Full,
            Err(_) => Self::Unknown,
        };
        true
    }

    fn label(&self) -> (String, Tone) {
        match self {
            Self::Checking(_) => ("正在检查可用空间…".into(), MUTED),
            Self::Available(n) => (format!("可用 {}", bytes(*n)), TEXT),
            Self::Full => ("可用空间或配额不足".into(), RED),
            Self::Unknown => ("空间未知，请检查位置与权限".into(), AMBER),
        }
    }
}

impl Desk {
    pub(super) fn check_capacity(&mut self, cx: &mut Context<Self>) {
        let id = self.capacity.start();
        let path = self.settings.temp_dir.clone();
        let reading = cx
            .background_executor()
            .spawn(async move { reconcile::temporary_space(path.as_deref()) });
        cx.spawn(async move |desk, cx| {
            let result = reading.await;
            let _ = desk.update(cx, |desk, cx| {
                if desk.capacity.finish(&id, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn workspace_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = self.theme;
        let hint = self.settings.temp_dir.as_ref().map_or_else(
            || "查看可用空间或指定临时文件夹".into(),
            |path| format!("本次工作盘  {}", visible(&path.to_string_lossy(), 260)),
        );
        ui.ghost("workspace")
            .child(ui.icon(i::HARD_DRIVE, 16.))
            .child("工作盘")
            .when(self.settings.temp_dir.is_some(), |button| {
                button.bg(ui.paint(MINT)).text_color(ui.paint(GREEN))
            })
            .tooltip(ui.tip(hint))
            .on_click(cx.listener(|desk, _, w, cx| {
                let previous = w.focused(cx).unwrap_or_else(|| desk.focus.clone());
                desk.show_dialog(Dialog::Workspace(previous), w, cx);
            }))
    }

    pub(super) fn workspace_controls(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let (label, color) = self.capacity.label();
        let path = self
            .settings
            .temp_dir
            .as_ref()
            .map(|path| path.to_string_lossy());
        let name = path.as_deref().unwrap_or("自动选择");
        col()
            .gap(px(8.))
            .child(
                row()
                    .justify_between()
                    .child(ui.title("临时文件位置", 14.))
                    .child(ui.text(label, 13., color)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .text_color(ui.paint(MUTED))
                    .child(ui.icon(i::HARD_DRIVE, 16.))
                    .child(
                        with_suffix(ui, name, TEXT, 11)
                            .flex_1()
                            .id("directory")
                            .tooltip(ui.tip(visible(name, 512))),
                    )
                    .when(path.is_some(), |row| {
                        row.child(
                            ui.symbol("clear-directory", i::ROTATE_CCW, "恢复自动选择")
                                .on_click(cx.listener(|desk, _, _, cx| {
                                    desk.settings.temp_dir = None;
                                    desk.check_capacity(cx);
                                })),
                        )
                    })
                    .child(
                        ui.button("folder")
                            .child("选择文件夹")
                            .on_click(cx.listener(|desk, _, w, cx| desk.choose_temp(w, cx))),
                    ),
            )
    }

    pub(super) fn workspace_panel(&self, full: bool, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let explanation = if full {
            "上次对账因工作盘空间或配额不足中断。已保留两份表、对比范围与匹配列。请释放空间或改用其他磁盘，再开始对账。"
        } else {
            "对账时，临时排序文件、差异明细和索引会写到这里。请选用空间充足的本地磁盘。此设置仅本次有效。"
        };
        col()
            .gap(px(18.))
            .child(ui.text(explanation, 14., TEXT))
            .child(self.workspace_controls(cx))
            .child(
                row()
                    .justify_between()
                    .border_t_1()
                    .border_color(ui.paint(LINE))
                    .pt(px(13.))
                    .child(ui.text("仅显示文件系统读数，未预留空间", 13., MUTED))
                    .child(
                        ui.primary("workspace-done", true)
                            .child(if full { "返回配置" } else { "完成" })
                            .on_click(cx.listener(|desk, _, w, cx| desk.dismiss(w, cx))),
                    ),
            )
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
            let _ = view.update(cx, |desk, cx| {
                desk.native_dialog = false;
                if let Some(folder) = dest {
                    desk.settings.temp_dir = Some(folder.path().to_owned());
                    desk.check_capacity(cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_disk_readings_cannot_replace_a_newer_selection() {
        let mut capacity = Capacity::default();
        let old = capacity.start();
        let current = capacity.start();
        assert!(!capacity.finish(&old, Ok(u64::MAX)));
        assert!(capacity.finish(&current, Ok(0)));
        assert!(!capacity.finish(&old, Err(reconcile::Error::Cancelled)));
        assert_eq!(capacity.label().0, "可用 0 B");
    }

    #[test]
    fn quota_errors_differ_from_unavailable_capacity() {
        use std::io::{Error, ErrorKind};
        let mut capacity = Capacity::default();
        let full = capacity.start();
        assert!(capacity.finish(&full, Err(Error::from(ErrorKind::QuotaExceeded).into())));
        assert!(matches!(capacity, Capacity::Full));
        let failed = capacity.start();
        assert!(capacity.finish(
            &failed,
            Err(Error::from(ErrorKind::PermissionDenied).into())
        ));
        assert!(matches!(capacity, Capacity::Unknown));
    }
}
