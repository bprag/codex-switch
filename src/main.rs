#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod ui;

use codex_switch::{platform, service};
use switch_core::Fault;

fn run() -> switch_core::Result<()> {
    let mut args = std::env::args().skip(1);
    let arg = args.next();
    let _guard = platform::exclusive()?;
    #[cfg(target_os = "macos")]
    if arg.as_deref() == Some("--cleanup-manager-data") {
        service::cleanup_for_uninstall()?;
        println!("Codex Switch 本地清理完成。");
        return Ok(());
    }
    let parent = platform::parent()?;
    let preview = cfg!(debug_assertions) && arg.as_deref() == Some("--preview");
    #[cfg(debug_assertions)]
    let temp = if preview {
        Some(service::preview()?)
    } else {
        None
    };
    #[cfg(debug_assertions)]
    let parent = temp
        .as_ref()
        .map(|dir| dir.path().to_owned())
        .unwrap_or(parent);
    if !preview && arg.is_some() {
        return Err(Fault::BadInput);
    }
    ui::run(parent, preview);
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!(
            "{}",
            if e == Fault::InProgress {
                "管理器已在运行或无法获得独占锁，请检查系统托盘。"
            } else {
                e.message()
            }
        );
        std::process::exit(1);
    }
}
