use super::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn notice(msg: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(msg),
            w!("Glass Folders"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}
pub fn confirm(msg: &str) -> bool {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(msg),
            w!("Glass Folders"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

impl AppController {
    pub fn rebuild(&mut self) {
        settings_window::dismiss();
        if let Some(p) = self.popup.take() {
            p.close();
        }
        for (_, f) in self.folders.drain() {
            f.destroy();
        }
        self.spawn_all_folders();
        self.edit_all();
    }
    pub fn edit_all(&self) {
        for f in self.folders.values() {
            f.edit(self.edit, self.config.lock_positions);
        }
    }
    pub fn tick(&mut self) {
        if self
            .last_style
            .is_some_and(|t| t.elapsed().as_millis() >= 750)
        {
            self.last_style = None;
            self.save();
        }
        unsafe {
            let fg = GetForegroundWindow();
            let mut class = [0u16; 128];
            let n = GetClassNameW(fg, &mut class);
            let name = String::from_utf16_lossy(&class[..n as usize]);
            let mut pt = Default::default();
            let _ = GetCursorPos(&mut pt);
            let fade = self.config.auto_hide
                && !self.edit
                && self.popup.is_none()
                && !matches!(name.as_str(), "WorkerW" | "Progman" | "Shell_TrayWnd")
                && !name.starts_with("GlassFolders");
            for f in self.folders.values() {
                let rc = f.rect();
                f.fade(
                    fade && !(rc.left <= pt.x
                        && pt.x < rc.right
                        && rc.top <= pt.y
                        && pt.y < rc.bottom),
                );
            }
        }
        if let Some(job) = self.scan.as_ref() {
            if job.is_finished() {
                let mut changed = false;
                if let Ok(results) = self.scan.take().unwrap().join() {
                    for result in results {
                        if let Some(f) = self
                            .config
                            .folders
                            .iter_mut()
                            .find(|f| f.id == result.id && f.directory == result.directory)
                        {
                            f.items = result.items;
                            changed = true;
                        }
                    }
                }
                if changed {
                    self.sync_all_windows()
                }
            }
        } else if self.last_scan.elapsed().as_secs() >= 5 {
            self.last_scan = std::time::Instant::now();
            let list: Vec<_> = self
                .config
                .folders
                .iter()
                .filter(|f| f.directory.is_some())
                .cloned()
                .collect();
            if !list.is_empty() {
                self.scan = Some(std::thread::spawn(move || {
                    list.into_iter()
                        .filter_map(|mut f| f.refresh().then_some(f))
                        .collect()
                }));
            }
        }
    }
    pub fn tools(&mut self, id: u32) {
        let owner = self.controller_hwnd;
        match id {
            2000 => {
                let items: Vec<_> = self
                    .config
                    .folders
                    .iter()
                    .flat_map(|f| f.items.iter().map(move |i| (f, i)))
                    .collect();
                let entries = items
                    .iter()
                    .enumerate()
                    .map(|(n, (f, i))| app_picker::InstalledApp {
                        name: format!("{}     ·     {}", i.label, f.title),
                        aumid: n.to_string(),
                    })
                    .collect();
                if let Some(a) = app_picker::pick_apps(owner, entries, true) {
                    if let Ok(n) = a.aumid.parse::<usize>() {
                        icons::launch_target(&items[n].1.target);
                    }
                }
                return;
            }
            2001 => {
                if let Some(c) = self.undo.pop() {
                    self.config = c;
                } else {
                    notice("No more changes to undo.");
                    return;
                }
            }
            2002 => {
                let Some(name) = app_picker::prompt_name(owner, "", true) else {
                    return;
                };
                let name = name.trim().to_owned();
                if name.is_empty()
                    || name.eq_ignore_ascii_case("Default")
                    || self
                        .config
                        .workspaces
                        .keys()
                        .chain([&self.config.active])
                        .any(|s| s.eq_ignore_ascii_case(&name))
                {
                    notice("Choose a unique workspace name.");
                    return;
                }
                self.config.switch(name);
            }
            2003 => {
                if let Some(dir) =
                    app_picker::pick_source(owner, true, w!("Export layouts to this directory"))
                {
                    let p = dir.join(format!(
                        "GlassFolders-{}.toml",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis()
                    ));
                    match save_to_path(&self.config, &p) {
                        Ok(()) => notice(&format!("Saved {}", p.display())),
                        Err(e) => notice(&e.to_string()),
                    }
                }
                return;
            }
            2004 => {
                let Some(p) = app_picker::pick_source(
                    owner,
                    false,
                    w!("Import a trusted Glass Folders TOML layout"),
                ) else {
                    return;
                };
                match config::load_from_path(&p) {
                    Ok(c) => {
                        if !confirm("Replace all workspaces with this layout? Only import trusted files. You can undo this change."){return}
                        self.config = c
                    }
                    Err(e) => {
                        notice(&format!("Cannot import layout. {e}"));
                        return;
                    }
                }
            }
            2005 => {
                self.edit = !self.edit;
                self.edit_all();
                return;
            }
            2006 => {
                self.config.auto_hide = !self.config.auto_hide;
                self.save();
                return;
            }
            2007 => {
                let Some(p) =
                    app_picker::pick_source(owner, true, w!("Choose a directory to mirror"))
                else {
                    return;
                };
                let mut folder = FolderConfig::new(
                    config::clean_display_name(&p),
                    120,
                    120,
                    GridLayout::default(),
                );
                folder.x += 32 * self.config.folders.len() as i32;
                folder.y = folder.x;
                folder.directory = Some(p);
                self.config.folders.push(folder);
            }
            2101.. => {
                let Some(name) = self
                    .config
                    .workspaces
                    .keys()
                    .nth((id - 2101) as usize)
                    .cloned()
                else {
                    return;
                };
                self.config.switch(name);
            }
            _ => return,
        }
        self.last_scan = std::time::Instant::now() - std::time::Duration::from_secs(6);
        self.rebuild();
        self.save();
    }
}
