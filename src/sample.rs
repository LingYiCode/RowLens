//! Self-contained demo. Use a fresh temporary folder for every run so that
//! opening the sample never writes to an existing project or user directory.
use std::fs;

use anyhow::Result;
use tempfile::TempDir;

pub const BEFORE: &str = "orders-before.csv";
pub const AFTER: &str = "orders-after.csv";
pub const KEYS: [&str; 2] = ["订单号", "明细编号"];

pub fn create() -> Result<TempDir> {
    // The Windows walkthrough must work with the same fallback as comparison.
    #[cfg(windows)]
    let folder = reconcile::temporary_workspace(None)?;
    #[cfg(not(windows))]
    let folder = tempfile::Builder::new().prefix("rowlens-demo-").tempdir()?;
    fs::write(
        folder.path().join(BEFORE),
        include_bytes!("../examples/orders-before.csv"),
    )?;
    fs::write(
        folder.path().join(AFTER),
        include_bytes!("../examples/orders-after.csv"),
    )?;
    Ok(folder)
}
