use crate::model::{id, Asset, Kind, Project};
use anyhow::{bail, Context, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

const MEDIA_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "mp4", "mov", "wav", "mp3", "flac",
];
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];

pub enum Request {
    ImportMedia { root: PathBuf, session: String, image_only: bool },
    ImportProject,
    ImportScript,
    Export { filename: String, contents: String },
    ExportOriginal { filename: String, source: PathBuf },
    ExportFilmCraft(crate::filmcraft::Export),
    PickReference,
}

pub enum Output {
    Media(Box<Asset>),
    Project(Box<Project>),
    Script(String),
    Exported,
    FilmCraftExported(PathBuf),
    Reference(PathBuf),
}

/// Await the native dialog without retaining a blocking worker during user input.
pub async fn run(request: Request) -> Result<Option<Output>> {
    let dialog = rfd::AsyncFileDialog::new();
    let selected = match &request {
        Request::ImportMedia { image_only, .. } => {
            let (label, extensions) = if *image_only { ("Images", IMAGE_EXTENSIONS) } else { ("Media", MEDIA_EXTENSIONS) };
            dialog
                .add_filter(label, extensions)
                .pick_file()
                .await
        }
        Request::ImportProject => {
            dialog
                .add_filter("Storycraft project", &["json"])
                .pick_file()
                .await
        }
        Request::ImportScript => dialog.add_filter("Text script", &["txt"]).pick_file().await,
        Request::Export { filename, .. } | Request::ExportOriginal { filename, .. } => {
            dialog.set_file_name(filename).save_file().await
        }
        Request::ExportFilmCraft(_) => dialog.pick_folder().await,
        Request::PickReference => {
            dialog
                .add_filter("Image", IMAGE_EXTENSIONS)
                .pick_file()
                .await
        }
    };
    let Some(selected) = selected.map(|file| file.path().to_path_buf()) else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || run_selected(request, Some(selected)))
        .await
        .context("File task worker interrupted")?
}

/// Apply a dialog result without opening a dialog, including normal cancellation.
pub fn run_selected(request: Request, selected: Option<PathBuf>) -> Result<Option<Output>> {
    let Some(path) = selected else {
        return Ok(None);
    };
    let output = match request {
        Request::ImportMedia { root, session, image_only } => {
            if image_only && !IMAGE_EXTENSIONS.contains(&extension(&path).as_str()) {
                bail!("Choose a PNG, JPEG or WebP image");
            }
            Output::Media(Box::new(prepare_media(&path, &root, &session)?))
        }
        Request::ImportProject => Output::Project(Box::new(crate::project_io::decode(
            &read_text(&path, 16 * 1024 * 1024, "16 MiB")?,
        )?)),
        Request::ImportScript => Output::Script(read_text(&path, 4 * 1024 * 1024, "4 MiB")?),
        Request::Export { contents, .. } => {
            publish(&mut contents.as_bytes(), &path, true)?;
            Output::Exported
        }
        Request::ExportOriginal { source, .. } => {
            let mut source = open_regular(&source)?;
            publish(&mut source, &path, true)?;
            Output::Exported
        }
        Request::ExportFilmCraft(spec) => Output::FilmCraftExported(crate::filmcraft::write(spec, &path)?),
        Request::PickReference => {
            if !IMAGE_EXTENSIONS.contains(&extension(&path).as_str()) {
                bail!("Reference must use a supported image extension");
            }
            open_regular(&path)?;
            Output::Reference(path)
        }
    };
    Ok(Some(output))
}

pub fn prepare_media(source: &Path, root: &Path, session: &str) -> Result<Asset> {
    let extension = extension(source);
    let kind = match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Kind::Image,
        "mp4" | "mov" => Kind::Video,
        "wav" | "mp3" | "flac" => Kind::Audio,
        _ => bail!("Unsupported media extension"),
    };
    let name = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    prepare_managed(&mut open_regular(source)?, root, session, &extension, kind, name)
}

pub fn prepare_generated_audio(
    audio: &[u8], root: &Path, session: &str, name: String,
) -> Result<Asset> {
    prepare_managed(&mut &*audio, root, session, "mp3", Kind::Audio, name)
}

fn prepare_managed(
    input: &mut impl Read, root: &Path, session: &str, extension: &str, kind: Kind, name: String,
) -> Result<Asset> {
    let root = root.canonicalize().context("Workspace is unavailable")?;
    let assets = root.join("assets");
    fs::create_dir_all(&assets).context("Cannot create workspace assets directory")?;
    let assets = assets.canonicalize()?;
    if assets == root || !assets.starts_with(&root) {
        bail!("Assets directory must stay inside the workspace");
    }
    let key = id();
    let target = assets.join(format!("{key}.{extension}"));
    let target_path = target
        .to_str()
        .context("Workspace assets path must use UTF-8")?
        .to_owned();
    publish(input, &target, false)?;
    Ok(Asset { id: key, name, path: target_path, kind, session: session.into(), ..Default::default() })
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn open_regular(path: &Path) -> Result<File> {
    if !fs::metadata(path)?.is_file() {
        bail!("Selected path must be a regular file");
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        bail!("Selected path must be a regular file");
    }
    Ok(file)
}

fn read_text(path: &Path, limit: u64, label: &str) -> Result<String> {
    let input = open_regular(path)?;
    if input.metadata()?.len() > limit {
        bail!("Selected text file exceeds the {label} limit");
    }
    let mut bytes = Vec::new();
    input.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("Selected text file grew beyond the {label} limit");
    }
    Ok(String::from_utf8(bytes)?)
}

