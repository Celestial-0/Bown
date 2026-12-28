//! Concrete checked paths, protected file opens and same-volume no-replace finalization.

use crate::contract::{SourcePath, validate_windows_component};
use anyhow::{Context, ensure};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::{Builder, TempDir};

pub(crate) struct CheckedTarget {
    parent: PathBuf,
    final_path: PathBuf,
}

pub(crate) fn absolute_from_current_dir(path: &Path) -> anyhow::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

impl CheckedTarget {
    pub(crate) fn resolve(path: &Path, label: &str) -> anyhow::Result<Self> {
        let absolute = absolute_from_current_dir(path)?;
        let name = absolute
            .file_name()
            .with_context(|| format!("{label} must name a new path"))?;
        let parent = absolute
            .parent()
            .with_context(|| format!("{label} must have an existing parent directory"))?;
        reject_reparse_path_components(parent)
            .with_context(|| format!("invalid {label} parent"))?;
        let parent = fs::canonicalize(parent)
            .with_context(|| format!("{label} parent does not exist: {}", parent.display()))?;
        ensure!(parent.is_dir(), "{label} parent is not a directory");
        let name = name
            .to_str()
            .with_context(|| format!("{label} name must be valid Unicode"))?;
        validate_windows_component(name)?;
        let final_path = parent.join(name);
        match fs::symlink_metadata(&final_path) {
            Ok(_) => anyhow::bail!("{label} already exists; choose a fresh path"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("cannot inspect requested output path"),
        }
        Ok(Self { parent, final_path })
    }

    pub(crate) fn parent(&self) -> &Path {
        &self.parent
    }
    pub(crate) fn final_path(&self) -> &Path {
        &self.final_path
    }
}

/// Bown could not remove its staging directory.
///
/// If the operation also fails, [`OperationFailure`] contains both errors.
/// If initialization succeeds, [`crate::InitReceipt::cleanup_warning`] contains
/// this warning. A later cleanup attempt can succeed. Before you remove the
/// directory, check that no operation uses it.
#[derive(Debug)]
pub struct CleanupFailure {
    /// Description of the cleanup step that failed.
    pub action: &'static str,
    /// Temporary location where files may remain.
    pub path: PathBuf,
    /// I/O error returned by the cleanup step.
    pub cause: io::Error,
}

impl std::fmt::Display for CleanupFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "cannot {} at {}; temporary material may remain: {}",
            self.action,
            self.path.display(),
            self.cause
        )
    }
}

impl std::error::Error for CleanupFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

/// The operation failed and Bown could not remove its staging directory.
///
/// Use `error.downcast_ref::<bown::OperationFailure>()` on an error from
/// [`crate::initialize`] or [`crate::package()`] to inspect both failures.
#[derive(Debug)]
pub struct OperationFailure {
    /// Original error that prevented creation of the configuration or candidate.
    pub primary: anyhow::Error,
    /// Cleanup error and the affected temporary path.
    pub cleanup: CleanupFailure,
}

impl std::fmt::Display for OperationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}; additionally, {}",
            self.primary, self.cleanup
        )
    }
}

impl std::error::Error for OperationFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.primary.as_ref())
    }
}

/// Owns exactly the directory created here; failed explicit cleanup retains Drop fallback.
pub(crate) struct Stage {
    directory: Option<TempDir>,
    owner: u64,
    next_entry: usize,
}

/// An owner-relative identifier, never a standalone filesystem path or a cloneable owner.
pub(crate) struct StageEntry {
    owner: u64,
    index: usize,
}

impl Stage {
    pub(crate) fn beside(target: &CheckedTarget) -> anyhow::Result<Self> {
        static NEXT_OWNER: AtomicU64 = AtomicU64::new(0);
        Ok(Self {
            directory: Some(
                Builder::new()
                    .prefix(".bown-stage-")
                    .tempdir_in(target.parent())
                    .context("cannot create private staging directory beside output")?,
            ),
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            next_entry: 0,
        })
    }

    fn directory(&self) -> &Path {
        self.directory.as_ref().expect("armed stage").path()
    }

