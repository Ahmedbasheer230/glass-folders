use crate::motion::Motion;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CardScale {
    Small,
    Medium,
    Large,
}

impl Default for CardScale {
    fn default() -> Self {
        Self::Medium
    }
}

impl CardScale {
    pub fn base_unit_dip(self) -> f32 {
        match self {
            Self::Small => 136.0,
            Self::Medium => 168.0,
            Self::Large => 204.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GlassStyle {
    pub motion: Motion,
    pub open_on_click: bool,
    pub rim_color: [u8; 3],
    pub icon_size: u8,
    pub blur_radius: f32,
    pub tint_color: [u8; 3],
    pub tint_opacity: f32,
    pub border_opacity: f32,
    pub corner_radius: f32,
    pub tile_corner_radius: f32,
}

impl Default for GlassStyle {
    fn default() -> Self {
        Self {
            motion: Motion::default(),
            open_on_click: false,
            rim_color: [255; 3],
            icon_size: 79,
            blur_radius: 18.0,
            tint_color: [24, 26, 32],
            tint_opacity: 0.22,
            border_opacity: 0.42,
            corner_radius: 30.0,
            tile_corner_radius: 16.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct GlassOverride {
    pub tint_color: Option<[u8; 3]>,
    pub tint_opacity: Option<f32>,
    pub blur_radius: Option<f32>,
    pub border_opacity: Option<f32>,
    pub corner_radius: Option<f32>,
    pub tile_corner_radius: Option<f32>,
    pub rim_color: Option<[u8; 3]>,
    pub icon_size: Option<u8>,
    pub open_on_click: Option<bool>,
    pub motion: Option<Motion>,
}

impl GlassStyle {
    pub fn with_override(mut self, ov: Option<&GlassOverride>) -> Self {
        if let Some(o) = ov {
            if let Some(v) = o.tint_color {
                self.tint_color = v;
            }
            if let Some(v) = o.tint_opacity {
                self.tint_opacity = v;
            }
            if let Some(v) = o.blur_radius {
                self.blur_radius = v;
            }
            if let Some(v) = o.border_opacity {
                self.border_opacity = v;
            }
            if let Some(v) = o.corner_radius {
                self.corner_radius = v;
            }
            if let Some(v) = o.tile_corner_radius {
                self.tile_corner_radius = v;
            }
            if let Some(v) = o.rim_color {
                self.rim_color = v;
            }
            if let Some(v) = o.icon_size {
                self.icon_size = v;
            }
            if let Some(v) = o.open_on_click {
                self.open_on_click = v;
            }
            if let Some(v) = o.motion {
                self.motion = v;
            }
        }
        self
    }
    fn valid(self) -> bool {
        self.motion.valid()
            && (50..=96).contains(&self.icon_size)
            && (0.0..=100.).contains(&self.blur_radius)
            && [self.corner_radius, self.tile_corner_radius]
                .iter()
                .all(|v| v.is_finite() && *v >= 0.)
            && [self.tint_opacity, self.border_opacity]
                .iter()
                .all(|v| (0.0..=1.).contains(v))
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct GridLayout {
    pub cols: u32,
    pub rows: u32,
}

impl GridLayout {
    pub const TWO_BY_TWO: Self = Self { cols: 2, rows: 2 };
    pub const THREE_BY_THREE: Self = Self { cols: 3, rows: 3 };
    pub const TWO_BY_FOUR: Self = Self { cols: 4, rows: 2 };
    pub const FOUR_BY_TWO: Self = Self { cols: 2, rows: 4 };
}

impl Default for GridLayout {
    fn default() -> Self {
        Self::THREE_BY_THREE
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum FolderItemTarget {
    FilePath(PathBuf),
    AppUserModelId(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderItem {
    pub id: String,
    pub label: String,
    pub target: FolderItemTarget,
}

impl FolderItem {
    pub fn from_path(path: PathBuf) -> Self {
        let label = clean_display_name(&path);
        Self {
            id: Uuid::new_v4().to_string(),
            label,
            target: FolderItemTarget::FilePath(path),
        }
    }

    pub fn from_aumid(label: impl Into<String>, aumid: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            label: label.into(),
            target: FolderItemTarget::AppUserModelId(aumid.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FolderConfig {
    #[serde(default)]
    pub directory: Option<PathBuf>,
    pub id: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub grid: GridLayout,
    #[serde(default)]
    pub custom_size: Option<(f32, f32)>,
    #[serde(default)]
    pub style_override: Option<GlassOverride>,
    #[serde(default)]
    pub items: Vec<FolderItem>,
}

impl FolderConfig {
    pub fn new(title: impl Into<String>, x: i32, y: i32, grid: GridLayout) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            directory: None,
            title: title.into(),
            x,
            y,
            grid,
            custom_size: None,
            style_override: None,
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppConfig {
    #[serde(default)]
    pub auto_hide: bool,
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub workspaces: std::collections::BTreeMap<String, Vec<FolderConfig>>,
    #[serde(default)]
    pub scale: CardScale,
    #[serde(default = "default_snap_grid")]
    pub snap_grid: i32,
    #[serde(default)]
    pub lock_positions: bool,
    #[serde(default)]
    pub glass: GlassStyle,
    pub folders: Vec<FolderConfig>,
}

fn default_snap_grid() -> i32 {
    16
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut quick = FolderConfig::new("Quick Apps", 80, 80, GridLayout::TWO_BY_TWO);
        quick.items.push(FolderItem::from_aumid(
            "Settings",
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        ));
        quick.items.push(FolderItem::from_aumid(
            "Calculator",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        ));
        quick.items.push(FolderItem::from_path(PathBuf::from(
            r"C:\Windows\explorer.exe",
        )));
        quick.items.push(FolderItem::from_path(PathBuf::from(
            r"C:\Windows\System32\notepad.exe",
        )));

        let mut essentials = FolderConfig::new("Essentials", 304, 80, GridLayout::THREE_BY_THREE);
        essentials.items.push(FolderItem::from_aumid(
            "Photos",
            "Microsoft.Windows.Photos_8wekyb3d8bbwe!App",
        ));
        essentials.items.push(FolderItem::from_aumid(
            "Clock",
            "Microsoft.WindowsAlarms_8wekyb3d8bbwe!App",
        ));
        essentials.items.push(FolderItem::from_aumid(
            "Paint",
            "Microsoft.Paint_8wekyb3d8bbwe!App",
        ));
        essentials.items.push(FolderItem::from_aumid(
            "Store",
            "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
        ));
        essentials.items.push(FolderItem::from_path(PathBuf::from(
            r"C:\Windows\System32\cmd.exe",
        )));
        essentials.items.push(FolderItem::from_path(PathBuf::from(
            r"C:\Windows\System32\taskmgr.exe",
        )));

        Self {
            auto_hide: false,
            active: String::new(),
            workspaces: Default::default(),
            scale: CardScale::Medium,
            snap_grid: default_snap_grid(),
            lock_positions: false,
            glass: GlassStyle::default(),
            folders: vec![quick, essentials],
        }
    }
}

pub fn clean_display_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());

    for ext in [".lnk", ".url", ".exe", ".LNK", ".URL", ".EXE"] {
        if let Some(stripped) = raw.strip_suffix(ext) {
            if !stripped.is_empty() {
                return stripped.to_string();
            }
        }
    }
    raw
}

pub fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let portable = dir.join("config.toml");
            if portable.exists() || portable.with_extension("toml.bak").exists() {
                return portable;
            }
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("GlassFolders")
        .join("config.toml")
}

impl FolderConfig {
    pub fn add(&mut self, item: FolderItem) -> bool {
        if self.directory.is_some()
            || self.items.iter().any(|i| match (&i.target, &item.target) {
                (FolderItemTarget::FilePath(a), FolderItemTarget::FilePath(b)) => {
                    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
                }
                (a, b) => a == b,
            })
        {
            return false;
        }
        self.items.push(item);
        true
    }
    pub fn refresh(&mut self) -> bool {
        let Some(dir) = &self.directory else {
            return false;
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        let mut paths: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                !p.file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case("desktop.ini"))
            })
            .collect();
        paths.sort();
        if paths
            .iter()
            .map(|p| FolderItemTarget::FilePath(p.clone()))
            .eq(self.items.iter().map(|i| i.target.clone()))
        {
            return false;
        }
        self.items = paths.into_iter().map(FolderItem::from_path).collect();
        true
    }
}
impl AppConfig {
    pub fn switch(&mut self, name: String) {
        if name == self.active {
            return;
        }
        let next = self.workspaces.remove(&name).unwrap_or_default();
        let old = std::mem::replace(&mut self.active, name);
        self.workspaces
            .insert(old, std::mem::replace(&mut self.folders, next));
    }
    pub fn validate(&self) -> bool {
        self.glass.valid()
            && !self.workspaces.contains_key(&self.active)
            && (1..=1024).contains(&self.snap_grid)
            && [&self.folders]
                .into_iter()
                .chain(self.workspaces.values())
                .all(|folders| {
                    let mut ids = std::collections::HashSet::new();
                    folders.iter().all(|f| {
                        self.glass.with_override(f.style_override.as_ref()).valid()
                            && ids.insert(&f.id)
                            && (1..=32).contains(&f.grid.rows)
                            && (1..=32).contains(&f.grid.cols)
                            && f.x.abs_diff(0) < 1000000
                            && f.y.abs_diff(0) < 1000000
                            && f.custom_size.map_or(true, |(x, y)| {
                                (68.0..=920.0).contains(&x) && (60.0..=680.0).contains(&y)
                            })
                    })
                })
    }
}
pub fn load_from_path(path: &Path) -> std::io::Result<AppConfig> {
    let cfg: AppConfig =
        toml::from_str(&fs::read_to_string(path)?).map_err(std::io::Error::other)?;
    if !cfg.validate() {
        return Err(std::io::Error::other("Invalid layout"));
    }
    Ok(cfg)
}
pub fn save_to_path(config: &AppConfig, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut clean = config.clone();
    for f in clean
        .folders
        .iter_mut()
        .chain(clean.workspaces.values_mut().flatten())
    {
        if f.directory.is_some() {
            f.items.clear();
        }
    }
    let serialized = toml::to_string_pretty(&clean).map_err(std::io::Error::other)?;
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let result = (|| {
        use std::io::Write;
        let mut file = fs::File::create_new(&tmp)?;
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if path.exists() && load_from_path(path).is_ok() {
            fs::copy(path, path.with_extension("toml.bak"))?;
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn load_or_init() -> std::io::Result<(AppConfig, PathBuf)> {
    let path = config_path();
    let backup = path.with_extension("toml.bak");
    if !path.try_exists()? && !backup.try_exists()? {
        let cfg = AppConfig::default();
        save_to_path(&cfg, &path)?;
        return Ok((cfg, path));
    }
    match load_from_path(&path) {
        Ok(cfg) => Ok((cfg, path)),
        Err(_) => {
            if path.try_exists()? {
                fs::copy(
                    &path,
                    path.with_extension(format!("{}.invalid", Uuid::new_v4())),
                )?;
            }
            let cfg = load_from_path(&backup)?;
            save_to_path(&cfg, &path)?;
            crate::notice("Recovered your last backup. Any unreadable layout was preserved beside the configuration.");
            Ok((cfg, path))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_config_serialization() {
        let mut cfg = AppConfig::default();
        cfg.scale = CardScale::Large;
        cfg.lock_positions = true;
        cfg.folders[0].style_override = Some(GlassOverride {
            tint_color: Some([10, 40, 80]),
            tint_opacity: Some(0.55),
            motion: Some(Motion {
                open_ms: 410,
                ..Default::default()
            }),
            ..Default::default()
        });

        let text = toml::to_string_pretty(&cfg).expect("serialize");
        let parsed: AppConfig = toml::from_str(&text).expect("deserialize");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn legacy_tint_inherits_motion_and_invalid_workspace_is_rejected() {
        let mut cfg: AppConfig =
            toml::from_str("folders = []\n[glass]\ntint_color = [12,22,32]").unwrap();
        let ov: GlassOverride = toml::from_str("tint_opacity = 0.4").unwrap();
        cfg.glass.motion.open_ms = 360;
        let style = cfg.glass.with_override(Some(&ov));
        assert_eq!(style.motion.open_ms, 360);
        assert_eq!(style.tint_color, [12, 22, 32]);
        assert_eq!(style.tint_opacity, 0.4);
        cfg.folders
            .push(FolderConfig::new("Home", 0, 0, GridLayout::default()));
        cfg.folders[0].style_override = Some(GlassOverride {
            motion: Some(Motion {
                strength: 101,
                ..Default::default()
            }),
            ..ov
        });
        cfg.switch("Work".into());
        assert!(!cfg.validate());
    }
    #[test]
    fn refuses_corrupt_config() {
        let tmp = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::write(&tmp, "bad = [").unwrap();
        assert!(load_from_path(&tmp).is_err());
        fs::remove_file(tmp).unwrap();
    }
    #[test]
    fn switch_preserves_layout() {
        let mut a = AppConfig::default();
        let before = a.folders.clone();
        a.switch("Work".into());
        assert!(a.folders.is_empty());
        a.switch(String::new());
        assert_eq!(a.folders, before);
    }
    #[test]
    fn ignore_duplicate() {
        let mut a = AppConfig::default();
        assert!(!a.folders[0].add(FolderItem::from_path(r"C:\WINDOWS\Explorer.exe".into())));
    }
    #[test]
    fn backup_preserved() {
        let p = std::env::temp_dir().join(format!("{}.toml", Uuid::new_v4()));
        let mut a = AppConfig::default();
        save_to_path(&a, &p).unwrap();
        a.switch("Work".into());
        save_to_path(&a, &p).unwrap();
        assert_eq!(load_from_path(&p).unwrap(), a);
        assert_eq!(
            load_from_path(&p.with_extension("toml.bak"))
                .unwrap()
                .folders
                .len(),
            2
        );
        fs::remove_file(&p).unwrap();
        fs::remove_file(p.with_extension("toml.bak")).unwrap();
    }
    #[test]
    fn reject_incomplete_layout() {
        assert!(toml::from_str::<AppConfig>("").is_err());
        assert!(toml::from_str::<AppConfig>("unrelated=true").is_err());
        let mut c = AppConfig::default();
        c.folders[0].grid.rows = 0;
        assert!(!c.validate());
    }
    #[test]
    fn smart_folder_tracks_directory_without_persisting_files() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let p = dir.join("Example.txt");
        fs::write(&p, "Example").unwrap();
        let mut c = AppConfig::default();
        let f = &mut c.folders[0];
        f.directory = Some(dir.clone());
        assert!(f.refresh());
        assert_eq!(f.items.len(), 1);
        assert!(!f.refresh());
        let cfg = dir.join("layout.toml");
        save_to_path(&c, &cfg).unwrap();
        assert!(load_from_path(&cfg).unwrap().folders[0].items.is_empty());
        fs::remove_file(cfg).unwrap();
        fs::remove_file(p).unwrap();
        assert!(c.folders[0].refresh());
        assert!(c.folders[0].items.is_empty());
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn atomic_save_and_reload() {
        let tmp = std::env::temp_dir().join(format!("glass_save_{}.toml", Uuid::new_v4()));
        let mut cfg = AppConfig::default();
        cfg.folders[0].title = "Work Tools".into();
        save_to_path(&cfg, &tmp).unwrap();
        let loaded = load_from_path(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);
        assert_eq!(loaded.folders[0].title, "Work Tools");
    }

    #[test]
    fn clean_display_name_strips_extensions() {
        assert_eq!(clean_display_name(Path::new(r"C:\Apps\Code.lnk")), "Code");
        assert_eq!(
            clean_display_name(Path::new(r"C:\Windows\notepad.exe")),
            "notepad"
        );
        assert_eq!(
            clean_display_name(Path::new(r"C:\Users\pc\Notes.txt")),
            "Notes.txt"
        );
        assert_eq!(
            clean_display_name(Path::new(r"C:\Projects\MyFolder")),
            "MyFolder"
        );
    }
}