struct StagedFile(PathBuf);

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn publish<R: Read>(source: &mut R, destination: &Path, replace: bool) -> Result<()> {
    let resolved;
    let destination =
        if replace && fs::symlink_metadata(destination).is_ok_and(|meta| meta.is_symlink()) {
            resolved = destination
                .canonicalize()
                .context("Export link target is unavailable; select the actual destination file")?;
            resolved.as_path()
        } else {
            destination
        };
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temporary_path = parent.join(format!(".storycraft-{}.part", id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(&temporary_path)?;
    let temporary = StagedFile(temporary_path);
    io::copy(source, &mut output)?;
    output.sync_all()?;
    drop(output);
    if replace {
        fs::rename(&temporary.0, destination)?;
    } else {
        // A hard link publishes the complete file atomically without replacing an asset.
        fs::hard_link(&temporary.0, destination)?;
        if let Err(error) = fs::remove_file(&temporary.0) {
            let _ = fs::remove_file(destination);
            return Err(error.into());
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::model::{Kind, Project};
    use std::{fs, io};
    use tempfile::tempdir;

    #[cfg(unix)]
    #[test]
    fn export_follows_existing_destination_symlink_without_replacing_the_link() {
        let directory = tempdir().unwrap();
        let original = directory.path().join("actual.json");
        let alias = directory.path().join("alias.json");
        fs::write(&original, "old").unwrap();
        std::os::unix::fs::symlink(&original, &alias).unwrap();
        run_selected(
            Request::Export {
                filename: "alias.json".into(),
                contents: "new".into(),
            },
            Some(alias.clone()),
        )
        .unwrap();
        assert!(fs::symlink_metadata(&alias).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(original).unwrap(), "new");
    }

    #[test]
    fn cancelled_selection_has_no_filesystem_effects() {
        let directory = tempdir().unwrap();
        let root = directory.path().join("absent");
        let requests = [
            Request::ImportMedia {
                root: root.clone(),
                session: "Original scene".into(),
                image_only: false,
            },
            Request::ImportProject,
            Request::ImportScript,
            Request::Export {
                filename: "project.json".into(),
                contents: "captured".into(),
            },
            Request::ExportOriginal {
                filename: "original.png".into(),
                source: directory.path().join("missing.png"),
            },
            Request::PickReference,
        ];
        for request in requests {
            assert!(run_selected(request, None).unwrap().is_none());
        }
        assert!(!root.exists());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn media_import_preserves_original_bytes_and_captured_session() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("Original.JPEG");
        let bytes = [0, 1, 255, 2, 0];
        fs::write(&source, bytes).unwrap();
        let root = directory.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let asset = prepare_media(&source, &root, "Captured scene").unwrap();
        assert_eq!(asset.name, "Original.JPEG");
        assert_eq!(asset.session, "Captured scene");
        assert_eq!(asset.kind, Kind::Image);
        assert_eq!(fs::read(&source).unwrap(), bytes);
        assert_eq!(fs::read(&asset.path).unwrap(), bytes);
        let target = Path::new(&asset.path);
        assert!(target.starts_with(root.join("assets")));
        assert_eq!(target.extension().unwrap(), "jpeg");
        assert_eq!(fs::read_dir(root.join("assets")).unwrap().count(), 1);
    }

    #[test]
    fn media_import_does_not_apply_the_control_api_video_size_limit() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("trailer.mp4");
        File::create(&source)
            .unwrap()
            .set_len(32 * 1024 * 1024 + 17)
            .unwrap();
        let asset = prepare_media(&source, directory.path(), "Trailer").unwrap();
        assert_eq!(asset.kind, Kind::Video);
        assert_eq!(
            fs::metadata(&asset.path).unwrap().len(),
            32 * 1024 * 1024 + 17
        );
        assert_eq!(fs::metadata(&source).unwrap().len(), 32 * 1024 * 1024 + 17);
    }

    #[test]
    fn unsupported_media_is_rejected_without_creating_assets() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("unrecognized.bin");
        fs::write(&source, b"original").unwrap();
        assert!(prepare_media(&source, directory.path(), "Scene").is_err());
        assert!(!directory.path().join("assets").exists());
        assert_eq!(fs::read(&source).unwrap(), b"original");
    }

    #[test]
    fn media_directories_are_rejected_without_creating_assets() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("directory.png");
        fs::create_dir(&source).unwrap();
        assert!(prepare_media(&source, directory.path(), "Scene").is_err());
        assert!(!directory.path().join("assets").exists());
    }

    #[cfg(unix)]
    #[test]
    fn asset_directory_cannot_escape_workspace_through_symlink() {
        let directory = tempdir().unwrap();
        let root = directory.path().join("workspace");
        let outside = directory.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("assets")).unwrap();
        let source = directory.path().join("image.png");
        fs::write(&source, b"source").unwrap();
        assert!(prepare_media(&source, &root, "Scene").is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn publishing_an_import_never_overwrites_an_existing_asset() {
        let directory = tempdir().unwrap();
        let destination = directory.path().join("existing.png");
        fs::write(&destination, b"existing").unwrap();
        assert!(publish(&mut &b"replacement"[..], &destination, false).is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"existing");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    struct InterruptedRead(bool);

    impl Read for InterruptedRead {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if !self.0 {
                self.0 = true;
                buffer[0] = b'x';
                Ok(1)
            } else {
                Err(io::Error::other("source disappeared"))
            }
        }
    }

    #[test]
    fn interrupted_copy_removes_partial_import() {
        let directory = tempdir().unwrap();
        let destination = directory.path().join("new.png");
        assert!(publish(&mut InterruptedRead(false), &destination, false).is_err());
        assert!(!destination.exists());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn failed_export_preserves_previous_destination() {
        let directory = tempdir().unwrap();
        let destination = directory.path().join("existing.png");
        fs::write(&destination, b"existing").unwrap();
        assert!(publish(&mut InterruptedRead(false), &destination, true).is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"existing");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn export_writes_captured_contents_and_replaces_confirmed_destination() {
        let directory = tempdir().unwrap();
        let destination = directory.path().join("export.json");
        fs::write(&destination, b"old export").unwrap();
        let output = run_selected(
            Request::Export {
                filename: "export.json".into(),
                contents: "captured contents".into(),
            },
            Some(destination.clone()),
        )
        .unwrap();
        assert!(matches!(output, Some(Output::Exported)));
        assert_eq!(fs::read(&destination).unwrap(), b"captured contents");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn exporting_original_to_itself_preserves_source_bytes() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("image.png");
        fs::write(&source, b"original bytes").unwrap();
        let output = run_selected(
            Request::ExportOriginal {
                filename: "image.png".into(),
                source: source.clone(),
            },
            Some(source.clone()),
        )
        .unwrap();
        assert!(matches!(output, Some(Output::Exported)));
        assert_eq!(fs::read(&source).unwrap(), b"original bytes");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn project_import_reuses_version_and_membership_validation() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("project.json");
        fs::write(
            &source,
            crate::project_io::encode(&Project::new("Imported")).unwrap(),
        )
        .unwrap();
        let output = run_selected(Request::ImportProject, Some(source.clone())).unwrap();
        assert!(matches!(output, Some(Output::Project(project)) if project.name == "Imported"));
        fs::write(&source, b"{\"format\":\"unsupported\",\"version\":9}").unwrap();
        assert!(run_selected(Request::ImportProject, Some(source)).is_err());
    }

    #[test]
    fn project_import_rejects_oversized_input_before_decoding() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("project.json");
        File::create(&source)
            .unwrap()
            .set_len(16 * 1024 * 1024 + 1)
            .unwrap();
        let error = run_selected(Request::ImportProject, Some(source))
            .err()
            .unwrap();
        assert!(error.to_string().contains("16 MiB"));
    }

    #[test]
    fn script_import_preserves_paragraphs_and_rejects_oversized_input() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("script.txt");
        fs::write(&source, b"First paragraph.\n\nSecond paragraph.\n").unwrap();
        let output = run_selected(Request::ImportScript, Some(source.clone())).unwrap();
        assert!(
            matches!(output, Some(Output::Script(text)) if text == "First paragraph.\n\nSecond paragraph.\n")
        );
        File::create(&source)
            .unwrap()
            .set_len(4 * 1024 * 1024 + 1)
            .unwrap();
        let error = run_selected(Request::ImportScript, Some(source))
            .err()
            .unwrap();
        assert!(error.to_string().contains("4 MiB"));
    }

    #[test]
    fn reference_selection_requires_a_regular_supported_image() {
        let directory = tempdir().unwrap();
        let source = directory.path().join("reference.WEBP");
        fs::write(&source, b"reference bytes").unwrap();
        let output = run_selected(Request::PickReference, Some(source.clone())).unwrap();
        assert!(matches!(output, Some(Output::Reference(path)) if path == source));
        let unknown = directory.path().join("unsupported.mp4");
        fs::write(&unknown, b"not an image extension").unwrap();
        assert!(run_selected(Request::PickReference, Some(unknown)).is_err());
        let not_file = directory.path().join("directory.jpg");
        fs::create_dir(&not_file).unwrap();
        assert!(run_selected(Request::PickReference, Some(not_file)).is_err());
    }
}
