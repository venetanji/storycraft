use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub fn select_data_dir(
    preferred_override: Option<OsString>,
    legacy_override: Option<OsString>,
    preferred: &Path,
    legacy: &Path,
) -> PathBuf {
    if let Some(path) = preferred_override.or(legacy_override) {
        return path.into();
    }
    if !preferred.join("workspace.sqlite").exists() && legacy.join("workspace.sqlite").exists() {
        return legacy.to_owned();
    }
    preferred.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_storycraft_workspace_wins_over_legacy_override() {
        assert_eq!(
            select_data_dir(
                Some("/film/current".into()),
                Some("/film/old".into()),
                Path::new("/new"),
                Path::new("/old")
            ),
            Path::new("/film/current")
        );
    }

    #[test]
    fn legacy_override_remains_supported() {
        assert_eq!(
            select_data_dir(
                None,
                Some("/film/old".into()),
                Path::new("/new"),
                Path::new("/old")
            ),
            Path::new("/film/old")
        );
    }

    #[test]
    fn rename_keeps_an_existing_legacy_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let preferred = dir.path().join("storycraft");
        let legacy = dir.path().join("showcraft");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("workspace.sqlite"), b"existing workspace").unwrap();
        assert_eq!(select_data_dir(None, None, &preferred, &legacy), legacy);
        std::fs::create_dir(&preferred).unwrap();
        std::fs::write(preferred.join("workspace.sqlite"), b"current workspace").unwrap();
        assert_eq!(select_data_dir(None, None, &preferred, &legacy), preferred);
    }

    #[test]
    fn first_launch_uses_storycraft_directory() {
        let dir = tempfile::tempdir().unwrap();
        let preferred = dir.path().join("storycraft");
        let legacy = dir.path().join("showcraft");
        assert_eq!(select_data_dir(None, None, &preferred, &legacy), preferred);
    }
}
