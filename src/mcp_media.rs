use crate::platform::PrivateOptions;
use crate::{continuity::VideoInfo, model::Kind};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

const MAX_BYTES: u64 = 512 * 1024 * 1024;
const OUTPUT_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "mp4", "mov"];
static PUBLISH: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub struct ImportedMedia {
    pub path: PathBuf,
    pub sha256: String,
    pub bytes: u64,
    pub kind: Kind,
    pub video_info: Option<VideoInfo>,
}

pub fn import_output(
    root: &Path,
    source: &Path,
    expected_sha256: &str,
    expected_bytes: u64,
    kind: &Kind,
    key: &str,
) -> Result<ImportedMedia, String> {
    let media = std::env::var_os("STORYCRAFT_PROJECT_MEDIA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.to_path_buf());
    import_from_roots(
        root,
        source,
        expected_sha256,
        expected_bytes,
        kind,
        key,
        &media,
    )
}

#[cfg(unix)]
fn open_import_source(path: &Path) -> Result<File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| e.to_string())
}
#[cfg(windows)]
fn open_import_source(path: &Path) -> Result<File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| e.to_string())
}

fn import_from_roots(
    root: &Path,
    source: &Path,
    expected_sha256: &str,
    expected_bytes: u64,
    kind: &Kind,
    key: &str,
    media: &Path,
) -> Result<ImportedMedia, String> {
    if !matches!(kind, Kind::Image | Kind::Video) {
        return Err("Generation outputs must be images or videos".into());
    }
    let key = Uuid::parse_str(key)
        .map_err(|_| "The output key must be a UUID")?
        .to_string();
    if expected_sha256.len() != 64 || !expected_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("The output receipt must contain a SHA-256 digest".into());
    }
    if expected_bytes == 0 || expected_bytes > MAX_BYTES {
        return Err("Output must be nonempty and no larger than 512 MiB".into());
    }
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let assets = root.join("assets");
    fs::create_dir_all(&assets).map_err(|error| error.to_string())?;
    let assets = assets.canonicalize().map_err(|error| error.to_string())?;
    if !assets.starts_with(&root) {
        return Err("The workspace asset directory must remain inside the workspace".into());
    }
    let media = media.canonicalize().ok();
    let source = source.canonicalize().map_err(|error| error.to_string())?;
    if !source.starts_with(&assets)
        && !media
            .as_ref()
            .is_some_and(|media| source.starts_with(media))
    {
        return Err("Only canonical local project media files can be imported".into());
    }
    let mut from = open_import_source(&source)?;
    check_size(
        &from.metadata().map_err(|error| error.to_string())?,
        expected_bytes,
    )?;
    let temporary_path = assets.join(format!(".mcp-output-{key}-{}.part", Uuid::new_v4()));
    let mut to = OpenOptions::new()
        .write(true)
        .create_new(true)
        .private_file()
        .open(&temporary_path)
        .map_err(|error| error.to_string())?;
    let temporary = Temporary(temporary_path);
    let copied = io::copy(&mut (&mut from).take(MAX_BYTES + 1), &mut to)
        .map_err(|error| error.to_string())?;
    if copied != expected_bytes || copied > MAX_BYTES {
        return Err("The source size changed while importing the output".into());
    }
    to.sync_all().map_err(|error| error.to_string())?;
    drop(to);
    let sha256 = check_digest(&temporary.0, expected_sha256)?;
    let (extension, video_info) = validate_media(&temporary.0, kind)?;
    let destination = assets.join(format!("{key}.{extension}"));
    {
        let _publication = PUBLISH
            .lock()
            .map_err(|_| "Output publication was interrupted")?;
        for other in OUTPUT_EXTENSIONS
            .iter()
            .filter(|other| **other != extension)
        {
            match fs::symlink_metadata(assets.join(format!("{key}.{other}"))) {
                Ok(_) => return Err("This output key already names different media".into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        // A same-directory hard link atomically publishes complete bytes without replacing a take.
        match fs::hard_link(&temporary.0, &destination) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let metadata =
                    fs::symlink_metadata(&destination).map_err(|error| error.to_string())?;
                check_size(&metadata, expected_bytes)?;
                check_digest(&destination, expected_sha256)?;
                let (existing_extension, _) = validate_media(&destination, kind)?;
                if existing_extension != extension {
                    return Err("The existing output does not match its media format".into());
                }
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    fs::remove_file(&temporary.0).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    File::open(&assets)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| error.to_string())?;
    if *kind == Kind::Video {
        create_preview(&destination);
    }
    Ok(ImportedMedia {
        path: destination,
        sha256,
        bytes: copied,
        kind: kind.clone(),
        video_info,
    })
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn check_size(metadata: &fs::Metadata, expected_bytes: u64) -> Result<(), String> {
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_BYTES {
        return Err("Output must be a nonempty regular file no larger than 512 MiB".into());
    }
    if metadata.len() != expected_bytes {
        return Err("The output byte count does not match its receipt".into());
    }
    Ok(())
}

fn check_digest(path: &Path, expected: &str) -> Result<String, String> {
    let digest = crate::inputs::sha256_file(path, "output")?;
    if !digest.eq_ignore_ascii_case(expected) {
        return Err("The output SHA-256 does not match its receipt".into());
    }
    Ok(digest)
}

fn validate_media(path: &Path, kind: &Kind) -> Result<(&'static str, Option<VideoInfo>), String> {
    match kind {
        Kind::Image => {
            let reader = image::ImageReader::open(path)
                .and_then(|reader| reader.with_guessed_format())
                .map_err(|error| format!("Could not read the output image: {error}"))?;
            let extension = match reader.format() {
                Some(image::ImageFormat::Png) => "png",
                Some(image::ImageFormat::Jpeg) => "jpg",
                Some(image::ImageFormat::WebP) => "webp",
                _ => return Err("The output image must be PNG, JPEG or WebP".into()),
            };
            validate_image_container(path, extension)
                .map_err(|error| format!("The output image is truncated or malformed: {error}"))?;
            let decoded = reader
                .decode()
                .map_err(|error| format!("The output image is malformed: {error}"))?;
            if decoded.width() == 0 || decoded.height() == 0 {
                return Err("The output image has no pixels".into());
            }
            Ok((extension, None))
        }
        Kind::Video => {
            validate_video_container(path).map_err(|error| {
                format!("The output video container is truncated or malformed: {error}")
            })?;
            let output = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file,pipe",
                    "-format_whitelist",
                    "mov",
                    "-show_entries",
                    "format=format_name:format_tags=major_brand",
                    "-of",
                    "json",
                    "-i",
                ])
                .arg(path)
                .output()
                .map_err(|error| format!("FFprobe is required to verify video outputs: {error}"))?;
            if !output.status.success() {
                return Err("The output video must be a readable MP4 or MOV".into());
            }
            let value: serde_json::Value = serde_json::from_slice(&output.stdout)
                .map_err(|error| format!("Could not read video format: {error}"))?;
            let format = value["format"]["format_name"].as_str().unwrap_or("");
            if !format.split(',').any(|name| name == "mov") {
                return Err("The output video must be MP4 or MOV".into());
            }
            let brand = value["format"]["tags"]["major_brand"]
                .as_str()
                .unwrap_or("");
            let extension = if brand.is_empty() || brand == "qt  " {
                "mov"
            } else if matches!(
                brand,
                "isom" | "mp41" | "mp42" | "avc1" | "dash" | "M4V " | "M4VH" | "M4VP" | "MSNV"
            ) || (brand.len() == 4
                && brand.starts_with("iso")
                && brand.as_bytes()[3].is_ascii_digit())
            {
                "mp4"
            } else {
                return Err("The output video must use an MP4 or QuickTime container".into());
            };
            let mut decoder = Command::new("ffmpeg");
            decoder
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-xerror",
                    "-err_detect",
                    "explode",
                    "-protocol_whitelist",
                    "file,pipe",
                    "-format_whitelist",
                    "mov",
                    "-i",
                ])
                .arg(path)
                .args(["-map", "0:v:0", "-map", "0:a?", "-f", "null", "-"]);
            if !run_bounded(&mut decoder, Duration::from_secs(120)) {
                return Err(
                    "The output video is truncated, malformed or could not be fully decoded".into(),
                );
            }
            let info = crate::continuity::probe(path).map_err(|error| error.to_string())?;
            Ok((extension, Some(info)))
        }
        _ => Err("Generation outputs must be images or videos".into()),
    }
}

