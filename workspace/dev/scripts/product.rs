use anyhow::{Context, Result};

// The developer package has a separate, unpublished version.
pub fn version() -> Result<String> {
    let manifest: toml::Value = toml::from_str(include_str!("../../Cargo.toml"))?;
    manifest["workspace"]["package"]["version"]
        .as_str()
        .map(str::to_owned)
        .context("missing product version")
}
