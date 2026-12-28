use crate::config::{CardScale, GlassOverride, GlassStyle, GridLayout};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_ACTION: u32 = WM_APP + 20;

#[derive(Debug, Clone)]
pub enum AppAction {
    OpenPopup(String),
    ClosePopup(HWND),
    DestroyPopupNow(HWND),
    AddPaths {
        folder_id: String,
        paths: Vec<PathBuf>,
    },
    PromptAddApp(String),
    PromptAddFile(String),
    PromptRename(String),
    SetFolderGrid {
        folder_id: String,
        grid: GridLayout,
    },
    RemoveItem {
        folder_id: String,
        item_index: usize,
    },
    MoveItemToFolder {
        from_folder: String,
        item_index: usize,
        to_folder: String,
    },
    ReorderItem {
        folder_id: String,
        from_index: usize,
        to_index: usize,
    },
    MoveFolder {
        folder_id: String,
        x: i32,
        y: i32,
    },
    ResizeFolder {
        folder_id: String,
        custom_size: Option<(f32, f32)>,
        grid: GridLayout,
    },
    NewFolder(GridLayout),
    DeleteFolder(String),
    SetScale(CardScale),
    ToggleLock,
    ToggleStartup,
    OpenGlobalSettings,
    OpenFolderOverrideSettings(String),
    ApplyGlobalStyle {
        glass: GlassStyle,
        snap_grid: i32,
    },
    ApplyFolderOverride {
        folder_id: String,
        style_override: Option<GlassOverride>,
    },
    OpenConfigFile,
    Tools(u32),
    DropIcon(String, usize, i32, i32),
    Quit,
}

thread_local! {
    static CONTROLLER_HWND: RefCell<HWND> = RefCell::new(HWND::default());
    static ACTION_QUEUE: RefCell<VecDeque<AppAction>> = const { RefCell::new(VecDeque::new()) };
}

pub fn set_controller_hwnd(hwnd: HWND) {
    CONTROLLER_HWND.with(|c| *c.borrow_mut() = hwnd);
}

pub fn post_action(action: AppAction) {
    // Sliders send complete snapshots. Keep the newest consecutive value for
    // the same target without reordering undo, preview, or other commands.
    let pending = ACTION_QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        let replace = match (q.back(), &action) {
            (Some(AppAction::ApplyGlobalStyle { .. }), AppAction::ApplyGlobalStyle { .. }) => true,
            (
                Some(AppAction::ApplyFolderOverride { folder_id: a, .. }),
                AppAction::ApplyFolderOverride { folder_id: b, .. },
            ) => a == b,
            _ => false,
        };
        if replace {
            q.pop_back();
        }
        q.push_back(action);
        replace
    });
    if pending {
        return;
    }
    CONTROLLER_HWND.with(|c| {
        let hwnd = *c.borrow();
        if !hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_ACTION, WPARAM(0), LPARAM(0));
            }
        }
    });
}

pub fn drain_actions() -> Vec<AppAction> {
    ACTION_QUEUE.with(|q| q.borrow_mut().drain(..).collect())
}

pub fn resume_queue() {
    if ACTION_QUEUE.with(|q| !q.borrow().is_empty()) {
        CONTROLLER_HWND.with(|c| unsafe {
            let _ = PostMessageW(*c.borrow(), WM_APP_ACTION, WPARAM(0), LPARAM(0));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coalesces_only_adjacent_settings_for_the_same_target() {
        let style = |v| AppAction::ApplyGlobalStyle {
            glass: GlassStyle::default(),
            snap_grid: v,
        };
        post_action(style(8));
        post_action(style(16));
        post_action(AppAction::OpenPopup("A".into()));
        post_action(style(24));
        for id in ["A", "A", "B"] {
            post_action(AppAction::ApplyFolderOverride {
                folder_id: id.into(),
                style_override: None,
            });
        }
        let q = drain_actions();
        assert_eq!(q.len(), 5);
        assert!(matches!(
            q[0],
            AppAction::ApplyGlobalStyle { snap_grid: 16, .. }
        ));
        assert!(matches!(q[1], AppAction::OpenPopup(_)));
        assert!(matches!(
            q[2],
            AppAction::ApplyGlobalStyle { snap_grid: 24, .. }
        ));
    }
}