fn validate_image_container(path: &Path, extension: &str) -> io::Result<()> {
    let mut file = File::open(path)?;
    let valid = match extension {
        "png" => {
            file.seek(SeekFrom::End(-12))?;
            let mut end = [0; 12];
            file.read_exact(&mut end)?;
            end == *b"\0\0\0\0IEND\xae\x42\x60\x82"
        }
        "jpg" => {
            file.seek(SeekFrom::End(-2))?;
            let mut end = [0; 2];
            file.read_exact(&mut end)?;
            end == [0xff, 0xd9]
        }
        "webp" => {
            let mut header = [0; 12];
            file.read_exact(&mut header)?;
            &header[..4] == b"RIFF"
                && &header[8..] == b"WEBP"
                && u32::from_le_bytes(header[4..8].try_into().unwrap()) as u64 + 8
                    == file.metadata()?.len()
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Incomplete image container",
        ))
    }
}

fn validate_video_container(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let bytes = file.metadata()?.len();
    let mut position = 0;
    // Demuxers tolerate incomplete trailing boxes, so verify their declared bounds first.
    while position < bytes {
        if bytes - position < 8 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Incomplete video box header",
            ));
        }
        let mut header = [0; 8];
        file.read_exact(&mut header)?;
        let declared = u32::from_be_bytes(header[..4].try_into().unwrap());
        let (size, header_size) = match declared {
            0 => (bytes - position, 8),
            1 => {
                let mut extended = [0; 8];
                file.read_exact(&mut extended)?;
                (u64::from_be_bytes(extended), 16)
            }
            _ => (declared as u64, 8),
        };
        if size < header_size || size > bytes - position {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Incomplete video box",
            ));
        }
        position += size;
        file.seek(SeekFrom::Start(position))?;
    }
    Ok(())
}