    fn entry_path(&self, entry: &StageEntry) -> anyhow::Result<PathBuf> {
        ensure!(
            entry.owner == self.owner,
            "staged entry belongs to another operation"
        );
        Ok(self
            .directory()
            .join(format!("payload-{}.bin", entry.index)))
    }

    pub(crate) fn create_entry(&mut self) -> anyhow::Result<(StageEntry, File)> {
        let entry = StageEntry {
            owner: self.owner,
            index: self.next_entry,
        };
        self.next_entry += 1;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.entry_path(&entry)?)?;
        Ok((entry, file))
    }

    pub(crate) fn open_entry(&self, entry: &StageEntry) -> anyhow::Result<CheckedFile> {
        CheckedFile::open(&self.entry_path(entry)?)
    }

    pub(crate) fn remove_entry(&self, entry: StageEntry) -> anyhow::Result<()> {
        fs::remove_file(self.entry_path(&entry)?)?;
        Ok(())
    }

    pub(crate) fn create_archive(&self) -> anyhow::Result<File> {
        Ok(OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.directory().join(crate::ARCHIVE_FILE))?)
    }

    pub(crate) fn open_archive(&self) -> anyhow::Result<CheckedFile> {
        CheckedFile::open(&self.directory().join(crate::ARCHIVE_FILE))
    }

    pub(crate) fn create_inventory(&self) -> anyhow::Result<File> {
        Ok(OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.directory().join(crate::contract::INVENTORY_FILE))?)
    }

    pub(crate) fn cleanup(&mut self) -> Result<(), CleanupFailure> {
        let Some(directory) = self.directory.as_ref() else {
            return Ok(());
        };
        fs::remove_dir_all(directory.path()).map_err(|cause| CleanupFailure {
            action: "remove staging directory",
            path: directory.path().to_path_buf(),
            cause,
        })?;
        self.directory
            .take()
            .expect("armed stage")
            .disable_cleanup(true);
        Ok(())
    }

    pub(crate) fn abort(mut self, primary: anyhow::Error) -> anyhow::Error {
        match self.cleanup() {
            Ok(()) => primary,
            Err(cleanup) => OperationFailure { primary, cleanup }.into(),
        }
    }

    fn disarm(&mut self) {
        self.directory
            .take()
            .expect("armed stage")
            .disable_cleanup(true);
    }
}

// The feature constructs prepared output privately, only after every writer and
// protected reader is closed. No path-pair finalizer is exposed to its callers.
impl crate::package::PreparedOutput {
    pub(crate) fn commit(self) -> anyhow::Result<crate::PackageReceipt> {
        self.commit_inner(
            #[cfg(test)]
            |_| {},
        )
    }

    #[cfg(test)]
    pub(crate) fn commit_with(
        self,
        before_move: impl FnOnce(&Path),
    ) -> anyhow::Result<crate::PackageReceipt> {
        self.commit_inner(before_move)
    }

    fn commit_inner(
        self,
        #[cfg(test)] before_move: impl FnOnce(&Path),
    ) -> anyhow::Result<crate::PackageReceipt> {
        let (mut stage, target, receipt) = self.into_parts();
        #[cfg(test)]
        before_move(stage.directory());
        if let Err(primary) = move_no_replace(stage.directory(), target.final_path()) {
            return Err(stage.abort(primary));
        }
        // Record commitment immediately; no receipt or former owner can delete final output.
        stage.disarm();
        Ok(receipt)
    }
}

impl crate::init::PreparedConfiguration {
    pub(crate) fn commit(self) -> anyhow::Result<crate::InitReceipt> {
        self.commit_inner(
            #[cfg(test)]
            |_| {},
        )
    }

    #[cfg(test)]
    pub(crate) fn commit_with(
        self,
        before_move: impl FnOnce(&Path),
    ) -> anyhow::Result<crate::InitReceipt> {
        self.commit_inner(before_move)
    }

