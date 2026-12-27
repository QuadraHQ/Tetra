use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::launcher::{Advanced, Settings};
use crate::log;

const CONTENT: &str = "content";
const CURSOR: &str = "textures/Cursors/KeyboardMouse/ArrowCursor.png";
const FAR_CURSOR: &str = "textures/Cursors/KeyboardMouse/ArrowFarCursor.png";
const FAMILIES: &str = "fonts/families";
const FONT: &str = "fonts/TetraFont.ttf";
const FONT_ASSET: &str = "rbxasset://fonts/TetraFont.ttf";
const REMOVED_MARK: &str = "_Delete";
const README_NAME: &str = "README.txt";
const DEEPEST_FOLDER: usize = 32;
const README: &str = "Files here replace Roblox's own content files.\nFor example: textures/Cursors/KeyboardMouse/ArrowCursor.png\nName a file like sky_Delete.png to remove Roblox's sky.png.\n";

macro_rules! cursor {
    ($name:literal) => {
        (include_bytes!(concat!("../data/mods/cursors/", $name, "/ArrowCursor.png")), include_bytes!(concat!("../data/mods/cursors/", $name, "/ArrowFarCursor.png")))
    };
}

const CURSOR_STYLES: [(&[u8], &[u8]); 9] = [
    cursor!("2006"),
    cursor!("2013"),
    cursor!("purple_cross"),
    cursor!("dot"),
    cursor!("modern"),
    cursor!("dark"),
    cursor!("neon"),
    cursor!("crosshair"),
    cursor!("ring"),
];

const FONTS: [&[u8]; 6] = [
    include_bytes!("../data/mods/fonts/comic_neue/Font.ttf"),
    include_bytes!("../data/mods/fonts/press_start/Font.ttf"),
    include_bytes!("../data/mods/fonts/bangers/Font.ttf"),
    include_bytes!("../data/mods/fonts/vt323/Font.ttf"),
    include_bytes!("../data/mods/fonts/patrick_hand/Font.ttf"),
    include_bytes!("../data/mods/fonts/atkinson_hyperlegible/Font.ttf"),
];

#[cfg(test)]
pub fn cursor_exists(style: usize) -> bool {
    style <= CURSOR_STYLES.len()
}

#[cfg(test)]
pub fn font_exists(style: usize) -> bool {
    style <= FONTS.len()
}

enum Change {
    Write(PathBuf, Vec<u8>),
    Link(PathBuf, PathBuf),
    Remove(PathBuf),
}

pub fn folder() -> PathBuf {
    crate::directories::config_home().join(crate::directories::NAME).join("mods")
}

pub fn create_folder() -> Result<()> {
    let folder = folder();
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let readme = folder.join(README_NAME);
    if !readme.exists() {
        fs::write(readme, README)?;
    }
    Ok(())
}

fn custom_file(advanced: &Advanced, key: &str) -> Result<Vec<u8>> {
    let path = advanced.file(key);
    fs::read(&path).with_context(|| format!("reading the custom file {}", path.display()))
}

fn cursor_changes(near: Vec<u8>, far: Vec<u8>) -> [Change; 2] {
    [Change::Write(CURSOR.into(), near), Change::Write(FAR_CURSOR.into(), far)]
}

fn with_font(family: &[u8]) -> Option<Vec<u8>> {
    let mut description: serde_json::Value = serde_json::from_slice(family).ok()?;
    for face in description["faces"].as_array_mut()? {
        face["assetId"] = FONT_ASSET.into();
    }
    serde_json::to_vec(&description).ok()
}

fn font_changes(content: &Path, font: Vec<u8>) -> Result<Vec<Change>> {
    let mut changes = vec![Change::Write(FONT.into(), font)];
    for family in fs::read_dir(content.join(FAMILIES)).context("finding Roblox's fonts")? {
        let family = family?;
        if let Some(changed) = with_font(&fs::read(family.path())?) {
            changes.push(Change::Write(Path::new(FAMILIES).join(family.file_name()), changed));
        }
    }
    Ok(changes)
}

fn folder_changes(folder: &Path, inside: &Path, changes: &mut Vec<Change>) -> io::Result<()> {
    if inside.components().count() > DEEPEST_FOLDER {
        return Err(io::Error::other("the folders go too deep; a link may lead back to itself"));
    }
    for entry in fs::read_dir(folder.join(inside))? {
        let entry = entry?;
        let name = inside.join(entry.file_name());
        if entry.path().is_dir() {
            folder_changes(folder, &name, changes)?;
        } else if name != Path::new(README_NAME) {
            changes.push(match without_removed_mark(&name) {
                Some(removed) => Change::Remove(removed),
                None => Change::Link(name, entry.path()),
            });
        }
    }
    Ok(())
}

fn without_removed_mark(name: &Path) -> Option<PathBuf> {
    let stem = name.file_stem()?.to_str()?.strip_suffix(REMOVED_MARK)?;
    let removed = name.with_file_name(stem);
    Some(match name.extension() {
        Some(extension) => removed.with_added_extension(extension),
        None => removed,
    })
}

