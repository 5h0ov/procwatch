//! Loaded drivers (Windows) / kernel modules (Linux) / kernel extensions (macOS), with version,
//! provider, signature and file path.

#[derive(Clone, Debug, PartialEq)]
pub struct Driver {
    /// File name ("ntfs.sys").
    pub name: String,
    pub path: Option<std::path::PathBuf>,
    pub description: Option<String>,
    pub provider: Option<String>,
    pub version: Option<String>,
}
