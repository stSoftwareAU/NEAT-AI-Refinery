//! Shared helpers for the integration tests.
//!
//! Only fixtures live here — a throwaway directory guard, the corpus encoding,
//! repository paths and copies of the stored reference. The tests themselves
//! exercise the public library API rather than any private helper.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{env, fs};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A uniquely named temporary directory removed when the guard is dropped.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates a fresh temporary directory tagged with `label`.
    pub fn new(label: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "neat-ai-refinery-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
    }

    /// The directory itself.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `bytes` to `name` inside the directory and returns the path.
    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, bytes).expect("write temporary file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Encodes `values` the way the corpus stores them: native-endian `f32`.
pub fn encode(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// A file or directory of the repository this crate sits in.
pub fn repository(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits inside the workspace")
        .join(path)
}

/// The `stored_as` name of the result for two shards of 400 synthetic records.
pub const SYNTHETIC_STORED_AS: &str = "synthetic-2x400-sample-50.bin";

/// A fresh copy of the stored reference in `directory`.
pub fn copy_of_stored(directory: &Path) -> PathBuf {
    fs::create_dir_all(directory).expect("create the copy");
    for entry in fs::read_dir(repository("parity/golden")).expect("read the stored reference") {
        let entry = entry.expect("read the entry");
        fs::copy(entry.path(), directory.join(entry.file_name())).expect("copy a stored file");
    }
    directory.to_path_buf()
}

/// A copy of the stored reference in `directory`, with `edit` applied to the
/// first result whose `stored_as` is the one given — `None` for a result kept
/// as a checksum only.
pub fn edited_reference(
    directory: &Path,
    stored_as: Option<&str>,
    edit: impl FnOnce(&mut serde_json::Value),
) -> PathBuf {
    let copy = copy_of_stored(directory);
    let path = copy.join("reference.json");
    let mut index: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("read the index")).expect("parse it");
    let record = index["results"]
        .as_array_mut()
        .expect("results")
        .iter_mut()
        .find(|result| result["stored_as"].as_str() == stored_as)
        .expect("a result with that stored_as");
    edit(record);
    fs::write(&path, index.to_string()).expect("write the index");
    copy
}
