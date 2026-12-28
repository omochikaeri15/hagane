use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp {
    pub mtime: u128,
    pub len: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("{0} changed on disk since it was opened")]
    Conflict(PathBuf),
    #[error("failed to stage {path}: {source}")]
    Staging { path: PathBuf, source: std::io::Error },
    #[error("failed to replace {path}: {source}")]
    Replace { path: PathBuf, source: std::io::Error },
}
