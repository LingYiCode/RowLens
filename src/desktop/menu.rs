//! Native macOS menu commands and the standard window shortcuts on every OS.
use gpui::{
    App, Context, Div, KeyBinding, Menu, MenuItem, Stateful, SystemMenuType, actions, prelude::*,
};

use super::{Desk, dialogs::Dialog};

actions!(
    rowlens,
    [
        Quit,
        Close,
        StartGuide,
        Preferences,
        ReadLeft,
        ReadRight,
        LoadRule,
        SaveRule,
        Help,
        Minimize,
        Hide,
        HideOthers,
        ShowAll
    ]
);

pub(super) fn install(cx: &mut App) {
    let mac = cfg!(target_os = "macos");
    cx.bind_keys([
        KeyBinding::new(if mac { "cmd-w" } else { "ctrl-w" }, Close, None),
        KeyBinding::new(if mac { "cmd-q" } else { "ctrl-q" }, Quit, None),
    ]);
    if !mac {
        return;
    }
    cx.bind_keys([
        KeyBinding::new("cmd-,", Preferences, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
    ]);
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.set_menus([
        Menu::new("RowLens").items([
            MenuItem::action("设置…", Preferences),
            MenuItem::separator(),
            MenuItem::os_submenu("服务", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("隐藏行鉴", Hide),
            MenuItem::action("隐藏其他应用", HideOthers),
            MenuItem::action("全部显示", ShowAll),
            MenuItem::separator(),
            MenuItem::action("退出行鉴", Quit),
        ]),
        Menu::new("文件").items([
            MenuItem::action("载入对账规则…", LoadRule),
            MenuItem::action("保存对账规则…", SaveRule),
            MenuItem::separator(),
            MenuItem::action("原表读取格式…", ReadLeft),
            MenuItem::action("新表读取格式…", ReadRight),
        ]),
        Menu::new("窗口").items([
            MenuItem::action("最小化", Minimize),
            MenuItem::action("关闭窗口", Close),
        ]),
        Menu::new("帮助").items([
            MenuItem::action("操作引导", StartGuide),
            MenuItem::action("快捷键", Help),
        ]),
    ]);
}

pub(super) fn listen(root: Stateful<Div>, cx: &mut Context<Desk>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &Quit, window, cx| {
        if this.may_close(window, cx) {
            cx.quit();
        }
    }))
    .on_action(cx.listener(|this, _: &Close, window, cx| {
        if this.guide.is_practice() {
            this.leave_guide(window, cx);
        } else if this.job.as_ref().is_some_and(|job| job.long_task()) {
            this.may_close(window, cx);
        } else if this.dialog.is_some() {
            this.dismiss(window, cx);
        } else if this.scope_editor.is_some() {
            this.scope_back(window, cx);
        } else if this.fields_open() && !this.query.focus.is_focused(window) && !this.native_dialog
        {
            this.close_fields(window, cx);
        } else if this.lookup_mode().is_some() && !this.native_dialog {
            this.close_lookup(window, cx);
        } else if this.may_close(window, cx) {
            window.remove_window();
        }
    }))
    .on_action(cx.listener(|_, _: &Minimize, window, _| window.minimize_window()))
    .on_action(cx.listener(|this, _: &StartGuide, window, cx| this.start_guide(window, cx)))
    .on_action(cx.listener(|this, _: &ReadLeft, window, cx| this.read_settings(0, window, cx)))
    .on_action(cx.listener(|this, _: &ReadRight, window, cx| this.read_settings(1, window, cx)))
    .on_action(cx.listener(|this, _: &LoadRule, window, cx| this.choose_rule(window, cx)))
    .on_action(cx.listener(|this, _: &SaveRule, window, cx| this.offer_save_rule(window, cx)))
    .on_action(cx.listener(|this, _: &Preferences, window, cx| {
        if this.dialog.is_none() {
            this.open_preferences(window, cx);
        }
    }))
    .on_action(cx.listener(|this, _: &Help, window, cx| {
        if this.dialog.is_none() {
            this.show_dialog(Dialog::Shortcuts, window, cx);
        }
    }))
}
