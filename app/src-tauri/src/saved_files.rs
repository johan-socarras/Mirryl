//! Where Mirryl saves the files the person asks for: copies of an app's APK,
//! the apps lists of "Export apps", and the mirror window's diagnostic
//! reports. Documents\Mirryl unless the person picks another folder in
//! Settings.
//!
//! The choice lives in `save-folder.json` in the app's data folder, beside
//! theme.json and keybindings.json: preferences go in that folder and nowhere
//! else (decided 2026-09-26, so nobody has to remember two places).
//!
//! The folder Mirryl writes into is always one called "Mirryl": the one picked
//! if it already has that name, a "Mirryl" inside it otherwise. That is a
//! safety rule, not taste. Removing a phone can delete the folder named after
//! it ("also delete its saved files"); with Documents itself as the root, a
//! phone called "Work" would take the person's own Documents\Work with it.
//! Inside a folder that is Mirryl's, the only thing that can match is Mirryl's.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "save-folder.json";
const FOLDER_NAME: &str = "Mirryl";

#[derive(Serialize, Deserialize, Default)]
struct SaveFolderPref {
    /// The folder Mirryl writes into, already ending in "Mirryl". Absent or
    /// empty: the default.
    #[serde(default)]
    folder: String,
}

/// What Settings shows.
#[derive(Serialize)]
pub struct SaveFolder {
    pub folder: String,
    pub is_default: bool,
}

/// Mirryl inside the person's real Documents folder: the one the system says,
/// not "<home>\Documents". OneDrive moves Documents to
/// `%USERPROFILE%\OneDrive\Documents` (and a Spanish Ubuntu calls it
/// ~/Documentos); building the path by hand saved into a folder Explorer does
/// not show as Documents (error 56, 2026-12-05). `dirs` asks Windows
/// (SHGetKnownFolderPath) and reads user-dirs.dirs on Linux; the hand-built
/// path is only the fallback when neither answers.
pub fn default_root() -> Option<PathBuf> {
    documents_dir().map(|documents| documents.join(FOLDER_NAME))
}

#[cfg(any(windows, target_os = "linux"))]
fn documents_dir() -> Option<PathBuf> {
    dirs::document_dir().or_else(home_documents)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn documents_dir() -> Option<PathBuf> {
    home_documents()
}

fn home_documents() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join("Documents"))
}

fn pref_path() -> Option<PathBuf> {
    super::roaming_app_dir().map(|dir| dir.join(FILE_NAME))
}

fn read_pref() -> SaveFolderPref {
    pref_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The folder chosen in Settings, if there is one that is still usable: an
/// absolute path that exists as a folder or can be made into one. A drive
/// that was unplugged falls back to the default instead of failing a save.
fn chosen_root() -> Option<PathBuf> {
    let pref = read_pref();
    let path = PathBuf::from(pref.folder.trim());
    if pref.folder.trim().is_empty() || !path.is_absolute() {
        return None;
    }
    if path.is_dir() || std::fs::create_dir_all(&path).is_ok() {
        Some(path)
    } else {
        None
    }
}

/// The folder every save goes under. Not created here: each save creates
/// the subfolder it needs.
pub fn root() -> Option<PathBuf> {
    chosen_root().or_else(default_root)
}

/// The folder Mirryl writes into for a folder the person picked (pure).
pub fn mirryl_folder_in(picked: &Path) -> PathBuf {
    let already = picked
        .file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case(FOLDER_NAME))
        .unwrap_or(false);
    if already {
        picked.to_path_buf()
    } else {
        picked.join(FOLDER_NAME)
    }
}

pub fn current() -> SaveFolder {
    let chosen = chosen_root();
    let folder = chosen.clone().or_else(default_root).unwrap_or_default();
    SaveFolder {
        folder: folder.display().to_string(),
        is_default: chosen.is_none(),
    }
}

/// Saves the choice: `Some(picked)` for a folder the person picked (turned
/// into its Mirryl folder), `None` to go back to the default. Files already
/// saved stay where they are.
pub fn set(picked: Option<&Path>) -> Result<SaveFolder, String> {
    let path = pref_path().ok_or_else(|| "Could not find Mirryl's settings folder.".to_owned())?;
    let folder = match picked {
        Some(picked) => {
            if !picked.is_absolute() || !picked.is_dir() {
                return Err(format!("{} is not a folder.", picked.display()));
            }
            let target = mirryl_folder_in(picked);
            std::fs::create_dir_all(&target)
                .map_err(|e| format!("Could not create {}: {e}", target.display()))?;
            target.display().to_string()
        }
        None => String::new(),
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&SaveFolderPref { folder }).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("Could not save the setting: {e}"))?;
    Ok(current())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_folder_gets_its_own_mirryl_folder() {
        let picked = Path::new("/home/someone/Documents");
        assert_eq!(mirryl_folder_in(picked), Path::new("/home/someone/Documents/Mirryl"));
    }

    #[test]
    fn a_folder_already_called_mirryl_is_used_as_is() {
        assert_eq!(mirryl_folder_in(Path::new("/data/Mirryl")), Path::new("/data/Mirryl"));
        assert_eq!(mirryl_folder_in(Path::new("/data/mirryl")), Path::new("/data/mirryl"));
        assert_eq!(mirryl_folder_in(Path::new("/data/Mirryl-old")), Path::new("/data/Mirryl-old/Mirryl"));
    }

    #[test]
    fn the_default_is_mirryl_in_the_systems_documents_folder() {
        if let Some(root) = default_root() {
            assert!(root.ends_with("Mirryl"));
            #[cfg(any(windows, target_os = "linux"))]
            if let Some(documents) = dirs::document_dir() {
                assert_eq!(root.parent(), Some(documents.as_path()));
            }
        }
    }
}
