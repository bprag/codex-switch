use anyhow::Context;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSBitmapImageRep, NSCellImagePosition, NSImage};
use objc2_foundation::{NSData, NSSize};
use tray_icon::TrayIcon;

pub(super) fn install_status(tray: &TrayIcon) -> anyhow::Result<()> {
    let mtm = MainThreadMarker::new().context("status item requires the main thread")?;
    let button = tray
        .ns_status_item()
        .and_then(|item| item.button(mtm))
        .context("missing status button")?;
    // AppKit chooses the representation when the menu bar changes screens.
    let size = NSSize::new(18., 18.);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    for png in [
        include_bytes!("../../assets/icons/macos/StatusTemplate.png").as_slice(),
        include_bytes!("../../assets/icons/macos/StatusTemplate@2x.png").as_slice(),
    ] {
        let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(png))
            .context("invalid menu bar PNG")?;
        rep.setSize(size);
        image.addRepresentation(&rep);
    }
    image.setTemplate(true);
    button.setImage(Some(&image));
    button.setImagePosition(NSCellImagePosition::ImageOnly);
    // tray-icon also resizes its click target when the tooltip is installed.
    tray.set_tooltip(Some("Codex Switch"))?;
    Ok(())
}

// The signed .app gets its Dock icon from CFBundleIconFile. Support cargo run too.
#[cfg(debug_assertions)]
pub(super) fn debug_dock() {
    if objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .is_none()
        && let Some(mtm) = MainThreadMarker::new()
        && let Some(image) = NSImage::initWithData(
            NSImage::alloc(),
            &NSData::with_bytes(include_bytes!("../../assets/icons/macos/AppIcon.icns")),
        )
    {
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        // SAFETY: AppKit is running on the main thread and the image is non-null.
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}
