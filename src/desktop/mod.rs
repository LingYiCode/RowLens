//! Native RowLens workspace. Views render only the current preview or result page.

mod column_model;
mod column_scope;
mod dialogs;
mod field_detail;
mod fields;
mod guide;
mod icons;
mod key_model;
mod key_panel;
mod lookup;
mod menu;
mod preferences;
mod progress;
mod read_format;
mod review;
mod rule_flow;
mod rule_panel;
mod scope_view;
mod scroll;
mod setup;
mod smoke;
mod style;
mod theme;
mod work;
mod workspace;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, App, Bounds, Context, Div, ExternalPaths, FocusHandle, FontWeight,
    KeyDownEvent, TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions,
    div, ease_out_quint, prelude::*, px, size,
};
use tempfile::TempDir;

use self::{dialogs::Dialog, icons as i, review::Review, setup::Source, style::*, work::Job};
use preferences::Preferences;

const START_WIDTH: f32 = 1240.;
const START_HEIGHT: f32 = 800.;
const MIN_WIDTH: f32 = 840.;
const MIN_HEIGHT: f32 = 570.;

pub fn run() -> anyhow::Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let is_smoke = args.first().is_some_and(|s| s == "--smoke-test");
    let demo = args.len() == 1 && args[0] == "--demo";
    // Read at most one small local settings file before creating the window.
    let preferences = Preferences::load(demo || is_smoke);
    let completion = Rc::new(Cell::new(false));
    let status = completion.clone();
    let problem = Rc::new(RefCell::new(None));
    let startup_error = problem.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        menu::install(cx);
        cx.set_window_appearance(preferences.values.get().appearance.window_override());
        let on_exit = preferences.clone();
        cx.on_app_quit(move |cx| {
            let save = on_exit.save(cx);
            async move {
                let _ = save.await;
            }
        })
        .detach();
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
                icon: image::load_from_memory(include_bytes!("../../assets/desktop/rowlens.png"))
                    .ok()
                    .map(|img| std::sync::Arc::new(img.into_rgba8())),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(move |cx| {
                    let mut desk = Desk::new(preferences, window, cx);
                    let owner = cx.weak_entity();
                    window.on_window_should_close(cx, move |window, cx| {
                        owner
                            .update(cx, |desk, cx| desk.close_window(window, cx))
                            .unwrap_or(true)
                    });
                    if is_smoke {
                        desk.smoke = Some((0, status));
                    }
                    if is_smoke || demo {
                        desk.open_sample(!is_smoke, cx);
                    } else if !args.is_empty() {
                        desk.place_files(0, args.into_iter().map(PathBuf::from).collect(), cx);
                    } else if !desk.preferences.values.get().guide_seen
                        && desk.preferences.storage.get() == preferences::Storage::Local
                    {
                        desk.guide.step = guide::Step::Sample;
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
    guide: guide::Guide,
    theme: Theme,
    preferences: Rc<Preferences>,
    focus: FocusHandle,
    modal_focus: FocusHandle,
    rule_scope_focus: FocusHandle,
    rule_parent: Option<Dialog>,
    query: lookup::Query,
    smoke: Option<(u8, Rc<Cell<bool>>)>,
    font: gpui::Font,
    // Keep the worker ahead of any borrowed temporary directory at drop.
    job: Option<Job>,
    pending_navigation: Option<work::Navigation>,
    search: Option<lookup::Search>,
    sample: Option<TempDir>,
    sources: [Option<Source>; 2],
    projection: Option<column_model::Projection>,
    recheck_scope: bool,
    scope_editor: Option<column_scope::ScopeEditor>,
    order: key_model::KeyOrder,
    order_focus: FocusHandle,
    order_active: bool,
    order_scroll: UniformListScrollHandle,
    columns: key_model::ColumnFilter,
    column_query: lookup::Query,
    field_query: lookup::Query,
    checks: [key_model::SampleCheck; 2],
    preview_index: usize,
    preview_scroll: UniformListScrollHandle,
    header_error: Option<String>,
    review: Option<Review>,
    settings: Settings,
    capacity: workspace::Capacity,
    dialog: Option<Dialog>,
    notice: Option<Notice>,
    notice_id: usize,
    from_keyboard: bool,
    native_dialog: bool,
    finishing_exit: bool,
    compact: bool,
    transition: Option<Instant>,
    scroll_drag: Option<scroll::ScrollDrag>,
}

impl Desk {
    fn new(preferences: Rc<Preferences>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |view, w, cx| {
            let theme = view
                .preferences
                .values
                .get()
                .appearance
                .resolve(w.appearance());
            if theme != view.theme {
                view.theme = theme;
                cx.notify();
            }
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let font_names = cx.text_system().all_font_names();
        let cjk = [
            "Microsoft YaHei UI",
            "PingFang SC",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "Microsoft YaHei",
            "WenQuanYi Micro Hei",
        ]
        .into_iter()
        .find(|name| font_names.iter().any(|f| f == name));
        // PingFang SC uses proportional digits. On macOS use the system
        // face for tabular figures and keep the preferred CJK fallback.
        let mut fallbacks = Vec::new();
        let mut font = if cfg!(target_os = "macos") {
            fallbacks.extend(cjk.map(str::to_owned));
            gpui::Font::default()
        } else {
            gpui::font(cjk.unwrap_or(".SystemUIFont"))
        };
        for name in [
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Noto Color Emoji",
            "Noto Emoji",
        ] {
            if font_names.iter().any(|f| f == name) {
                fallbacks.push(name.to_owned());
            }
        }
        if !fallbacks.is_empty() {
            font.fallbacks = Some(gpui::FontFallbacks::from_fonts(fallbacks));
        }
        font.features = gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
        Self {
            guide: guide::Guide::default(),
            theme: preferences
                .values
                .get()
                .appearance
                .resolve(window.appearance()),
            preferences,
            focus,
            modal_focus: cx.focus_handle(),
            rule_scope_focus: cx.focus_handle(),
            rule_parent: None,
            query: lookup::Query::new(cx.focus_handle()),
            smoke: None,
            font,
            job: None,
            pending_navigation: None,
            search: None,
            sample: None,
            sources: [None, None],
            projection: None,
            recheck_scope: false,
            scope_editor: None,
            order: key_model::KeyOrder::default(),
            order_focus: cx.focus_handle(),
            order_active: false,
            order_scroll: UniformListScrollHandle::default(),
            columns: key_model::ColumnFilter::default(),
            column_query: lookup::Query::new(cx.focus_handle()),
            field_query: lookup::Query::new(cx.focus_handle()),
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
            capacity: workspace::Capacity::default(),
            notice: None,
            notice_id: 0,
            from_keyboard: false,
            native_dialog: false,
            finishing_exit: false,
            compact: false,
            transition: None,
            scroll_drag: None,
        }
    }

    fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        if self.preferences.values.get().appearance == appearance {
            return;
        }
        self.preferences.update(|p| p.appearance = appearance);
        // GPUI can override the native title bar on macOS. Clearing the
        // override resumes system changes even after a manual selection.
        cx.set_window_appearance(appearance.window_override());
        self.theme = appearance.resolve(cx.window_appearance());
        cx.notify();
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
        if self.guide.showing() {
            self.guide.step = guide::Step::Sample;
        }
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
        // A held Escape must not cancel a job and then navigate away from
        // the setup or review underneath it.
        if event.is_held && key == "escape" {
            return;
        }
        self.from_keyboard = true;
        if self.guide_key(key, cmd, window, cx) {
            return;
        }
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
        } else if cmd
            && stroke.modifiers.shift
            && key == "l"
            && matches!(self.dialog, None | Some(Dialog::Reading(_)))
        {
            self.choose_rule(window, cx);
        } else if cmd
            && stroke.modifiers.shift
            && key == "m"
            && self.dialog.as_ref().and_then(Dialog::profile).is_some()
        {
            self.view_rule_scope(window, cx);
        } else if self.dialog.is_some() {
            self.dialog_key(key, cmd, window, cx);
        } else if self.blocking_job() {
            if key == "escape" {
                self.cancel(cx);
            }
        } else if key == "f1" {
            self.show_dialog(Dialog::Shortcuts, window, cx);
        } else if cmd && key == "," {
            self.open_preferences(window, cx);
        } else if self.scope_editor.is_some() {
            self.scope_key(key, cmd, stroke.modifiers.shift, window, cx);
        } else if cmd && stroke.modifiers.shift && key == "s" && self.review.is_none() {
            self.offer_save_rule(window, cx);
        } else if cmd && stroke.modifiers.shift && key == "m" {
            self.open_scope(window, cx);
        } else if self.review.is_some()
            && (cmd && stroke.modifiers.shift && key == "f"
                || self.field_query.focus.is_focused(window)
                || key == "escape" && self.fields_open() && !self.query.focus.is_focused(window))
        {
            self.fields_key(key, cmd, stroke.modifiers.shift, window, cx);
        } else if self.review.is_some()
            && (key == "f3"
                || self.lookup_mode().is_some()
                    && (key == "escape"
                        || self.query.focus.is_focused(window)
                        || key == "enter" && self.focus.is_focused(window)))
        {
            self.lookup_key(key, cmd, stroke.modifiers.shift, window, cx);
        } else if key == "?" && !self.column_query.focus.is_focused(window) {
            self.show_dialog(Dialog::Shortcuts, window, cx);
        } else if cmd && key == "n" {
            self.reset(cx);
        } else if self.review.is_some() {
            self.review_key(key, cmd, window, cx);
        } else {
            self.setup_key(key, cmd, stroke.modifiers.shift, window, cx);
        }
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
        let reviewing = self.review.is_some() && self.scope_editor.is_none();
        let controls =
            !self.guide.is_practice() && !self.job.as_ref().is_some_and(Job::show_progress);
        let title = if let Some(job) = self.job.as_ref().filter(|job| job.show_progress()) {
            job.title()
        } else if self.scope_editor.is_some() {
            "对比范围"
        } else if reviewing {
            "差异审阅"
        } else {
            "新建对账"
        };
        row()
            .h(px(62.))
            .flex_none()
            .px(px(24.))
            .gap(px(10.))
            .bg(ui.paint(PAPER))
            .border_b_1()
            .border_color(ui.paint(LINE))
            .child(ui.icon(i::BRAND, 32.).text_color(ui.paint(GREEN)))
            .child(ui.text("行鉴", 18., INK).font_weight(FontWeight::BOLD))
            .child(
                ui.text("RowLens", 15., TEXT)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(ui.rule().mx(px(6.)))
            .child(ui.text(
                if self.guide.is_practice() {
                    "示例练习"
                } else {
                    title
                },
                14.,
                MUTED,
            ))
            .when(self.guide.is_practice(), |bar| {
                bar.child(div().flex_1()).child(
                    ui.ghost("return-practice")
                        .child(ui.icon(i::ARROW_LEFT, 16.))
                        .child("返回原工作区")
                        .tooltip(ui.tip("保留原工作区和筛选条件。Ctrl / Cmd + Q 退出整个应用。"))
                        .on_click(cx.listener(|v, _, w, cx| v.leave_guide(w, cx))),
                )
            })
            .child(div().flex_1())
            .when(
                controls && !reviewing && self.scope_editor.is_none() && self.job.is_none(),
                |bar| bar.child(self.rule_actions(cx)),
            )
            .when(controls && reviewing, |bar| {
                bar.child(
                    ui.ghost("edit")
                        .child(ui.icon(i::ARROW_LEFT, 16.))
                        .child("调整对账")
                        .on_click(cx.listener(|view, _, window, cx| view.edit(window, cx))),
                )
                .child(
                    ui.ghost("reset")
                        .child(ui.icon(i::PLUS, 16.))
                        .child("新建")
                        .on_click(cx.listener(|view, _, _, cx| view.reset(cx))),
                )
                .child(ui.rule())
            })
            .when(controls, |bar| {
                bar.child(
                    ui.ghost("shortcuts")
                        .child(ui.icon(i::KEYBOARD, 17.))
                        .when(!self.compact || !reviewing, |b| b.child("帮助"))
                        .tooltip(ui.tip("操作引导与快捷键   F1"))
                        .on_click(
                            cx.listener(|view, _, w, cx| {
                                view.show_dialog(Dialog::Shortcuts, w, cx)
                            }),
                        ),
                )
                .child(
                    ui.symbol("preferences", i::SLIDERS_HORIZONTAL, "偏好设置")
                        .on_click(cx.listener(|view, _, w, cx| view.open_preferences(w, cx))),
                )
            })
            .when_some(
                self.review.as_ref().filter(|_| controls && reviewing),
                |bar, r| {
                    let can_export = r.comparison.summary.total_differences() > 0
                        || r.comparison.column_scope.is_some();
                    bar.child(
                        ui.primary("export", can_export)
                            .child(
                                ui.icon(i::DOWNLOAD, 16.)
                                    .text_color(ui.paint(if can_export {
                                        ON_GREEN
                                    } else {
                                        MUTED
                                    })),
                            )
                            .child("导出结果")
                            .when(can_export, |b| {
                                b.on_click(cx.listener(|view, _, w, cx| view.open_export(w, cx)))
                            }),
                    )
                },
            )
    }

    fn toast(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ui = self.theme;
        let notice = self.notice.as_ref()?;
        let inner = row()
            .h(px(48.))
            .px(px(15.))
            .gap(px(11.))
            .bg(ui.paint(TIP))
            .text_color(ui.paint(ON_TIP))
            .rounded(px(10.))
            .shadow_md()
            .occlude()
            .child(ui.icon(notice.glyph, 18.).text_color(ui.paint(TIP_LINK)))
            .child(ui.text(compact(&notice.message, 45), 13., ON_TIP))
            .when_some(notice.file.clone(), |d, path| {
                d.child(
                    ui.clickable("reveal")
                        .text_color(ui.paint(TIP_LINK))
                        .text_size(px(13.))
                        .child("显示文件")
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            })
            .child(
                ui.clickable("dismiss-toast")
                    .p(px(3.))
                    .child(ui.icon(i::X, 14.).text_color(ui.paint(ON_TIP)))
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
        if let Some(lesson) = &self.guide.practice {
            if self.smoke.is_some() {
                cx.on_next_frame(window, Self::smoke_frame);
            }
            return col().id("practice").size_full().child(lesson.clone());
        }
        if self.finishing_exit {
            return col()
                .id("finishing-exit")
                .size_full()
                .bg(self.theme.paint(CANVAS))
                .font(self.font.clone())
                .items_center()
                .justify_center()
                .child(self.theme.text("正在清理临时文件…", 14., TEXT));
        }
        self.settings.reduce_motion = self.smoke.is_some()
            || self
                .preferences
                .values
                .get()
                .reduce_motion
                .unwrap_or_else(|| cx.reduce_motion());
        let ui = self.theme;
        let viewport = window.viewport_size();
        let compact_header = viewport.width < px(1020.) || viewport.height < px(705.);
        if self.compact != compact_header
            && let Some(r) = &mut self.review
        {
            let row = r.rows.get(r.selected);
            r.fields.remember(row);
            r.fields.project(r.comparison.headers.len(), row, true);
            if row.is_some() {
                r.scroll
                    .scroll_to_item(r.selected, gpui::ScrollStrategy::Nearest);
            }
        }
        self.compact = compact_header;
        if self.review.is_none() || self.scope_editor.is_some() {
            self.sync_columns();
            self.order_active = self.order_focus.is_focused(window);
        }
        if self.dialog.is_some() {
            if !self.modal_focus.contains_focused(window, cx)
                && !self.rule_scope_focus.is_focused(window)
            {
                self.modal_focus.focus(window, cx);
            }
        } else if window.focused(cx).is_none()
            || self.modal_focus.contains_focused(window, cx)
            || self.query.focus.is_focused(window) && self.lookup_mode().is_none()
            || self.field_query.focus.is_focused(window) && !self.fields_open()
            || (self.scope_editor.is_none()
                && (self.job.is_some() || self.review.is_some() || self.headers().is_empty())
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
        } else if let Some(editor) = &self.scope_editor {
            self.scope_view(editor, cx)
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
            .bg(ui.paint(CANVAS))
            .text_color(ui.paint(INK))
            .text_size(px(14.))
            .font(self.font.clone())
            .capture_any_mouse_down(cx.listener(|view, _, window, cx| {
                if view.dialog.is_none() {
                    view.guide.previous_focus = window.focused(cx);
                }
                view.from_keyboard = false;
                view.scroll_drag = None;
            }))
            .capture_any_mouse_up(cx.listener(|view, _, _, _| view.scroll_drag = None))
            .on_mouse_move(cx.listener(Self::drag_list))
            .on_key_down(cx.listener(Self::key))
            .when(
                self.dialog.is_none()
                    && self.job.is_none()
                    && self.review.is_none()
                    && self.scope_editor.is_none(),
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
            .when(
                self.guide.showing()
                    && self.dialog.is_none()
                    && self.job.is_none()
                    && self.scope_editor.is_none(),
                |root| root.child(self.guide_hint(cx)),
            )
            .when_some(self.toast(cx), |root, toast| root.child(toast))
            .when_some(self.dialog.as_ref(), |root, dialog| {
                root.child(self.dialog_view(dialog, window, cx))
            })
    }
}
