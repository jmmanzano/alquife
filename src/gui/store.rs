//! Skins on disk.

use std::path::{Path, PathBuf};

use super::skin::Skin;

/// Classic skin that, if the user has it, lends the pieces that others lack
pub const BASE_SKIN: &str = "base-2.91.wsz";

pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// File names of the installed skins
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.folder).into_iter().flatten().flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| is_skin(Path::new(name)))
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    pub fn load(&self, name: &str, base: Option<&Skin>) -> Result<Skin, String> {
        // The name comes from the config: it must not lead out of the folder
        let name = Path::new(name).file_name().ok_or("Invalid skin name")?;
        read(&self.folder.join(name), base)
    }

    /// Copy a skin into the folder, if it is valid. Returns the name it gets.
    pub fn install(&self, source: &Path, base: Option<&Skin>) -> Result<String, String> {
        if !is_skin(source) {
            return Err("Only .wsz and .zip skins are supported".into());
        }
        let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
        Skin::from_wsz(&bytes, base).map_err(|e| e.to_string())?;
        let stem = source.file_stem().and_then(|s| s.to_str()).ok_or("Invalid file name")?;
        let name = (1..).map(|n| if n == 1 { format!("{stem}.wsz") } else { format!("{stem} ({n}).wsz") })
            // Another skin with the same name is never replaced
            .find(|name| std::fs::read(self.folder.join(name)).map_or(true, |existing| existing == bytes))
            .ok_or("Invalid file name")?;
        self.write(&name, &bytes)?;
        Ok(name)
    }

    /// Show the folder in the file manager
    pub fn open_folder(&self) -> Result<(), String> {
        let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::process::Command::new(program).arg(&self.folder).spawn())
            // Collected in the background, so that no finished process is left behind
            .map(|mut child| { std::thread::spawn(move || child.wait()); })
            .map_err(|e| format!("Could not open {}: {e}", self.folder.display()))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::fs::write(self.folder.join(name), bytes))
            .map_err(|e| format!("Could not save the skin: {e}"))
    }
}

fn is_skin(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wsz") || e.eq_ignore_ascii_case("zip"))
}

pub fn read(path: &Path, base: Option<&Skin>) -> Result<Skin, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    Skin::from_wsz(&bytes, base).map_err(|e| format!("{}: {}", path.display(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_files_are_not_installed() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("skins"));
        let file = folder.path().join("fake.wsz");
        std::fs::write(&file, "not a skin").unwrap();
        assert!(store.install(&file, None).is_err());
        assert!(store.list().is_empty());
    }

    #[test]
    fn names_from_the_config_stay_in_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("skins"));
        let error = store.load("../../secret.wsz", None).unwrap_err();
        assert!(error.contains("skins/secret.wsz") || error.contains("skins\\secret.wsz"), "{error}");
    }
}