fn run_bounded(command: &mut Command, timeout: Duration) -> bool {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn create_preview(destination: &Path) {
    let preview = destination.with_extension("preview.jpg");
    if fs::symlink_metadata(&preview).is_ok() {
        return;
    }
    let temporary_path = destination.with_extension(format!("{}.preview.jpg", Uuid::new_v4()));
    let Ok(file) = OpenOptions::new()
        .write(true)
        .create_new(true)
        .private_file()
        .open(&temporary_path)
    else {
        return;
    };
    let temporary = Temporary(temporary_path);
    drop(file);
    let mut encoder = Command::new("ffmpeg");
    encoder
        .args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-protocol_whitelist",
            "file,pipe",
            "-format_whitelist",
            "mov",
            "-i",
        ])
        .arg(destination)
        .args(["-frames:v", "1", "-vf", "scale=640:-2"])
        .arg(&temporary.0);
    if run_bounded(&mut encoder, Duration::from_secs(20))
        && image::open(&temporary.0).is_ok()
        && File::open(&temporary.0)
            .and_then(|file| file.sync_all())
            .is_ok()
        && fs::hard_link(&temporary.0, &preview).is_ok()
    {
        let _ = fs::remove_file(&temporary.0);
        if let Some(parent) = preview.parent() {
            let _ = File::open(parent).and_then(|directory| directory.sync_all());
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    const KEY: &str = "3395942b-f96c-4e52-b28f-d545d15778e9";

    fn workspace() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("assets")).unwrap();
        root
    }

    fn image(path: &Path, red: u8) {
        image::RgbImage::from_pixel(3, 2, image::Rgb([red, 40, 80]))
            .save(path)
            .unwrap();
    }

    fn video(path: &Path) {
        let result = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=32x24:r=12",
                "-frames:v",
                "3",
                "-c:v",
                "mpeg4",
                "-movflags",
                "+faststart",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fn digest(path: &Path) -> String {
        let result = Command::new("sha256sum")
            .arg("--")
            .arg(path)
            .output()
            .unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    fn import(root: &Path, source: &Path, kind: Kind) -> Result<ImportedMedia, String> {
        import_output(
            root,
            source,
            &digest(source),
            fs::metadata(source).unwrap().len(),
            &kind,
            KEY,
        )
    }

    fn files(root: &Path) -> Vec<String> {
        let mut files: Vec<_> = fs::read_dir(root.join("assets"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        files
    }

    #[test]
    fn imports_a_decoded_image_with_private_permissions_and_exact_bytes() {
        for (extension, stored) in [("png", "png"), ("jpeg", "jpg"), ("webp", "webp")] {
            let root = workspace();
            let source = root.path().join(format!("returned.{extension}"));
            image(&source, 20);
            let result = import(root.path(), &source, Kind::Image).unwrap();
            assert_eq!(
                result.path,
                root.path().join(format!("assets/{KEY}.{stored}"))
            );
            assert_eq!(fs::read(&result.path).unwrap(), fs::read(&source).unwrap());
            assert_eq!(result.sha256, digest(&source));
            assert_eq!(result.bytes, fs::metadata(&source).unwrap().len());
            assert_eq!(result.kind, Kind::Image);
            assert!(result.video_info.is_none());
            assert_eq!(
                fs::metadata(result.path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(files(root.path()), [format!("{KEY}.{stored}")]);
        }
    }

    #[test]
    fn derives_the_safe_image_extension_from_decoded_bytes() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        let renamed = root.path().join("result.unsupported");
        fs::rename(source, &renamed).unwrap();
        let result = import(root.path(), &renamed, Kind::Image).unwrap();
        assert_eq!(result.path.extension().unwrap(), "png");
    }

    #[test]
    fn imports_real_mp4_and_mov_with_the_existing_frame_probe() {
        for extension in ["mp4", "mov"] {
            let root = workspace();
            let source = root.path().join(format!("returned.{extension}"));
            video(&source);
            let result = import(root.path(), &source, Kind::Video).unwrap();
            assert_eq!(result.path.extension().unwrap(), extension);
            assert_eq!(fs::read(&result.path).unwrap(), fs::read(source).unwrap());
            assert_eq!(result.kind, Kind::Video);
            let info = result.video_info.unwrap();
            assert_eq!((info.width, info.height, info.frames), (32, 24, 3));
            assert_eq!((info.fps_num, info.fps_den), (12, 1));
            let preview = result.path.with_extension("preview.jpg");
            assert_eq!(image::open(&preview).unwrap().width(), 640);
            assert_eq!(
                files(root.path()),
                [format!("{KEY}.{extension}"), format!("{KEY}.preview.jpg")]
            );
        }
    }

    #[test]
    fn refuses_incorrect_expected_hash_or_size_and_leaves_no_temporary_files() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        let sha = digest(&source);
        let bytes = fs::metadata(&source).unwrap().len();
        for (expected_sha, expected_bytes) in [
            ("0".repeat(64), bytes),
            (sha.clone(), bytes - 1),
            (sha.clone(), bytes + 1),
            (sha.clone(), 0),
            ("not-a-sha256".into(), bytes),
        ] {
            assert!(import_output(
                root.path(),
                &source,
                &expected_sha,
                expected_bytes,
                &Kind::Image,
                KEY
            )
            .is_err());
            assert!(files(root.path()).is_empty());
        }
    }

    #[test]
    fn refuses_outside_files_and_symlinks_that_escape_the_media_root() {
        let root = workspace();
        let outside = workspace();
        let source = outside.path().join("outside.png");
        image(&source, 20);
        assert!(import(root.path(), &source, Kind::Image).is_err());
        let link = root.path().join("escape.png");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        assert!(import(root.path(), &link, Kind::Image).is_err());
        assert!(files(root.path()).is_empty());
    }

    #[test]
    fn refuses_unsupported_kinds_and_key_path_injection() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        for kind in [Kind::Audio, Kind::Text] {
            assert!(import(root.path(), &source, kind).is_err());
        }
        for key in [
            "../escape",
            "",
            "something",
            "3395942b-f96c-4e52-b28f-d545d15778e9/../../escape",
        ] {
            assert!(import_output(
                root.path(),
                &source,
                &digest(&source),
                fs::metadata(&source).unwrap().len(),
                &Kind::Image,
                key
            )
            .is_err());
        }
        assert!(files(root.path()).is_empty());
    }

    #[test]
    fn rejects_empty_oversized_or_nonregular_sources_without_copying_them() {
        let root = workspace();
        let source = root.path().join("empty.png");
        fs::write(&source, []).unwrap();
        assert!(import(root.path(), &source, Kind::Image).is_err());
        let oversized = root.path().join("oversized.png");
        fs::File::create(&oversized)
            .unwrap()
            .set_len(512 * 1024 * 1024 + 1)
            .unwrap();
        assert!(import_output(
            root.path(),
            &oversized,
            &"0".repeat(64),
            512 * 1024 * 1024 + 1,
            &Kind::Image,
            KEY
        )
        .is_err());
        assert!(import_output(
            root.path(),
            root.path(),
            &"0".repeat(64),
            1,
            &Kind::Image,
            KEY
        )
        .is_err());
        assert!(files(root.path()).is_empty());
    }

    #[test]
    fn rejects_wrong_media_types_and_malformed_images_after_verifying_their_hash() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        assert!(import(root.path(), &source, Kind::Video).is_err());
        let bytes = fs::read(&source).unwrap();
        fs::write(&source, &bytes[..bytes.len() / 2]).unwrap();
        assert!(import(root.path(), &source, Kind::Image).is_err());
        fs::write(&source, b"not media").unwrap();
        assert!(import(root.path(), &source, Kind::Image).is_err());
        assert!(files(root.path()).is_empty());
    }

    #[test]
    fn rejects_truncated_video_and_video_presented_as_an_image() {
        let root = workspace();
        let source = root.path().join("returned.mp4");
        video(&source);
        assert!(import(root.path(), &source, Kind::Image).is_err());
        let bytes = fs::read(&source).unwrap();
        fs::write(&source, &bytes[..bytes.len() - 20]).unwrap();
        assert!(import(root.path(), &source, Kind::Video).is_err());
        assert!(files(root.path()).is_empty());
    }

    #[test]
    fn replay_reuses_identical_bytes_and_refuses_to_replace_different_content() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        let first = import(root.path(), &source, Kind::Image).unwrap();
        let before = fs::metadata(&first.path).unwrap().modified().unwrap();
        let replay = import(root.path(), &source, Kind::Image).unwrap();
        assert_eq!(first.path, replay.path);
        assert_eq!(
            before,
            fs::metadata(&first.path).unwrap().modified().unwrap()
        );
        let old_bytes = fs::read(&first.path).unwrap();
        image(&source, 200);
        assert!(import(root.path(), &source, Kind::Image).is_err());
        assert_eq!(old_bytes, fs::read(first.path).unwrap());
        assert_eq!(files(root.path()), [format!("{KEY}.png")]);
    }

    #[test]
    fn never_accepts_or_replaces_a_symlink_at_the_destination() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        let destination = root.path().join(format!("assets/{KEY}.png"));
        std::os::unix::fs::symlink(&source, &destination).unwrap();
        assert!(import(root.path(), &source, Kind::Image).is_err());
        assert!(fs::symlink_metadata(&destination)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(files(root.path()), [format!("{KEY}.png")]);
    }

    #[test]
    fn refuses_same_key_content_with_a_different_media_extension() {
        let root = workspace();
        let source = root.path().join("returned.png");
        image(&source, 20);
        let first = import(root.path(), &source, Kind::Image).unwrap();
        let different = root.path().join("different.jpg");
        image(&different, 200);
        assert!(import(root.path(), &different, Kind::Image).is_err());
        assert_eq!(files(root.path()), [format!("{KEY}.png")]);
        assert_eq!(fs::read(first.path).unwrap(), fs::read(source).unwrap());
    }

    #[test]
    fn rejects_images_missing_their_container_end_even_when_pixels_decode() {
        for (extension, missing) in [("png", 12), ("jpg", 2), ("webp", 1)] {
            let root = workspace();
            let source = root.path().join(format!("returned.{extension}"));
            image(&source, 20);
            let bytes = fs::read(&source).unwrap();
            fs::write(&source, &bytes[..bytes.len() - missing]).unwrap();
            assert!(
                import(root.path(), &source, Kind::Image).is_err(),
                "Accepted truncated {extension}"
            );
            assert!(files(root.path()).is_empty());
        }
    }

    #[test]
    fn uses_the_configured_media_root_and_keeps_workspace_assets_importable() {
        let root = workspace();
        let media = workspace();
        let source = media.path().join("returned.png");
        image(&source, 20);
        let result = import_from_roots(
            root.path(),
            &source,
            &digest(&source),
            fs::metadata(&source).unwrap().len(),
            &Kind::Image,
            KEY,
            media.path(),
        )
        .unwrap();
        let replay = import_from_roots(
            root.path(),
            &result.path,
            &result.sha256,
            result.bytes,
            &Kind::Image,
            KEY,
            media.path(),
        )
        .unwrap();
        assert_eq!(replay.path, result.path);
        assert_eq!(files(root.path()), [format!("{KEY}.png")]);
    }

    #[test]
    fn concurrent_different_outputs_never_replace_the_winning_bytes() {
        let root = workspace();
        let one = root.path().join("one.png");
        let two = root.path().join("two.jpg");
        image(&one, 20);
        image(&two, 200);
        let results = std::thread::scope(|scope| {
            let first = scope.spawn(|| import(root.path(), &one, Kind::Image));
            let second = scope.spawn(|| import(root.path(), &two, Kind::Image));
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(results.iter().filter(|result| result.is_err()).count(), 1);
        let result = results.into_iter().find_map(Result::ok).unwrap();
        assert_eq!(digest(&result.path), result.sha256);
        assert_eq!(files(root.path()).len(), 1);
    }

    #[test]
    fn rejects_other_video_containers_even_with_a_video_stream() {
        let root = workspace();
        let source = root.path().join("returned.3gp");
        video(&source);
        assert!(import(root.path(), &source, Kind::Video).is_err());
        assert!(files(root.path()).is_empty());
    }

    #[test]
    fn rejects_an_incomplete_video_box_even_when_its_frames_decode() {
        use std::io::Write;
        let root = workspace();
        let source = root.path().join("returned.mp4");
        video(&source);
        fs::OpenOptions::new()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(b"\0\0\0\x10free\0\0\0\0")
            .unwrap();
        assert!(import(root.path(), &source, Kind::Video).is_err());
        assert!(files(root.path()).is_empty());
    }
}

#[cfg(all(test, windows))]
#[test]
fn private_bridge_verifies_and_reimports_windows_media() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("reference image.png");
    image::RgbImage::new(2, 2).save(&source).unwrap();
    let data = fs::read(&source).unwrap();
    let digest = crate::inputs::sha256_bytes(&data);
    let key = Uuid::new_v4().to_string();
    let import = |hash: &str| {
        import_from_roots(
            dir.path(),
            &source,
            hash,
            data.len() as u64,
            &Kind::Image,
            &key,
            dir.path(),
        )
    };
    assert!(import(&"0".repeat(64)).is_err());
    let first = import(&digest).unwrap();
    assert_eq!(fs::read(&first.path).unwrap(), data);
    assert_eq!(import(&digest).unwrap().path, first.path);
}
