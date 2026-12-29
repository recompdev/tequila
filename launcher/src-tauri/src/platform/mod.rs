use std::path::Path;

use anyhow::Result;

#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
pub(crate) use windows::dll_search;

#[cfg(target_os = "linux")]
pub(crate) mod linux;

/// Opens an http/https URL in the user's default browser.
pub(crate) fn open_url(url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        use anyhow::Context as _;
        let explorer = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        crate::process::command(explorer)
            .arg(url)
            .spawn()
            .context("Opening the link in your browser")?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        linux::open_url(url)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        use anyhow::Context as _;
        crate::process::command("open")
            .arg(url)
            .spawn()
            .context("Opening the link in your browser")?;
        Ok(())
    }
}

/// Opens a directory in the system file manager.
pub(crate) fn open_folder(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use anyhow::Context as _;
        let explorer = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        crate::process::command(explorer)
            .arg(path)
            .spawn()
            .context("Opening folder")?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        linux::open_folder(path)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        use anyhow::Context as _;
        crate::process::command("open")
            .arg(path)
            .spawn()
            .context("Opening folder")?;
        Ok(())
    }
}

/// Reveals a file inside its parent folder (selecting it where the file manager supports it).
pub(crate) fn show_in_folder(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use anyhow::Context as _;
        use std::os::windows::process::CommandExt;
        let explorer = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        // (Explorer wants the quotes around the path alone.)
        crate::process::command(explorer)
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .context("Showing file in Explorer")?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        linux::show_in_folder(path)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        use anyhow::Context as _;
        crate::process::command("open")
            .args(["-R"])
            .arg(path)
            .spawn()
            .context("Showing file in Finder")?;
        Ok(())
    }
}
