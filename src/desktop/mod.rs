//! Native RowLens workspace. Views render only the current preview or result page.

mod dialogs;
mod icons;
mod key_model;
mod key_panel;
mod lookup;
mod menu;
mod review;
mod scroll;
mod setup;
mod style;
mod work;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, App, Bounds, Context, Div, ExternalPaths, FocusHandle, FontWeight,
    KeyDownEvent, TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions,
    div, ease_out_quint, img, prelude::*, px, rgb, size,
};
use tempfile::TempDir;

use self::{dialogs::Dialog, icons as i, review::Review, setup::Source, style::*, work::Job};

const START_WIDTH: f32 = 1240.;
const START_HEIGHT: f32 = 800.;
const MIN_WIDTH: f32 = 840.;
const MIN_HEIGHT: f32 = 570.;

pub fn run() -> anyhow::Result<()> {
    let is_smoke = std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--smoke-test");
    let completion = Rc::new(Cell::new(false));
    let status = completion.clone();
    let problem = Rc::new(RefCell::new(None));
    let startup_error = problem.clone();
    gpui_platform::application()
        .with_assets(Art)
        .run(move |cx: &mut App| {
            menu::install(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();

            let screen = cx.primary_display().map(|screen| screen.bounds().size);
            let width = screen.map_or(START_WIDTH, |s| {
                (f32::from(s.width) - 56.).clamp(MIN_WIDTH, START_WIDTH)
            });
            let height = screen.map_or(START_HEIGHT, |s| {
                (f32::from(s.height) - 88.).clamp(MIN_HEIGHT, START_HEIGHT)
            });
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let open = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("行鉴 RowLens".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
                    app_id: Some("RowLens".into()),
                    #[cfg(target_os = "linux")]
                    icon: image::load_from_memory(include_bytes!(
                        "../../assets/desktop/rowlens.png"
                    ))
                    .ok()
                    .map(|img| std::sync::Arc::new(img.into_rgba8())),
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(move |cx| {
                        let mut desk = Desk::new(window, cx);
                        let args = std::env::args_os().skip(1).collect::<Vec<_>>();
                        if is_smoke {
                            desk.smoke = Some((0, status));
                            desk.settings.reduce_motion = true;
                        }
                        if is_smoke || (args.len() == 1 && args[0] == "--demo") {
                            desk.open_sample(!is_smoke, cx);
                        } else if !args.is_empty() {
                            desk.place_files(0, args.into_iter().map(PathBuf::from).collect(), cx);
                        }
                        desk
                    })
                },
            );
            cx.spawn(async move |cx| {
                if let Err(error) = open.await {
                    *startup_error.borrow_mut() = Some(error);
                    cx.update(|cx| cx.quit());
                } else {
                    cx.update(|cx| cx.activate(true));
                }
            })
            .detach();
        });
    if let Some(e) = problem.take() {
        return Err(e);
    }
    anyhow::ensure!(
        !is_smoke || completion.get(),
        "桌面自检未能完成选键、示例对账、筛选和记录切换"
    );
    Ok(())
}

#[derive(Default)]
struct Settings {
    memory_mib: usize,
    temp_dir: Option<PathBuf>,
    reduce_motion: bool,
}

struct Notice {
    glyph: &'static [u8],
    message: String,
    file: Option<PathBuf>,
}

struct Desk {
    focus: FocusHandle,
    modal_focus: FocusHandle,
    query: lookup::Query,
    smoke: Option<(u8, Rc<Cell<bool>>)>,
    font: Option<&'static str>,
    // Keep the worker ahead of any borrowed temporary directory at drop.
    job: Option<Job>,
    sample: Option<TempDir>,
    sources: [Option<Source>; 2],
    order: key_model::KeyOrder,
    order_focus: FocusHandle,
    order_active: bool,
    order_scroll: UniformListScrollHandle,
    columns: key_model::ColumnFilter,
    column_query: lookup::Query,
    checks: [key_model::SampleCheck; 2],
    preview_index: usize,
    preview_scroll: UniformListScrollHandle,
    header_error: Option<String>,
    review: Option<Review>,
    settings: Settings,
    dialog: Option<Dialog>,
    notice: Option<Notice>,
    notice_id: usize,
    from_keyboard: bool,
    native_dialog: bool,
    compact: bool,
    transition: Option<Instant>,
    scroll_drag: Option<scroll::ScrollDrag>,
}

