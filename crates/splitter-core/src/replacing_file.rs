use crate::error::{Result, SplitterError};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// A file written next to its place and moved there only once it is complete, so that a crash or
/// a failed run never leaves it half written: the previous version stays until the new one is
/// whole. Dropped without `replace`, it leaves nothing behind.
pub struct ReplacingFile {
    target: PathBuf,
    partial: PathBuf,
    writer: Option<BufWriter<File>>,
    replaced: bool,
}

impl ReplacingFile {
    const PARTIAL_EXTENSION: &'static str = "partial";

    pub fn create(target: &Path) -> Result<Self> {
        let partial = Self::partial_path(target);
        let file = File::create(&partial).map_err(|error| SplitterError::io(target, error))?;
        Ok(Self {
            target: target.to_path_buf(),
            partial,
            writer: Some(BufWriter::new(file)),
            replaced: false,
        })
    }

    /// Writes the whole content and puts it in place.
    pub fn write_all_to(target: &Path, content: &[u8]) -> Result<()> {
        let mut file = Self::create(target)?;
        file.write_all(content)
            .map_err(|error| SplitterError::io(target, error))?;
        file.replace()
    }

    /// Puts the written content in place of the target, once it is on the disk.
    pub fn replace(mut self) -> Result<()> {
        let failed = |error| SplitterError::io(&self.target, error);
        let writer = self.writer.take().expect("a file is replaced only once");
        let file = writer
            .into_inner()
            .map_err(|error| failed(error.into_error()))?;
        file.sync_all().map_err(failed)?;
        drop(file);
        std::fs::rename(&self.partial, &self.target).map_err(failed)?;
        self.replaced = true;
        Ok(())
    }

    /// A name next to the target that no other program writing the same target uses.
    fn partial_path(target: &Path) -> PathBuf {
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        target.with_file_name(format!(
            ".{name}.{}.{}",
            std::process::id(),
            Self::PARTIAL_EXTENSION
        ))
    }

    fn writer(&mut self) -> &mut BufWriter<File> {
        self.writer
            .as_mut()
            .expect("written only before it is replaced")
    }
}

impl Write for ReplacingFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.writer().write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.writer().flush()
    }
}

impl Drop for ReplacingFile {
    fn drop(&mut self) {
        if !self.replaced {
            drop(self.writer.take());
            // Nothing to report: the target is untouched, only the partial copy goes.
            let _ = std::fs::remove_file(&self.partial);
        }
    }
}
