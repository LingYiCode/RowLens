#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = rowlens::desktop::run() {
        eprintln!("{error:#}");
        if std::env::args_os().any(|arg| arg == "--smoke-test") {
            std::process::exit(1);
        }
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("行鉴 RowLens")
            .set_description(format!("{error:#}"))
            .show();
        std::process::exit(1);
    }
}
