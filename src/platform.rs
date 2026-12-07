use std::{
    fs::OpenOptions,
    path::{Path, PathBuf},
};

pub const WINDOWS_STUDIO: &str = "Studio generation requires the private MCP bridge, which is not enabled in this Windows preview. Local editing is available.";

/// Never broaden the Unix mode. Windows files inherit the user's workspace ACL.
pub trait PrivateOptions {
    fn private_file(&mut self) -> &mut Self;
}
impl PrivateOptions for OpenOptions {
    fn private_file(&mut self) -> &mut Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            self.mode(0o600);
        }
        self
    }
}
pub fn resource(name: &str) -> PathBuf {
    if let Some(path) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("resources").join(name)))
        .filter(|p| p.is_file())
    {
        return path;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}
