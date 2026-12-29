//! Resource IDs match packaging/icons.rc. GPUI also uses ID 1 for the window class.
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ptr::{null, null_mut};
use tray_icon::{Icon, TrayIcon};
use windows_sys::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        Graphics::Gdi::{COLOR_WINDOW, GetSysColor},
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

fn light_taskbar() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: both output buffers are local and the API receives their exact sizes.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        ) != 0
            && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
        {
            let [r, g, b, _] = GetSysColor(COLOR_WINDOW).to_le_bytes();
            return 2 * r as u32 + 5 * g as u32 + b as u32 > 8 * 128;
        }
        // The shell can use a different theme from the app.
        let mut light = 0u32;
        let mut len = size_of::<u32>() as u32;
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut light).cast(),
            &mut len,
        );
        result == ERROR_SUCCESS && light != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct TrayAppearance {
    resource: u16,
    pixels: u32,
}

impl TrayAppearance {
    pub(super) fn current() -> Self {
        // The taskbar may be on a different monitor from the manager.
        let pixels = unsafe {
            let bar = FindWindowW(w!("Shell_TrayWnd"), null());
            let dpi = if bar.is_null() {
                GetDpiForSystem()
            } else {
                GetDpiForWindow(bar)
            };
            GetSystemMetricsForDpi(SM_CXSMICON, dpi.max(96)).max(16) as u32
        };
        Self {
            resource: if light_taskbar() { 2 } else { 3 },
            pixels,
        }
    }

    pub(super) fn load(self) -> anyhow::Result<Icon> {
        Ok(Icon::from_resource(
            self.resource,
            Some((self.pixels, self.pixels)),
        )?)
    }

    // Reuse the manager's existing tray health check even when its window is hidden.
    pub(super) fn refresh(&mut self, tray: &TrayIcon) {
        let next = Self::current();
        if next != *self
            && let Ok(icon) = next.load()
            && tray.set_icon(Some(icon)).is_ok()
        {
            *self = next;
        }
    }
}

#[derive(Default)]
pub(super) struct WindowIcons {
    dpi: u32,
    handles: [HICON; 2],
}

impl WindowIcons {
    pub(super) fn update(&mut self, window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(win) = handle.as_raw() else {
            return;
        };
        let hwnd = win.hwnd.get() as _;
        // SAFETY: the GPUI window is live on this thread. Load private handles
        // because LR_SHARED can return a cached image for a different DPI.
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            if dpi == self.dpi || dpi == 0 {
                return;
            }
            let module = GetModuleHandleW(null());
            if module.is_null() {
                return;
            }
            for (slot, (kind, metric)) in self
                .handles
                .iter_mut()
                .zip([(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)])
            {
                let size = GetSystemMetricsForDpi(metric, dpi);
                let icon = LoadImageW(
                    module,
                    std::ptr::without_provenance(1),
                    IMAGE_ICON,
                    size,
                    size,
                    0,
                );
                if !icon.is_null() {
                    SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
                    if !slot.is_null() {
                        DestroyIcon(*slot);
                    }
                    *slot = icon;
                }
            }
            self.dpi = dpi;
        }
    }
}

impl Drop for WindowIcons {
    fn drop(&mut self) {
        for icon in self.handles {
            if !icon.is_null() {
                // SAFETY: only handles owned by this window's observer are released.
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}
