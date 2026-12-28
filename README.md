# Glass Folders 2.1

Organize Windows 11 desktop shortcuts in translucent cards. Glass Folders uses Rust, Direct2D, Direct3D 11 and Windows Composition.

## Start here

Download the [Windows 11 x64 ZIP](https://github.com/Ahmedbasheer230/glass-folders/releases/download/v2.1.0/Glass-Folders-2.1.0-Win64.zip) from [Releases](https://github.com/Ahmedbasheer230/glass-folders/releases). Extract it to a permanent writable location, exit any older instance from the notification area and run glass-folders.exe. The executable is unsigned. No installer is required.

Open the tray icon to create a folder, open Settings, switch workspaces or exit. If the icon is hidden, look in the taskbar overflow menu. If you move the app after enabling startup, toggle Start with Windows off and on in the new location.

## Everyday controls

| Action | Control |
| --- | --- |
| Open a shortcut | Click its icon in the popup or on the desktop with Launch shortcut selected |
| Move a shortcut | Drag it to another ordinary card, or use Move to Folder |
| Add shortcuts | Drop files on a card, or use its right-click menu |
| Rename a card | Double-click the title |
| Move a card | Drag its background or title. Nearby edges snap into alignment |
| Resize | Long press or choose Resize Folder, then drag the highlighted edges |
| Rearrange the whole desktop | Toggle Edit all folders in the tray, then toggle it off when done |
| See all items | Click the overflow tile or use Open Folder Popup |
| Browse a popup | Wheel to page, arrows to select, Home or End to jump, Enter to open, Esc to close |
| Reorder | Drag within a popup |
| Search the current workspace | Ctrl+Alt+Space, type a name, then use arrows and Enter |
| Undo | Ctrl+Alt+Z restores up to 20 changes in this session |

Search and Undo also appear in the tray menu if another application uses the shortcut.

## Settings

Choose **Settings** in the system tray to change defaults. Right-click a card and choose **Folder Settings** to customize that folder. Changes appear on the desktop immediately. **Try folder** opens the actual folder, so clicking a shortcut there will launch it. In global settings, this button uses the first folder that inherits global motion and is hidden when none does.

| Tab | Controls |
| --- | --- |
| Glass | Blur, tint opacity, border intensity, card and tile corners, icon size, tint and border colors. Snap grid is global. |
| Themes | Crystal, Frosted, Smoky, Lagoon, Orchid, Rose, Forest, Ember and Midnight. Each sets both colors, opacity, blur and border intensity. |
| Motion | Smooth, Spring, Glide, Fade or Off. Adjust opening time (80–700 ms), closing time (60–500 ms) and strength (0–100%). |

**Smooth** expands from the card. **Spring** settles with a small rebound. **Glide** lifts from the bottom edge. **Fade** changes opacity only, so strength has no effect. **Off** skips the popup transition. The default is Smooth with 280 ms to open, 160 ms to close and 65% strength. Disabling animation effects in Windows also turns off popup transitions.

Choose **Motion → Open folder** to browse before launching an app with a single click on a desktop icon. **Launch shortcut** keeps the original direct-launch behavior. Dragging still moves icons.

A local edit only overrides that property, with effect, timing and strength saved together. **Use global** clears the folder's overrides. **Reset all** restores the global appearance, motion, click behavior and snap grid. It preserves folders and their overrides. Use the tray for card scale, position locking, fading and startup. Use a card's right-click menu for grid layout and resizing.

Use Tab or Shift+Tab to move between controls, Space to select a button and Left or Right to adjust a slider. Done, Enter and Esc close the panel with changes applied. Ctrl+Alt+Z undoes a recent change.

Cards sample the wallpaper on their own monitor for title contrast and tint. The renderer assumes a filled wallpaper. Span, tiled, slideshow and live wallpapers can differ from the sampled image. Optional fading dims cards while an application is active and restores them on hover.

## Workspaces and smart folders

New workspaces start empty. Each holds its own cards, sizes, positions and shortcuts. Global style and behavior are shared. Switch back to Default to see your original cards.

New Folder > Smart folder from directory mirrors the top level of a directory. It refreshes in the background about every five seconds. Edit the files in Explorer. Removing a card leaves the directory and files intact. An unavailable directory may show the previous listing until it reconnects.

## Backups and upgrades

Use Workspaces > Export all layouts to save a dated TOML file. Import replaces all workspaces after confirmation. Only import trusted files. Layouts contain local paths and launch targets. They do not contain copies of your documents or programs.

The normal layout is stored in %APPDATA%\GlassFolders\config.toml. A valid config.toml beside the executable takes precedence for portable use. Copy that file along with the executable when upgrading portable installations. Existing 0.1.0 layouts with a folders list load directly. Save a separate copy before downgrading, as older versions do not preserve inactive workspaces.

A successful save keeps the previous valid layout as config.toml.bak. If loading fails, Glass Folders preserves the unreadable file with an .invalid suffix and tries the backup. If neither file is usable, restore a known good layout before restarting.

## Build and test

For a native build, use Rust with the Windows x64 MSVC toolchain, Visual Studio C++ build tools and Windows SDK. The published 2.1.0 binary was cross-compiled with Rust 1.91.1 and MinGW-w64 for x86_64-pc-windows-gnu.

    cargo build --locked --release
    cargo test --locked
    cargo test --locked desktop_smoke -- --ignored

The last command requires an interactive desktop and GPU. It briefly opens temporary test cards, a popup and the appearance panel, using an isolated layout.


## Manual checks on Windows 11

1. Open a folder near a screen edge. Try each effect and use Esc during opening. Quickly switch to another folder and confirm it stays open.
2. Change one folder to Lagoon, change the global theme to Ember, then choose Use global on the local folder. Check that the colors match after restarting.
3. Try both single-click modes, drag a shortcut, and check that double-clicking the title still renames the card.
4. Turn off Windows animation effects and check for instant popup opening and closing. Restore your preferred setting afterwards.

Forked from [Ahmed-Maged-Mohamed/glass-folders](https://github.com/Ahmed-Maged-Mohamed/glass-folders) at e65690d.