fn chosen_changes(content: &Path, settings: Settings, advanced: &Advanced) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    if let Some(style) = settings.cursor_style() {
        changes.extend(match CURSOR_STYLES.get(style) {
            Some((near, far)) => cursor_changes(near.to_vec(), far.to_vec()),
            None => custom_file(advanced, "cursor_file").map(|image| cursor_changes(image.clone(), image))?,
        });
    }
    if let Some(style) = settings.font_style() {
        let font = FONTS.get(style).map_or_else(|| custom_file(advanced, "font_file"), |font| Ok(font.to_vec()))?;
        changes.extend(font_changes(content, font)?);
    }
    if settings.mods_folder && folder().is_dir() {
        folder_changes(&folder(), Path::new(""), &mut changes).with_context(|| format!("reading {}", folder().display()))?;
    }
    Ok(changes)
}

fn link_tree(original: &Path, copy: &Path) -> io::Result<()> {
    fs::create_dir_all(copy)?;
    for entry in fs::read_dir(original)? {
        let entry = entry?;
        let target = copy.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            link_tree(&entry.path(), &target)?;
        } else {
            symlink(entry.path(), target)?;
        }
    }
    Ok(())
}

fn make_room(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn apply(content: &Path, changes: &[Change]) -> Result<()> {
    for change in changes {
        let (Change::Write(name, _) | Change::Link(name, _) | Change::Remove(name)) = change;
        let path = content.join(name);
        make_room(&path)
            .and_then(|()| match change {
                Change::Write(_, bytes) => fs::write(&path, bytes),
                Change::Link(_, source) => symlink(source, &path),
                Change::Remove(_) => Ok(()),
            })
            .with_context(|| format!("replacing {}", name.display()))?;
    }
    Ok(())
}

fn remove_copies_of_closed_runs(copies: &Path) {
    for copy in fs::read_dir(copies).into_iter().flatten().flatten() {
        if !Path::new("/proc").join(copy.file_name()).exists() {
            let _ = fs::remove_dir_all(copy.path());
        }
    }
}

fn modded_copy(assets: &Path, copies: &Path, changes: &[Change]) -> Result<PathBuf> {
    let copy = copies.join(std::process::id().to_string());
    if copy.exists() {
        fs::remove_dir_all(&copy)?;
    }
    link_tree(assets, &copy).with_context(|| format!("creating {}", copy.display()))?;
    apply(&copy.join(CONTENT), changes)?;
    Ok(copy)
}

pub fn assets_with_mods(assets: PathBuf) -> PathBuf {
    let copies = crate::settings::cache_dir().join("modded");
    remove_copies_of_closed_runs(&copies);
    let modded = assets.canonicalize().map_err(anyhow::Error::from).and_then(|assets| {
        let changes = chosen_changes(&assets.join(CONTENT), crate::launcher::live(), &Advanced::load())?;
        if changes.is_empty() {
            return Ok(None);
        }
        let copy = modded_copy(&assets, &copies, &changes)?;
        log!("mods: changed {} of Roblox's files", changes.len());
        Ok(Some(copy))
    });
    match modded {
        Ok(copy) => copy.unwrap_or(assets),
        Err(error) => {
            log!("mods: warning: starting without mods ({error:#})");
            assets
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_change_the_copy_and_never_the_original() {
        let root = std::env::temp_dir().join(format!("tetra-mods-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let family = r#"{"name":"A","faces":[{"weight":400,"assetId":"rbxasset://fonts/a.ttf"}]}"#;
        write("assets/content/fonts/families/A.json", family);
        write("assets/content/fonts/a.ttf", "original font");
        write("assets/content/textures/a.png", "original a");
        write("assets/content/textures/b.v2.png", "original b");
        write("assets/content/textures/c.png", "original c");
        write("assets/ExtraContent/d", "original d");
        write("mods/textures/a.png", "my a");
        write("mods/textures/b.v2_Delete.png", "");
        write("mods/added/e.txt", "my e");
        write("mods/README.txt", README);

        let mut changes = font_changes(&root.join("assets/content"), b"my font".to_vec()).unwrap();
        folder_changes(&root.join("mods"), Path::new(""), &mut changes).unwrap();
        let copy = modded_copy(&root.join("assets"), &root.join("copies"), &changes).unwrap();

        let read = |name: &str| fs::read_to_string(copy.join(name)).ok();
        assert_eq!(read("content/textures/a.png").unwrap(), "my a");
        assert_eq!(read("content/textures/b.v2.png"), None);
        assert_eq!(read("content/textures/c.png").unwrap(), "original c");
        assert_eq!(read("content/added/e.txt").unwrap(), "my e");
        assert_eq!(read("content/fonts/TetraFont.ttf").unwrap(), "my font");
        assert_eq!(read("ExtraContent/d").unwrap(), "original d");
        assert!(!copy.join("content/README.txt").exists());
        let changed_family = read("content/fonts/families/A.json").unwrap();
        assert!(changed_family.contains(FONT_ASSET) && changed_family.contains("400"));

        fs::create_dir_all(root.join("copies/not-running")).unwrap();
        remove_copies_of_closed_runs(&root.join("copies"));
        assert!(!root.join("copies/not-running").exists() && copy.exists());
        fs::remove_dir_all(&copy).unwrap();
        assert_eq!(fs::read_to_string(root.join("assets/content/textures/a.png")).unwrap(), "original a");
        assert_eq!(fs::read_to_string(root.join("assets/content/fonts/families/A.json")).unwrap(), family);
        assert_eq!(fs::read_to_string(root.join("mods/textures/a.png")).unwrap(), "my a");
        fs::remove_dir_all(&root).unwrap();
    }
}
