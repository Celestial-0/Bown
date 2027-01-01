use crate::contract::{SourcePath, validate_windows_component};
use anyhow::{Context, ensure};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::{Builder, TempDir};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem as win;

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
        let parent = fs::canonicalize(parent).with_context(|| {
            format!("{label} parent does not exist: {}", diagnostic_path(parent))
        })?;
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
/// If initialization succeeds, the receipt's `cleanup_warning` field contains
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
            diagnostic_path(&self.path),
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

/// Leave `TempDir` cleanup enabled if explicit removal fails.
pub(crate) struct Stage {
    directory: TempDir,
    owner: u64,
    next_entry: usize,
}

pub(crate) struct StageEntry {
    owner: u64,
    index: usize,
}

impl Stage {
    pub(crate) fn beside(target: &CheckedTarget) -> anyhow::Result<Self> {
        static NEXT_OWNER: AtomicU64 = AtomicU64::new(0);
        Ok(Self {
            directory: Builder::new()
                .prefix(".bown-stage-")
                .tempdir_in(target.parent())
                .context("cannot create private staging directory beside output")?,
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            next_entry: 0,
        })
    }

    fn entry_path(&self, entry: &StageEntry) -> anyhow::Result<PathBuf> {
        ensure!(
            entry.owner == self.owner,
            "staged entry belongs to another operation"
        );
        Ok(self
            .directory
            .path()
            .join(format!("payload-{}.bin", entry.index)))
    }

    pub(crate) fn create_entry(&mut self) -> anyhow::Result<(StageEntry, File)> {
        let entry = StageEntry {
            owner: self.owner,
            index: self.next_entry,
        };
        self.next_entry += 1;
        let file = create_staged_file(self.entry_path(&entry)?)?;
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
        create_staged_file(self.directory.path().join(crate::ARCHIVE_FILE))
    }

    pub(crate) fn open_archive(&self) -> anyhow::Result<CheckedFile> {
        CheckedFile::open(&self.directory.path().join(crate::ARCHIVE_FILE))
    }

    pub(crate) fn create_inventory(&self) -> anyhow::Result<File> {
        create_staged_file(self.directory.path().join(crate::contract::INVENTORY_FILE))
    }

    fn cleanup(&mut self) -> Result<(), CleanupFailure> {
        let path = self.directory.path();
        fs::remove_dir_all(path).map_err(|cause| CleanupFailure {
            action: "remove staging directory",
            path: path.to_path_buf(),
            cause,
        })?;
        self.directory.disable_cleanup(true);
        Ok(())
    }

    pub(crate) fn abort(mut self, primary: anyhow::Error) -> anyhow::Error {
        match self.cleanup() {
            Ok(()) => primary,
            Err(cleanup) => OperationFailure { primary, cleanup }.into(),
        }
    }

    #[cfg(test)]
    pub(crate) fn before_move(&self, hook: impl FnOnce(&Path)) {
        hook(self.directory.path());
    }

    pub(crate) fn move_directory(mut self, target: CheckedTarget) -> anyhow::Result<()> {
        if let Err(primary) = move_no_replace(self.directory.path(), target.final_path()) {
            return Err(self.abort(primary));
        }
        self.directory.disable_cleanup(true);
        Ok(())
    }

    pub(crate) fn move_entry(
        mut self,
        entry: StageEntry,
        target: CheckedTarget,
        context: &'static str,
    ) -> anyhow::Result<Option<CleanupFailure>> {
        let result = self
            .entry_path(&entry)
            .and_then(|source| move_no_replace(&source, target.final_path()))
            .context(context);
        if let Err(primary) = result {
            return Err(self.abort(primary));
        }
        // After commit, cleanup failures become warnings.
        Ok(self.cleanup().err())
    }
}

fn create_staged_file(path: PathBuf) -> anyhow::Result<File> {
    Ok(OpenOptions::new().write(true).create_new(true).open(path)?)
}

fn diagnostic_path(path: &Path) -> std::borrow::Cow<'_, str> {
    let text = path.to_string_lossy();
    if text.contains(char::is_control) {
        format!("{path:?}").into()
    } else {
        text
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
                return Err(error).with_context(|| {
                    format!("path component does not exist: {}", diagnostic_path(path))
                });
            }
            Err(error) => return Err(error).context("cannot inspect path components"),
        }
    }
    Ok(())
}

pub(crate) fn resolve_input(root: &Path, source: &SourcePath) -> anyhow::Result<PathBuf> {
    let mut components = source.components().peekable();
    let mut current = root.to_path_buf();
    while let Some(component) = components.next() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)
            .with_context(|| format!("cannot read declared input path {:?}", source.as_str()))?;
        ensure!(
            !metadata.file_type().is_symlink() && !is_reparse_point(&metadata),
            "source path contains a symbolic link or Windows reparse point",
        );
        if components.peek().is_some() {
            ensure!(
                metadata.is_dir(),
                "source path component is not a directory"
            );
        }
    }
    // Canonicalizing on Unix would hide links from the descriptor walk.
    #[cfg(not(unix))]
    let current = fs::canonicalize(&current)
        .with_context(|| format!("cannot resolve declared input path {:?}", source.as_str()))?;
    ensure!(
        current.starts_with(root),
        "source path resolves outside the configuration/input directory",
    );
    ensure_regular_file_without_reparse(&current)
        .with_context(|| format!("declared input {:?} is not a regular file", source.as_str()))?;
    Ok(current)
}

