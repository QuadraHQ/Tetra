use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::log;

const NAME_START: &str = "GlobalBasicSettings_";
const NAME_END: &str = ".xml";
const VERSION_WITHOUT_A_FILE: u32 = 13;
const EMPTY: &str = "<roblox version=\"4\">\n<External>null</External>\n<External>nil</External>\n<Item class=\"UserGameSettings\" referent=\"RBX0\">\n<Properties>\n<string name=\"Name\">GameSettings</string>\n</Properties>\n</Item>\n</roblox>\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Token,
    Float,
    Vector,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Token => "token",
            Self::Float => "float",
            Self::Vector => "Vector2",
        }
    }

    fn content(self, value: &str) -> String {
        match self {
            Self::Vector => format!("\n<X>{value}</X>\n<Y>{value}</Y>\n"),
            _ => value.to_owned(),
        }
    }
}

fn with_property(text: &str, kind: Kind, name: &str, value: &str) -> Option<String> {
    let tag = kind.tag();
    let (opening, closing) = (format!("<{tag} name=\"{name}\">"), format!("</{tag}>"));
    let content = kind.content(value);
    let properties = text.find("class=\"UserGameSettings\"")?;
    let end = properties + text[properties..].find("</Properties>")?;
    if let Some(found) = text[properties..end].find(&opening) {
        let start = properties + found + opening.len();
        let length = text[start..end].find(&closing)?;
        return Some(format!("{}{content}{}", &text[..start], &text[start + length..]));
    }
    Some(format!("{}{opening}{content}{closing}\n{}", &text[..end], &text[end..]))
}

fn newest_file(app_data: &Path) -> Option<PathBuf> {
    let files = fs::read_dir(app_data).ok()?.flatten();
    let versioned = files.filter_map(|file| Some((file.file_name().to_str()?.strip_prefix(NAME_START)?.strip_suffix(NAME_END)?.parse::<u32>().ok()?, file.path())));
    versioned.max().map(|(_, path)| path)
}

pub fn file(app_data: &Path) -> PathBuf {
    newest_file(app_data).unwrap_or_else(|| app_data.join(format!("{NAME_START}{VERSION_WITHOUT_A_FILE}{NAME_END}")))
}

pub fn apply(app_data: &Path, chosen: impl Iterator<Item = (Kind, &'static str, &'static str)>) -> Result<()> {
    let chosen: Vec<_> = chosen.collect();
    if chosen.is_empty() {
        return Ok(());
    }
    let file = file(app_data);
    let original = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => EMPTY.to_owned(),
        Err(error) => return Err(error).with_context(|| format!("reading {}", file.display())),
    };
    let mut text = original.clone();
    for (kind, name, value) in &chosen {
        text = with_property(&text, *kind, name, value).context("Roblox's settings file is damaged")?;
    }
    if text != original || !file.exists() {
        fs::create_dir_all(app_data)?;
        let unfinished = file.with_extension("new");
        fs::write(&unfinished, text).and_then(|()| fs::rename(&unfinished, &file)).with_context(|| format!("saving {}", file.display()))?;
    }
    log!("settings: applied {} choices to Roblox's own settings", chosen.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_replaced_or_added_and_nothing_else_changes() {
        let volume = with_property(EMPTY, Kind::Float, "MasterVolume", "0.3").unwrap();
        assert_eq!(volume.replace("<float name=\"MasterVolume\">0.3</float>\n", ""), EMPTY);
        let louder = with_property(&volume, Kind::Float, "MasterVolume", "1").unwrap();
        assert_eq!(louder, volume.replace(">0.3<", ">1<"));
        let vector = with_property(EMPTY, Kind::Vector, "MouseSensitivityFirstPerson", "2").unwrap();
        let slower = with_property(&vector, Kind::Vector, "MouseSensitivityFirstPerson", "0.5").unwrap();
        assert_eq!(slower.matches("<X>0.5</X>\n<Y>0.5</Y>").count(), 1);
        assert!(!slower.contains(">2<"));
        assert!(with_property("<roblox>", Kind::Bool, "ChatVisible", "true").is_none());
    }

    #[test]
    fn a_missing_file_is_created_and_the_newest_is_used() {
        let directory = std::env::temp_dir().join(format!("tetra-user-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let chat = || std::iter::once((Kind::Bool, "ChatVisible", "false"));
        apply(&directory, std::iter::empty()).unwrap();
        assert!(!directory.exists());
        apply(&directory, chat()).unwrap();
        assert!(fs::read_to_string(directory.join("GlobalBasicSettings_13.xml")).unwrap().contains("<bool name=\"ChatVisible\">false</bool>"));
        fs::write(directory.join("GlobalBasicSettings_14.xml"), EMPTY).unwrap();
        fs::write(directory.join("GlobalBasicSettings_9.xml"), EMPTY).unwrap();
        apply(&directory, chat()).unwrap();
        assert!(fs::read_to_string(directory.join("GlobalBasicSettings_14.xml")).unwrap().contains("ChatVisible"));
        fs::write(directory.join("GlobalBasicSettings_14.xml"), "damaged").unwrap();
        assert!(apply(&directory, chat()).is_err());
        assert_eq!(fs::read_to_string(directory.join("GlobalBasicSettings_14.xml")).unwrap(), "damaged");
        fs::remove_dir_all(&directory).unwrap();
    }
}
