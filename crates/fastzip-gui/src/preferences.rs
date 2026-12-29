use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

const MOST_RECENT_ARCHIVES: usize = 6;
const FOLDER_NAME: &str = "fastzip";
const FILE_NAME: &str = "desktop.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub appearance: Appearance,
    pub open_folder_after_extracting: bool,
    pub restore_modification_times: bool,
    pub recent_archives: Vec<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            open_folder_after_extracting: true,
            restore_modification_times: false,
            recent_archives: Vec::new(),
        }
    }
}

impl Preferences {
    pub fn remember(&mut self, archive: &Path) {
        let can_be_saved = archive.to_str().is_some();
        if !can_be_saved {
            return;
        }
        self.forget(archive);
        self.recent_archives.insert(0, archive.to_path_buf());
        self.recent_archives.truncate(MOST_RECENT_ARCHIVES);
    }

    pub fn forget(&mut self, archive: &Path) {
        self.recent_archives.retain(|recent| recent != archive);
    }
}

pub struct Store {
    file: Option<PathBuf>,
}

impl Store {
    pub fn for_user() -> Self {
        Self {
            file: dirs::config_dir().map(|folder| folder.join(FOLDER_NAME).join(FILE_NAME)),
        }
    }

    #[cfg(test)]
    pub fn in_file(file: Option<PathBuf>) -> Self {
        Self { file }
    }

    pub fn load(&self) -> Preferences {
        self.saved().unwrap_or_default()
    }

    pub fn saved(&self) -> Option<Preferences> {
        self.file
            .as_ref()
            .and_then(|file| fs::read(file).ok())
            .and_then(|json| serde_json::from_slice(&json).ok())
    }

    pub fn save(&self, preferences: &Preferences) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let unfinished = file.with_extension("tmp");
        fs::write(&unfinished, serde_json::to_vec_pretty(preferences)?)?;
        fs::rename(unfinished, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_archives_are_unique_and_newest_first() {
        let mut preferences = Preferences::default();
        for index in 0..10 {
            preferences.remember(Path::new(&format!("{index}.zip")));
        }
        preferences.remember(Path::new("7.zip"));
        assert_eq!(preferences.recent_archives.len(), MOST_RECENT_ARCHIVES);
        assert_eq!(preferences.recent_archives[0], Path::new("7.zip"));
        assert_eq!(preferences.recent_archives[1], Path::new("9.zip"));
    }

    #[cfg(windows)]
    #[test]
    fn an_archive_whose_name_cannot_be_saved_does_not_block_saving() {
        use std::os::windows::ffi::OsStringExt;
        const UNPAIRED_SURROGATE: u16 = 0xD800;
        let folder = tempfile::tempdir().unwrap();
        let store = Store::in_file(Some(folder.path().join(FILE_NAME)));
        let mut preferences = Preferences::default();
        let name = std::ffi::OsString::from_wide(&[UNPAIRED_SURROGATE]);
        preferences.remember(Path::new(&name));
        store.save(&preferences).unwrap();
    }

    #[test]
    fn preferences_survive_a_restart_and_damage() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new").join(FILE_NAME);
        let store = Store::in_file(Some(file.clone()));
        let mut preferences = store.load();
        assert_eq!(preferences, Preferences::default());
        preferences.appearance = Appearance::Dark;
        preferences.remember(Path::new("a.zip"));
        store.save(&preferences).unwrap();
        assert_eq!(store.load(), preferences);
        fs::write(file, "{").unwrap();
        assert_eq!(store.load(), Preferences::default());
    }
}
