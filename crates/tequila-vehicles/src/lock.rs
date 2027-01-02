//! The Windows title can terminate without unwinding. Use a handle whose
//! exclusive sharing ends even in that case.
use anyhow::Result;
use std::{fs::File, path::Path};

pub(crate) struct Lock {
    _file: File,
    #[cfg(not(windows))]
    path: std::path::PathBuf,
}

pub(crate) fn acquire(path: &Path) -> Result<Lock> {
    if path.try_exists()? {
        crate::package::plain(path, false)?;
    }
    let mut opts = File::options();
    opts.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.create(true).truncate(false).share_mode(0);
    }
    #[cfg(not(windows))]
    opts.create_new(true);
    Ok(Lock {
        _file: opts.open(path)?,
        #[cfg(not(windows))]
        path: path.to_owned(),
    })
}

#[cfg(not(windows))]
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
