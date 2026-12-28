use crate::config::CardScale;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW, SetForegroundWindow,
    TrackPopupMenu, IDI_APPLICATION, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 10;

pub const TRAY_NEW_2X2: u32 = 1001;
pub const TRAY_NEW_3X3: u32 = 1002;
pub const TRAY_NEW_2X4: u32 = 1003;
pub const TRAY_SCALE_SMALL: u32 = 1010;
pub const TRAY_SCALE_MEDIUM: u32 = 1011;
pub const TRAY_SCALE_LARGE: u32 = 1012;
pub const TRAY_SETTINGS: u32 = 1020;
pub const TRAY_LOCK: u32 = 1021;
pub const TRAY_STARTUP: u32 = 1022;
pub const TRAY_OPEN_CONFIG: u32 = 1023;
pub const TRAY_EXIT: u32 = 1099;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("GlassFolders");

pub struct TrayIcon {
    hwnd: HWND,
    uid: u32,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Option<Self> {
        unsafe {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                ..Default::default()
            };
            let tip: Vec<u16> = "Glass Folders".encode_utf16().collect();
            for (i, ch) in tip.iter().enumerate().take(nid.szTip.len() - 1) {
                nid.szTip[i] = *ch;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                Some(Self { hwnd, uid: 1 })
            } else {
                None
            }
        }
    }

    pub fn show_menu(
        &self,
        lock_positions: bool,
        scale: CardScale,
        cfg: &crate::config::AppConfig,
        edit: bool,
    ) -> u32 {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            let Ok(new_sub) = CreatePopupMenu() else {
                let _ = DestroyMenu(menu);
                return 0;
            };
            let _ = AppendMenuW(new_sub, MF_STRING, TRAY_NEW_2X2 as usize, w!("2×2 Folder"));
            let _ = AppendMenuW(new_sub, MF_STRING, TRAY_NEW_3X3 as usize, w!("3×3 Folder"));
            let _ = AppendMenuW(
                new_sub,
                MF_STRING,
                TRAY_NEW_2X4 as usize,
                w!("2×4 Wide Folder"),
            );

            let Ok(scale_sub) = CreatePopupMenu() else {
                let _ = DestroyMenu(new_sub);
                let _ = DestroyMenu(menu);
                return 0;
            };
            let _ = AppendMenuW(
                scale_sub,
                MF_STRING
                    | if scale == CardScale::Small {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                TRAY_SCALE_SMALL as usize,
                w!("Small"),
            );
            let _ = AppendMenuW(
                scale_sub,
                MF_STRING
                    | if scale == CardScale::Medium {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                TRAY_SCALE_MEDIUM as usize,
                w!("Medium"),
            );
            let _ = AppendMenuW(
                scale_sub,
                MF_STRING
                    | if scale == CardScale::Large {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                TRAY_SCALE_LARGE as usize,
                w!("Large"),
            );

            let _ = AppendMenuW(
                menu,
                MF_STRING,
                2000,
                w!("Search shortcuts…\tCtrl+Alt+Space"),
            );
            let _ = AppendMenuW(menu, MF_STRING, 2001, w!("Undo change\tCtrl+Alt+Z"));
            if let Ok(sub) = CreatePopupMenu() {
                for (i, name) in std::iter::once(&cfg.active)
                    .chain(cfg.workspaces.keys())
                    .enumerate()
                {
                    let title = HSTRING::from(if name.is_empty() {
                        "Default".to_string()
                    } else {
                        name.replace('&', "&&")
                    });
                    let _ = AppendMenuW(
                        sub,
                        MF_STRING | if i == 0 { MF_CHECKED } else { MF_UNCHECKED },
                        2100 + i,
                        PCWSTR(title.as_ptr()),
                    );
                }
                let _ = AppendMenuW(sub, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(sub, MF_STRING, 2002, w!("New workspace…"));
                let _ = AppendMenuW(sub, MF_STRING, 2003, w!("Export all layouts…"));
                let _ = AppendMenuW(sub, MF_STRING, 2004, w!("Import layouts…"));
                let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Workspaces"));
            }
            let _ = AppendMenuW(
                menu,
                MF_STRING | if edit { MF_CHECKED } else { MF_UNCHECKED },
                2005,
                w!("Edit all folders"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING
                    | if cfg.auto_hide {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                2006,
                w!("Fade when desktop is inactive"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(new_sub, MF_STRING, 2007, w!("Smart folder from directory…"));
            let _ = AppendMenuW(menu, MF_POPUP, new_sub.0 as usize, w!("New Folder"));
            let _ = AppendMenuW(menu, MF_POPUP, scale_sub.0 as usize, w!("Card Size"));
            let _ = AppendMenuW(menu, MF_STRING, TRAY_SETTINGS as usize, w!("Settings…"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(
                menu,
                MF_STRING
                    | if lock_positions {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                TRAY_LOCK as usize,
                w!("Lock Folder Positions"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING
                    | if is_startup_enabled() {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
                TRAY_STARTUP as usize,
                w!("Start with Windows"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                TRAY_OPEN_CONFIG as usize,
                w!("Open Config File"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                TRAY_EXIT as usize,
                w!("Exit Glass Folders"),
            );

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            cmd.0 as u32
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: self.uid,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let exists = RegQueryValueExW(hkey, RUN_VALUE, None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_startup_enabled(enable: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_WRITE, &mut hkey).is_err() {
            return;
        }
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = HSTRING::from(cmd)
                    .as_wide()
                    .iter()
                    .copied()
                    .chain(std::iter::once(0))
                    .collect();
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                let _ = RegSetValueExW(hkey, RUN_VALUE, 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, RUN_VALUE);
        }
        let _ = RegCloseKey(hkey);
    }
}