impl Desk {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let font_names = cx.text_system().all_font_names();
        let font = [
            "Microsoft YaHei UI",
            "PingFang SC",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "Microsoft YaHei",
            "WenQuanYi Micro Hei",
        ]
        .into_iter()
        .find(|name| font_names.iter().any(|f| f == name));
        Self {
            focus,
            modal_focus: cx.focus_handle(),
            query: lookup::Query::new(cx.focus_handle()),
            smoke: None,
            font,
            job: None,
            sample: None,
            sources: [None, None],
            order: key_model::KeyOrder::default(),
            order_focus: cx.focus_handle(),
            order_active: false,
            order_scroll: UniformListScrollHandle::default(),
            columns: key_model::ColumnFilter::default(),
            column_query: lookup::Query::new(cx.focus_handle()),
            checks: Default::default(),
            preview_index: 0,
            preview_scroll: UniformListScrollHandle::default(),
            header_error: None,
            review: None,
            settings: Settings {
                memory_mib: 48,
                reduce_motion: cx.reduce_motion(),
                temp_dir: None,
            },
            dialog: None,
            notice: None,
            notice_id: 0,
            from_keyboard: false,
            native_dialog: false,
            compact: false,
            transition: None,
            scroll_drag: None,
        }
    }

    // Only advance after a real GPUI frame paints the selected row. Exercise
    // the filtered index, keyboard navigation and lookup on the same fixture.
    fn smoke_frame(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let Some((step, complete)) = &mut self.smoke else {
            return;
        };
        if *step < 2 && self.dialog.is_none() {
            let setup_step = *step;
            *step += 1;
            if !self.smoke_keys(setup_step, w, cx) {
                eprintln!("桌面选键自检未通过，步骤 {setup_step}");
                cx.quit();
            }
            return;
        }
        let Some(r) = &self.review else {
            if let Some(Dialog::Error(message)) = &self.dialog {
                eprintln!("{message}");
            }
            cx.quit();
            return;
        };
        if !r.painted.get() || self.dialog.is_some() {
            cx.quit();
            return;
        }
        match *step - 2 {
            0 if r.comparison.summary.total_differences() == 14 && r.rows.len() == 14 => {
                *step += 1;
                self.review_key("2", false, w, cx);
            }
            1 if r.kind == Some(reconcile::Kind::Changed) && r.rows.len() == 6 => {
                *step += 1;
                self.review_key("down", false, w, cx);
            }
            2 if r.selected == 1 && r.current().is_some_and(|d| !d.changed.is_empty()) => {
                *step += 1;
                self.search(vec!["SO-240118".into(), "01".into()], cx);
            }
            3 if r.selected == 3
                && r.field_values(0) == [Some("SO-240118"), Some("SO-240118")]
                && r.field_values(2) == [Some("折叠阅读灯"), Some("折叠阅读灯")] =>
            {
                complete.set(true);
                cx.quit();
            }
            _ => {
                eprintln!(
                    "桌面自检未通过，步骤 {}，当前选择第 {} 条",
                    step,
                    r.selected + 1
                );
                cx.quit();
            }
        }
    }

    // Exercise GPUI's marked text and real focus handles before continuing
    // with the demo. A separate frame paints the duplicate warnings.
    fn smoke_keys(&mut self, step: u8, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use gpui::EntityInputHandler;
        if step == 0 {
            self.setup_key("f", true, false, w, cx);
            self.replace_and_mark_text_in_range(None, "明细", None, w, cx);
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

    fn begin_transition(&mut self) {
        self.transition = (!self.settings.reduce_motion && !self.from_keyboard).then(Instant::now);
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        if self.job.is_some() || self.native_dialog {
            return;
        }
        self.review = None;
        self.begin_transition();
        self.sample = None;
        self.sources = [None, None];
        self.reset_preview();
        self.notice = None;
        self.dialog = None;
        cx.notify();
    }

    fn notice(
        &mut self,
        glyph: &'static [u8],
        message: impl Into<String>,
        file: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.notice_id += 1;
        let notice_id = self.notice_id;
        let duration = if file.is_some() { 8 } else { 3 };
        self.notice = Some(Notice {
            glyph,
            message: message.into(),
            file,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(duration))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.notice_id == notice_id {
                    view.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.dialog = Some(Dialog::Error(message.into()));
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.native_dialog {
            return;
        }
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let cmd = stroke.modifiers.secondary(cx);
        self.from_keyboard = true;
        if key == "tab" {
            if stroke.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            if self.dialog.is_some() && !self.modal_focus.contains_focused(window, cx) {
                self.modal_focus.focus(window, cx);
                window.focus_next(cx);
            }
        } else if matches!(self.dialog, Some(Dialog::Lookup(_)))
            && self.query.focus.is_focused(window)
        {
            self.lookup_key(key, cmd, stroke.modifiers.shift, window, cx);
        } else if self.dialog.is_some() {
            self.dialog_key(key, cmd, window, cx);
        } else if self.job.is_some() {
            if key == "escape" {
                self.cancel(cx);
            }
        } else if key == "f1" || (key == "?" && !self.column_query.focus.is_focused(window)) {
            self.show_dialog(Dialog::Shortcuts, window, cx);
        } else if cmd && key == "n" {
            self.reset(cx);
        } else if cmd && key == "," {
            self.show_dialog(Dialog::Preferences, window, cx);
        } else if self.review.is_some() {
            self.review_key(key, cmd, window, cx);
        } else {
            self.setup_key(key, cmd, stroke.modifiers.shift, window, cx);
        }
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let reviewing = self.review.is_some();
        let controls = !self.job.as_ref().is_some_and(Job::show_progress);
        let title = if reviewing {
            "差异审阅"
        } else {
            "新建对账"
        };
        row()
            .h(px(62.))
            .flex_none()
            .px(px(24.))
            .gap(px(10.))
            .bg(rgb(PAPER))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(img("rowlens.svg").size(px(32.)))
            .child(text("行鉴", 18., INK).font_weight(FontWeight::BOLD))
            .child(text("RowLens", 15., TEXT).font_weight(FontWeight::SEMIBOLD))
            .child(rule().mx(px(6.)))
            .child(text(title, 14., MUTED))
            .child(div().flex_1())
            .when(controls && reviewing, |bar| {
                bar.child(
                    ghost("edit")
                        .child(icon(i::ARROW_LEFT, 16.))
                        .child("调整对账")
                        .on_click(cx.listener(|view, _, window, cx| view.edit(window, cx))),
                )
                .child(
                    ghost("reset")
                        .child(icon(i::PLUS, 16.))
                        .child("新建")
                        .on_click(cx.listener(|view, _, _, cx| view.reset(cx))),
                )
                .child(rule())
            })
            .when(controls, |bar| {
                bar.child(
                    ghost("shortcuts")
                        .child(icon(i::KEYBOARD, 17.))
                        .when(!self.compact || !reviewing, |b| b.child("快捷键"))
                        .tooltip(tip("快捷键   F1"))
                        .on_click(
                            cx.listener(|view, _, w, cx| {
                                view.show_dialog(Dialog::Shortcuts, w, cx)
                            }),
                        ),
                )
                .child(
                    symbol("preferences", i::SLIDERS_HORIZONTAL, "偏好设置").on_click(
                        cx.listener(|view, _, w, cx| view.show_dialog(Dialog::Preferences, w, cx)),
                    ),
                )
            })
            .when_some(self.review.as_ref().filter(|_| controls), |bar, r| {
                let can_export = r.comparison.summary.total_differences() > 0;
                bar.child(
                    primary("export", can_export)
                        .child(icon(i::DOWNLOAD, 16.).text_color(rgb(if can_export {
                            PAPER
                        } else {
                            MUTED
                        })))
                        .child("导出结果")
                        .when(can_export, |b| {
                            b.on_click(cx.listener(|view, _, w, cx| view.open_export(w, cx)))
                        }),
                )
            })
    }

    fn toast(&self, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.notice.as_ref()?;
        let inner = row()
            .h(px(48.))
            .px(px(15.))
            .gap(px(11.))
            .bg(rgb(INK))
            .text_color(rgb(PAPER))
            .rounded(px(10.))
            .shadow_md()
            .occlude()
            .child(icon(notice.glyph, 18.).text_color(rgb(0x8be4bf)))
            .child(text(compact(&notice.message, 45), 13., PAPER))
            .when_some(notice.file.clone(), |d, path| {
                d.child(
                    clickable("reveal")
                        .text_color(rgb(0x98edcb))
                        .text_size(px(13.))
                        .child("显示文件")
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            })
            .child(
                clickable("dismiss-toast")
                    .p(px(3.))
                    .child(icon(i::X, 14.).text_color(rgb(PAPER)))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.notice = None;
                        cx.notify();
                    })),
            );
        let animated = self.animate(inner, ("toast", self.notice_id), 150);
        Some(
            row()
                .absolute()
                .bottom(px(60.))
                .w_full()
                .justify_center()
                .child(animated),
        )
    }

    fn animate(&self, el: Div, id: impl Into<gpui::ElementId>, ms: u64) -> gpui::AnyElement {
        if self.settings.reduce_motion || self.from_keyboard {
            return el.into_any_element();
        }
        el.with_animation(
            id,
            Animation::new(Duration::from_millis(ms)).with_easing(ease_out_quint()),
            |d, delta| d.opacity(delta),
        )
        .into_any_element()
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let compact_header = viewport.width < px(1020.) || viewport.height < px(705.);
        self.compact = compact_header;
        if self.review.is_none() {
            self.sync_columns();
            self.order_active = self.order_focus.is_focused(window);
        }
        if self.dialog.is_some() {
            if !self.query.focus.is_focused(window)
                && !self.modal_focus.contains_focused(window, cx)
            {
                self.modal_focus.focus(window, cx);
            }
        } else if window.focused(cx).is_none()
            || self.modal_focus.contains_focused(window, cx)
            || self.query.focus.is_focused(window)
            || ((self.job.is_some() || self.review.is_some() || self.headers().is_empty())
                && (self.column_query.focus.is_focused(window)
                    || self.order_focus.is_focused(window)))
        {
            self.focus.focus(window, cx);
        }
        if self.smoke.is_some() && self.job.is_none() {
            cx.on_next_frame(window, Self::smoke_frame);
        }
        let body = if let Some(job) = &self.job
            && job.show_progress()
        {
            self.progress_view(job, cx)
        } else if let Some(review) = &self.review {
            self.results_view(review, cx)
        } else {
            self.setup_view(cx)
        };
        // Keep the workspace in place while it settles. Limit the effect to
        // pointer-driven screen changes, never grid or keyboard navigation.
        let body = if let Some(start) = self.transition
            && start.elapsed().as_millis() < 135
        {
            let t = (start.elapsed().as_secs_f32() / 0.135).min(1.);
            window.request_animation_frame();
            body.opacity(1. - 0.32 * (1. - t).powi(3))
        } else {
            self.transition = None;
            body
        };
        menu::listen(col().id("rowlens"), cx)
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .bg(rgb(CANVAS))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .when_some(self.font, |root, font| root.font_family(font))
            .capture_any_mouse_down(cx.listener(|view, _, _, _| {
                view.from_keyboard = false;
                view.scroll_drag = None;
            }))
            .capture_any_mouse_up(cx.listener(|view, _, _, _| view.scroll_drag = None))
            .on_mouse_move(cx.listener(Self::drag_list))
            .on_key_down(cx.listener(Self::key))
            .when(
                self.dialog.is_none() && self.job.is_none() && self.review.is_none(),
                |root| {
                    root.on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                        let side =
                            usize::from(view.sources[0].is_some() && view.sources[1].is_none());
                        view.place_files(side, paths.paths().to_vec(), cx);
                    }))
                },
            )
            .child(self.top_bar(cx))
            .child(body)
            .when_some(self.toast(cx), |root, toast| root.child(toast))
            .when_some(self.dialog.as_ref(), |root, dialog| {
                root.child(self.dialog_view(dialog, cx))
            })
    }
}
