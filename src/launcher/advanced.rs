use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value};

pub(super) struct TextSetting {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    check: fn(&str) -> Result<()>,
}

pub(super) const TEXT_SETTINGS: [TextSetting; 5] = [
    TextSetting { key: "launch_wrapper", label: "launch wrapper", help: "programs that start roblox, like gamescope -f --", check: |text| check_wrapper(&split_words(text)?) },
    TextSetting { key: "environment", label: "environment variables", help: "name=value pairs with spaces between them", check: |text| parse_environment(text).map(drop) },
    TextSetting { key: "fast_flags", label: "fast flags", help: "name=value pairs with spaces between them. wrong ones can break roblox", check: |text| parse_fast_flags(text).map(drop) },
    TextSetting { key: "cursor_file", label: "custom cursor", help: "a .png file, used when cursor is set to custom under mods", check: |text| check_file(text, &["png"]) },
    TextSetting { key: "font_file", label: "custom font", help: "a .ttf or .otf file, used when font is set to custom under mods", check: |text| check_file(text, &["ttf", "otf"]) },
];

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Advanced(Vec<(&'static str, String)>);

fn split_words(text: &str) -> Result<Vec<String>> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match (letter, quote) {
            ('\\', None | Some('"')) => word.get_or_insert_default().push(letters.next().context("nothing follows the last \\")?),
            (letter, Some(open)) if letter == open => quote = None,
            ('\'' | '"', None) => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            (letter, None) if letter.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    ensure!(quote.is_none(), "a quote is not closed");
    words.extend(word);
    Ok(words)
}

fn parse_pairs(text: &str) -> Result<Vec<(String, String)>> {
    let pair = |word: String| word.split_once('=').map(|(name, value)| (name.to_owned(), value.to_owned())).with_context(|| format!("{word} is missing its =value"));
    split_words(text)?.into_iter().map(pair).collect()
}

fn parse_environment(text: &str) -> Result<Vec<(String, String)>> {
    let pairs = parse_pairs(text)?;
    for (name, _) in &pairs {
        let valid = name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_') && !name.starts_with(|letter: char| letter.is_ascii_digit());
        ensure!(valid && !name.is_empty(), "{name} is not a variable name");
    }
    Ok(pairs)
}

fn parse_fast_flags(text: &str) -> Result<Vec<(String, String)>> {
    let pairs = parse_pairs(text)?;
    for (name, _) in &pairs {
        ensure!(crate::settings::is_flag_name(name), "{name} is not a roblox flag name");
    }
    Ok(pairs)
}

fn check_wrapper(words: &[String]) -> Result<()> {
    let Some(program) = words.first() else { return Ok(()) };
    let found = if program.contains('/') { Path::new(program).is_file() } else { super::process::find_program(program).is_some() };
    ensure!(found, "{program} is not installed");
    Ok(())
}

fn check_file(text: &str, extensions: &[&str]) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    let path = super::typed_path(text);
    let matches = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extensions.contains(&extension.to_ascii_lowercase().as_str()));
    if !path.is_file() || !matches {
        bail!("that is not a .{} file", extensions.join(" or ."));
    }
    Ok(())
}

fn path() -> PathBuf {
    super::settings::config_dir().join("advanced.json")
}

impl Advanced {
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::load_from(&path()).unwrap_or_else(|error| {
            crate::log!("settings: {error:#}");
            Self::default()
        })
    }

    fn load_from(path: &Path) -> Result<Self> {
        let contents = match fs::read(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        };
        let stored: Value = serde_json::from_slice(&contents).with_context(|| format!("reading {}", path.display()))?;
        Ok(Self(TEXT_SETTINGS.iter().filter_map(|setting| Some((setting.key, stored[setting.key].as_str()?.to_owned()))).collect()))
    }

    pub(super) fn text(&self, key: &str) -> &str {
        self.0.iter().find(|(stored, _)| *stored == key).map_or("", |(_, text)| text)
    }

    pub(super) fn set(&mut self, setting: &TextSetting, text: &str) -> Result<()> {
        let text = text.trim();
        (setting.check)(text)?;
        let mut changed = if cfg!(test) { self.clone() } else { Self::load_from(&path())? };
        changed.0.retain(|(key, _)| *key != setting.key);
        changed.0.push((setting.key, text.to_owned()));
        let stored: Map<String, Value> = changed.0.iter().map(|(key, text)| ((*key).to_owned(), Value::from(text.as_str()))).collect();
        super::settings::replace_file(&path(), &Value::Object(stored).to_string())?;
        *self = changed;
        Ok(())
    }

    pub fn launch_wrapper(&self) -> Result<Vec<String>> {
        let words = split_words(self.text("launch_wrapper"))?;
        check_wrapper(&words).context("the launch wrapper cannot be used")?;
        Ok(words)
    }

    pub fn environment(&self) -> Vec<(String, String)> {
        parse_environment(self.text("environment")).unwrap_or_default()
    }

    pub fn fast_flags(&self) -> Vec<(String, String)> {
        parse_fast_flags(self.text("fast_flags")).unwrap_or_default()
    }

    pub fn file(&self, key: &str) -> PathBuf {
        super::typed_path(self.text(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_keep_their_quotes_and_spaces() {
        assert_eq!(split_words(r#" gamescope  -f "a b" 'c "d"' e\ f "" "#).unwrap(), ["gamescope", "-f", "a b", "c \"d\"", "e f", ""]);
        assert!(split_words("'open").is_err() && split_words("end\\").is_err());
    }

    #[test]
    fn mistakes_are_refused_before_they_are_saved() {
        assert_eq!(parse_environment("DRI_PRIME=1 NAME='a b'").unwrap(), [("DRI_PRIME".into(), "1".into()), ("NAME".into(), "a b".into())]);
        assert_eq!(parse_fast_flags("FFlagExample=True").unwrap().len(), 1);
        for (key, text) in [("environment", "DRI_PRIME"), ("environment", "1A=2"), ("fast_flags", "Example=1"), ("launch_wrapper", "/no/such/program -f"), ("cursor_file", "/no/such.png"), ("font_file", "/etc/hostname")] {
            let setting = TEXT_SETTINGS.iter().find(|setting| setting.key == key).unwrap();
            assert!((setting.check)(text).is_err(), "{text}");
            assert!((setting.check)("").is_ok());
        }
    }
}