    fn commit_inner(
        self,
        #[cfg(test)] before_move: impl FnOnce(&Path),
    ) -> anyhow::Result<crate::InitReceipt> {
        let (mut stage, entry, target, mut receipt) = self.into_parts();
        #[cfg(test)]
        before_move(stage.directory());
        let result = stage
            .entry_path(&entry)
            .and_then(|source| move_no_replace(&source, target.final_path()))
            .context("cannot publish configuration file");
        if let Err(primary) = result {
            return Err(stage.abort(primary));
        }
        // The file is now committed outside the owned wrapper. Cleanup cannot
        // reverse that fact or turn creation into an operation failure.
        receipt.cleanup_warning = stage.cleanup().err();
        Ok(receipt)
    }
}

pub(crate) fn reject_reparse_path_components(path: &Path) -> anyhow::Result<()> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if matches!(component, std::path::Component::Prefix(_)) {
            // A Windows drive/verbatim prefix alone is not a filesystem object.
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(metadata) => ensure!(
                !metadata.file_type().is_symlink() && !is_reparse_point(&metadata),
                "path contains a symbolic link or Windows reparse point"
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                anyhow::bail!("path component does not exist: {}", path.display())
            }
            Err(error) => return Err(error).context("cannot inspect path components"),
        }
    }
    Ok(())
}

pub(crate) fn resolve_input(root: &Path, source: &SourcePath) -> anyhow::Result<PathBuf> {
    let components = source.components().collect::<Vec<_>>();
    let mut current = root.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)
            .with_context(|| format!("cannot read declared input path {:?}", source.as_str()))?;
        ensure!(
            !metadata.file_type().is_symlink() && !is_reparse_point(&metadata),
            "source path contains a symbolic link or Windows reparse point",
        );
        if index + 1 < components.len() {
            ensure!(
                metadata.is_dir(),
                "source path component is not a directory"
            );
        }
    }
    let canonical = fs::canonicalize(&current)
        .with_context(|| format!("cannot resolve declared input path {:?}", source.as_str()))?;
    ensure!(
        canonical.starts_with(root),
        "source path resolves outside the configuration/input directory",
    );
    ensure_regular_file_without_reparse(&canonical)
        .with_context(|| format!("declared input {:?} is not a regular file", source.as_str()))?;
    Ok(canonical)
}

pub(crate) fn ensure_regular_file_without_reparse(path: &Path) -> anyhow::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink() && !is_reparse_point(&metadata),
        "path is not a regular file or is a reparse point"
    );
    Ok(())
}

pub(crate) struct CheckedFile(File);

impl CheckedFile {
    pub(crate) fn open(path: &Path) -> anyhow::Result<Self> {
        reject_reparse_path_components(path)?;
        ensure_regular_file_without_reparse(path)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Inspect the opened object itself. Deny write/delete sharing while held;
            // component checks alone cannot prevent concurrent namespace substitution.
            options.custom_flags(0x0020_0000).share_mode(0x0000_0001);
        }
        let file = options
            .open(path)
            .context("cannot open regular input file")?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file()
                && !metadata.file_type().is_symlink()
                && !is_reparse_point(&metadata),
            "opened input is not a regular file or is a reparse point"
        );
        reject_reparse_path_components(path)?;
        Ok(Self(file))
    }

    pub(crate) fn metadata(&self) -> io::Result<fs::Metadata> {
        self.0.metadata()
    }

    // Verification keeps this same checked handle through rawzip and both archive hashes.
    pub(crate) fn into_file(self) -> File {
        self.0
    }
}

impl Read for CheckedFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Seek for CheckedFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.0.seek(position)
    }
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

pub(crate) fn overlaps(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

#[cfg(windows)]
fn move_no_replace(source: &Path, destination: &Path) -> anyhow::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let source = source
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    // MoveFileW fails if the destination already exists and, on this same-volume
    // sibling rename, exposes the complete directory atomically.
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileW(source.as_ptr(), destination.as_ptr())
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error())
            .context("could not finalize without replacing an existing output");
    }
    Ok(())
}