pub(crate) fn ensure_regular_file_without_reparse(path: &Path) -> anyhow::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink() && !is_reparse_point(&metadata),
        "path is not a regular file or is a reparse point"
    );
    Ok(())
}

#[cfg(unix)]
fn open_input(path: &Path) -> io::Result<File> {
    use rustix::fd::{AsFd, OwnedFd};
    use rustix::fs::{CWD, Mode, OFlags, openat};

    // A component may change after preflight. Refuse links on every open and
    // use NONBLOCK so a substituted FIFO cannot stall the final open.
    let flags = OFlags::CLOEXEC | OFlags::NOFOLLOW;
    #[cfg(target_os = "linux")]
    let directory = flags | OFlags::DIRECTORY | OFlags::PATH;
    #[cfg(not(target_os = "linux"))]
    let directory = flags | OFlags::DIRECTORY | OFlags::RDONLY;
    let mut parent: Option<OwnedFd> = None;
    let mut components = path.components();
    let name = components.next_back().ok_or(io::ErrorKind::InvalidInput)?;
    for component in components {
        let base = parent.as_ref().map_or(CWD, AsFd::as_fd);
        parent = Some(openat(
            base,
            component.as_os_str(),
            directory,
            Mode::empty(),
        )?);
    }
    let base = parent.as_ref().map_or(CWD, AsFd::as_fd);
    Ok(openat(
        base,
        name.as_os_str(),
        flags | OFlags::RDONLY | OFlags::NONBLOCK,
        Mode::empty(),
    )?
    .into())
}

#[cfg(not(unix))]
fn open_input(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // A reparse point can replace the file after the component checks.
        options
            .custom_flags(win::FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(win::FILE_SHARE_READ);
    }
    options.open(path)
}

pub(crate) struct CheckedFile(File);

impl CheckedFile {
    pub(crate) fn open(path: &Path) -> anyhow::Result<Self> {
        reject_reparse_path_components(path)?;
        ensure_regular_file_without_reparse(path)?;
        let file = open_input(path).context("cannot open regular input file")?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file()
                && !metadata.file_type().is_symlink()
                && !is_reparse_point(&metadata),
            "opened input is not a regular file or is a reparse point"
        );
        #[cfg(not(unix))]
        reject_reparse_path_components(path)?;
        Ok(Self(file))
    }

    pub(crate) fn metadata(&self) -> io::Result<fs::Metadata> {
        self.0.metadata()
    }

    // Both hashes and ZIP inspection must use the same handle.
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
    metadata.file_attributes() & win::FILE_ATTRIBUTE_REPARSE_POINT != 0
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
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let source = wide(source);
    let destination = wide(destination);
    // std::fs::rename could overwrite a concurrent writer's output.
    let result = unsafe { win::MoveFileW(source.as_ptr(), destination.as_ptr()) };
    if result == 0 {
        return Err(std::io::Error::last_os_error())
            .context("could not finalize without replacing an existing output");
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn move_no_replace(source: &Path, destination: &Path) -> anyhow::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    // NOREPLACE maps to RENAME_EXCL on macOS. Plain rename could overwrite a winner.
    renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE)
        .map_err(io::Error::from)
        .context("could not finalize without replacing an existing output")
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn move_no_replace(_source: &Path, _destination: &Path) -> anyhow::Result<()> {
    anyhow::bail!("exclusive output finalization is unavailable on this platform")
}

#[test]
fn successful_cleanup_never_removes_a_reused_directory_on_drop() {
    let area = tempfile::tempdir().unwrap();
    let target = CheckedTarget::resolve(&area.path().join("candidate"), "output").unwrap();
    let mut stage = Stage::beside(&target).unwrap();
    let path = stage.directory.path().to_owned();
    stage.cleanup().unwrap();
    fs::create_dir(&path).unwrap();
    drop(stage);
    assert!(path.is_dir());
}

#[cfg(all(test, windows))]
pub(crate) fn hold_directory_against_deletion(path: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(win::FILE_FLAG_BACKUP_SEMANTICS)
        .share_mode(win::FILE_SHARE_READ | win::FILE_SHARE_WRITE)
        .open(path)
        .unwrap()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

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
        let owned = stage.directory.path().to_path_buf();
        let held = hold_directory_against_deletion(&owned);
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
        let owned = stage.directory.path().to_path_buf();
        let held = hold_directory_against_deletion(&owned);
        let failure = stage.cleanup().unwrap_err();
        assert_eq!(failure.path, owned);
        assert!(owned.is_dir());
        drop(held);
        drop(stage);
        assert!(!owned.exists());
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn checked_file_rejects_links_and_directories_and_preserves_missing_file_cause() {
        let area = tempfile::tempdir().unwrap();
        let root = area.path();
        let real = root.join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("input"), b"data").unwrap();
        symlink(&real, root.join("alias")).unwrap();
        symlink(real.join("input"), root.join("link")).unwrap();
        assert!(CheckedFile::open(&real.join("input")).is_ok());
        for path in ["real", "alias/input", "link", "alias/../real/input"] {
            assert!(CheckedFile::open(&root.join(path)).is_err(), "{path}");
        }
        let missing = CheckedFile::open(&root.join("missing")).err().unwrap();
        assert_eq!(
            missing.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::NotFound
        );
    }
}
