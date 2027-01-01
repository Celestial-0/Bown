use crate::contract::{Inventory, Target};
use crate::pe;
use rawzip::ReaderAt;
use std::collections::BTreeMap;
use std::ops::Range;

/// Result of reading the executable's static PE import directory.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportReport {
    /// The executable does not declare an import directory.
    Absent,
    /// Unique names in ASCII case-insensitive order. No thunks are followed.
    Complete(Vec<ImportAdvisory>),
    /// The image is malformed or exceeds a supported inspection limit.
    Incomplete,
    /// The candidate target has no supported static import scan.
    Unavailable,
}

/// One static import. This does not predict which file a loader would use.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportAdvisory {
    /// First spelling of the DLL name in the import directory.
    pub name: String,
    /// Location relative to the executable in the verified archive.
    pub location: ImportLocation,
}

/// Archive observations only. Windows can supply dependencies separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportLocation {
    /// A matching filename occurs in the executable's directory.
    BesideExecutable,
    /// A matching filename occurs only in other directories.
    Elsewhere,
    /// No matching filename appears in this archive.
    Missing,
    /// Windows API-set contract, which need not be an on-disk DLL.
    ApiSet,
}

pub(super) fn inspect(
    reader: &impl ReaderAt,
    range: Range<u64>,
    inventory: &Inventory,
) -> anyhow::Result<ImportReport> {
    if inventory.target() != Target::WindowsX64 {
        return Ok(ImportReport::Unavailable);
    }
    let names = match pe::imports(reader, range) {
        Ok(None) => return Ok(ImportReport::Absent),
        Ok(Some(names)) => names,
        Err(error) if error.is::<std::io::Error>() => return Err(error),
        Err(_) => return Ok(ImportReport::Incomplete),
    };
    let (parent, _) = split(inventory.executable().as_str());
    let mut locations = BTreeMap::new();
    for file in inventory.payload() {
        let (dir, name) = split(file.path().as_str());
        let key = name.to_ascii_lowercase();
        if dir.eq_ignore_ascii_case(parent) {
            locations.insert(key, ImportLocation::BesideExecutable);
        } else {
            locations.entry(key).or_insert(ImportLocation::Elsewhere);
        }
    }
    let imports = names
        .into_iter()
        .map(|(key, name)| {
            let location = if key.starts_with("api-ms-") || key.starts_with("ext-ms-") {
                ImportLocation::ApiSet
            } else {
                locations
                    .get(&key)
                    .copied()
                    .unwrap_or(ImportLocation::Missing)
            };
            ImportAdvisory { name, location }
        })
        .collect();
    Ok(ImportReport::Complete(imports))
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}