#[cfg(not(windows))]
fn move_no_replace(_source: &Path, _destination: &Path) -> anyhow::Result<()> {
    anyhow::bail!("package currently supports only native Windows x64")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn no_replace_preserves_both_files_and_the_original_os_cause() {
        let area = tempfile::tempdir().unwrap();
        let source = area.path().join("complete");
        let winner = area.path().join("winner");
        fs::write(&source, b"complete prepared bytes").unwrap();
        fs::write(&winner, b"competing winner").unwrap();

        let error = move_no_replace(&source, &winner).unwrap_err();
        let cause = error
            .downcast_ref::<std::io::Error>()
            .expect("typed OS error");
        assert!(matches!(cause.raw_os_error(), Some(80 | 183)));
        assert_eq!(fs::read(source).unwrap(), b"complete prepared bytes");
        assert_eq!(fs::read(winner).unwrap(), b"competing winner");
    }

    #[test]
    fn abort_retains_primary_and_cleanup_os_causes_at_the_owned_location() {
        let area = tempfile::tempdir().unwrap();
        let target =
            CheckedTarget::resolve(&area.path().join("candidate"), "output directory").unwrap();
        let stage = Stage::beside(&target).unwrap();
        let owned = stage.directory.as_ref().unwrap().path().to_path_buf();
        let held = OpenOptions::new()
            .read(true)
            .custom_flags(0x0200_0000)
            .share_mode(0x0000_0003)
            .open(&owned)
            .unwrap();
        let other = area.path().join(".bown-stage-another-owner");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("keep"), b"other owner's bytes").unwrap();

        let error = stage.abort(std::io::Error::from_raw_os_error(1117).into());
        let failure = error
            .downcast_ref::<OperationFailure>()
            .expect("structured dual failure");
        assert_eq!(
            failure
                .primary
                .downcast_ref::<std::io::Error>()
                .unwrap()
                .raw_os_error(),
            Some(1117)
        );
        assert_eq!(failure.cleanup.action, "remove staging directory");
        assert_eq!(failure.cleanup.path, owned);
        assert!(failure.cleanup.cause.raw_os_error().is_some());
        assert!(format!("{error:#}").contains("temporary material may remain"));
        assert!(owned.is_dir());
        assert!(!target.final_path().exists());
        assert_eq!(
            fs::read(other.join("keep")).unwrap(),
            b"other owner's bytes"
        );
        drop(held);
        fs::remove_dir_all(owned).unwrap();
    }

    #[test]
    fn checked_handle_denies_writes_and_deletion_through_consumption() {
        let area = tempfile::tempdir().unwrap();
        let path = area.path().join("checked");
        fs::write(&path, b"abc").unwrap();
        let mut checked = CheckedFile::open(&path).unwrap();
        let mut byte = [0_u8; 1];
        checked.seek(SeekFrom::Start(1)).unwrap();
        checked.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"b");
        assert_eq!(
            OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        assert_eq!(fs::remove_file(&path).unwrap_err().raw_os_error(), Some(32));
        let mut same_handle = checked.into_file();
        same_handle.seek(SeekFrom::Start(0)).unwrap();
        same_handle.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"a");
        assert_eq!(
            fs::rename(&path, area.path().join("moved"))
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        assert_eq!(
            OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        drop(same_handle);
        fs::write(&path, b"released").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"released");
    }

    #[test]
    fn failed_explicit_cleanup_retains_a_drop_fallback_that_can_later_succeed() {
        let area = tempfile::tempdir().unwrap();
        let target =
            CheckedTarget::resolve(&area.path().join("candidate"), "output directory").unwrap();
        let mut stage = Stage::beside(&target).unwrap();
        let owned = stage.directory().to_path_buf();
        let held = OpenOptions::new()
            .read(true)
            .custom_flags(0x0200_0000)
            .share_mode(0x0000_0003)
            .open(&owned)
            .unwrap();
        let failure = stage.cleanup().unwrap_err();
        assert_eq!(failure.path, owned);
        assert!(owned.is_dir());
        drop(held);
        drop(stage);
        assert!(!owned.exists());
    }
}
