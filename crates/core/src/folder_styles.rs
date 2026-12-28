//! Pure rules for folder names and `desktop.ini` files used by Folder styles.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    Obsidian,
    #[default]
    CrimsonInk,
    SmokedGlass,
    EmberGold,
}

impl Look {
    pub const ALL: &'static [Look] = &[Look::Obsidian, Look::CrimsonInk, Look::SmokedGlass, Look::EmberGold];

    pub fn icon_file(self) -> &'static str {
        match self {
            Look::Obsidian => "Obsidian.ico",
            Look::CrimsonInk => "Crimson-Ink.ico",
            Look::SmokedGlass => "Smoked-Glass.ico",
            Look::EmberGold => "Ember-Gold.ico",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Look::Obsidian => "Obsidian",
            Look::CrimsonInk => "Crimson Ink",
            Look::SmokedGlass => "Smoked Glass",
            Look::EmberGold => "Ember Gold",
        }
    }
}

/// Picks the appearance saved for a folder name.
pub fn look_for(name: &str, important: &[String], important_look: Look, other_look: Look) -> Look {
    if important.iter().any(|n| n.to_lowercase() == name.to_lowercase()) {
        important_look
    } else {
        other_look
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub important_look: Look,
    pub other_look: Look,
    pub important: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, important_look: Look::CrimsonInk, other_look: Look::Obsidian, important: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    InvalidCharacter,
    Reserved,
    TooLong,
}

/// Returns a trimmed, valid single Windows directory name.
pub fn validate_name(name: &str) -> Result<String, NameError> {
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() || name == "." || name == ".." {
        return Err(NameError::Empty);
    }
    if name.chars().any(|c| c <= '\u{1f}' || "<>:\"/\\|?*".contains(c)) || name.ends_with(' ') {
        return Err(NameError::InvalidCharacter);
    }
    if name.encode_utf16().count() > 255 {
        return Err(NameError::TooLong);
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches([' ', '.']).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
        || ["COM", "LPT"].iter().any(|prefix| stem.strip_prefix(prefix).is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")));
    if reserved {
        return Err(NameError::Reserved);
    }
    Ok(name.to_owned())
}

/// The marker keeps ownership detectable for both the original script and Smooth-created files.
pub fn desktop_ini(icon: &str) -> String {
    format!("[.ShellClassInfo]\r\n; Smooth FolderStyles\r\nIconResource={icon},0\r\n")
}

pub fn is_folder_styles_ini(text: &str) -> bool {
    text.lines().any(|line| line.trim().eq_ignore_ascii_case("; Smooth FolderStyles"))
        || text.lines().any(|line| line.split_once('=').is_some_and(|(key, value)| key.trim().eq_ignore_ascii_case("IconResource") && value.to_ascii_lowercase().contains("folderstyles")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_unicode_and_spaces_but_only_one_name() {
        assert_eq!(validate_name("  Łódź Archive  ").unwrap(), "Łódź Archive");
        assert_eq!(validate_name("研究資料").unwrap(), "研究資料");
        for bad in ["", "  ", ".", "..", "a/b", "a\\b", "bad:name", "bad*name"] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(validate_name("New folder... ").unwrap(), "New folder");
    }

    #[test]
    fn rejects_reserved_names_and_long_components() {
        for bad in ["CON", "nul.txt", "AUX.log", "COM1", "LPT9.pdf", "CONIN$", "CONOUT$"] {
            assert_eq!(validate_name(bad), Err(NameError::Reserved), "{bad}");
        }
        assert_eq!(validate_name(&"x".repeat(256)), Err(NameError::TooLong));
    }

    #[test]
    fn writes_a_unicode_desktop_ini_and_recognizes_script_files() {
        assert_eq!(
            desktop_ini(r"C:\Users\Łucja\AppData\Local\Smooth\folder-icons\Crimson-Ink.ico"),
            "[.ShellClassInfo]\r\n; Smooth FolderStyles\r\nIconResource=C:\\Users\\Łucja\\AppData\\Local\\Smooth\\folder-icons\\Crimson-Ink.ico,0\r\n"
        );
        assert!(is_folder_styles_ini("[.ShellClassInfo]\nIconResource=C:\\FolderStyles\\Obsidian.ico,0"));
        assert!(is_folder_styles_ini("; Smooth FolderStyles\nIconResource=C:\\Smooth\\folder-icons\\Obsidian.ico,0"));
        assert!(!is_folder_styles_ini("; FolderStyles only in this comment\nIconResource=C:\\other.ico,0"));
        assert!(!is_folder_styles_ini("[.ShellClassInfo]\nIconResource=C:\\other.ico,0"));
    }

    #[test]
    fn defaults_are_off_with_requested_looks() {
        let settings = Settings::default();
        assert!(!settings.enabled);
        assert_eq!(settings.important_look, Look::CrimsonInk);
        assert_eq!(settings.other_look, Look::Obsidian);
    }

    #[test]
    fn saved_importance_selects_the_matching_look() {
        let important = vec!["Projects".to_string()];
        assert_eq!(look_for("projects", &important, Look::CrimsonInk, Look::Obsidian), Look::CrimsonInk);
        assert_eq!(look_for("Downloads", &important, Look::CrimsonInk, Look::Obsidian), Look::Obsidian);
    }
}
