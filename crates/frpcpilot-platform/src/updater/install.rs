use std::{
    fs, io,
    path::{Path, PathBuf},
};

use frpcpilot_core::{HttpClient, StoragePaths};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::LatestRelease;

const MAX_PACKAGE_SIZE: u64 = 256 * 1024 * 1024;

pub struct StagedUpdate {
    stage: TempDir,
    sha256: String,
}

impl LatestRelease {
    pub async fn download(
        &self,
        http: &HttpClient,
        paths: &StoragePaths,
    ) -> Result<Option<StagedUpdate>, String> {
        if cfg!(debug_assertions) || std::env::var_os("APPIMAGE").is_some() {
            return Ok(None);
        }
        let Some(download) = &self.download else {
            return Ok(None);
        };
        if download.size > MAX_PACKAGE_SIZE {
            return Err("FrpcPilot update package is too large".into());
        }
        let stage = tempfile::Builder::new()
            .prefix("frpcpilot-update-")
            .tempdir_in(paths.tmp())
            .map_err(|error| error.to_string())?;
        let package = stage.path().join("package");
        http.download_to_file(
            std::slice::from_ref(&download.url),
            &package,
            download.size,
            |_, _| {},
        )
        .await
        .map_err(|error| error.to_string())?;
        verify(&package, &download.sha256).map_err(|error| error.to_string())?;
        Ok(Some(StagedUpdate {
            stage,
            sha256: download.sha256.clone(),
        }))
    }
}

fn verify(package: &Path, expected: &str) -> io::Result<()> {
    let mut digest = Sha256::new();
    io::copy(&mut fs::File::open(package)?, &mut digest)?;
    if format!("{:x}", digest.finalize()) == expected {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FrpcPilot update checksum mismatch",
        ))
    }
}

impl StagedUpdate {
    pub fn install(&self) -> io::Result<PathBuf> {
        let package = self.stage.path().join("package");
        verify(&package, &self.sha256)?;
        replace(&package, self.stage.path())
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn replace(package: &Path, stage: &Path) -> io::Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let output = stage.join("new-frpcpilot");
    extract_executable(package, &output)?;
    replace_executable(&executable, &output)?;
    Ok(executable)
}

#[cfg(target_os = "linux")]
fn replace_executable(_executable: &Path, output: &Path) -> io::Result<()> {
    self_replace::self_replace(output)
}

#[cfg(windows)]
fn replace_executable(executable: &Path, output: &Path) -> io::Result<()> {
    let parent = executable
        .parent()
        .ok_or_else(|| io::Error::other("Missing FrpcPilot installation directory"))?;
    let backup = tempfile::Builder::new()
        .prefix("frpcpilot-recovery-")
        .suffix(".exe")
        .tempfile_in(parent)?
        .into_temp_path();
    fs::copy(executable, &backup)?;
    fs::OpenOptions::new()
        .write(true)
        .open(&backup)?
        .sync_all()?;
    if let Err(error) = self_replace::self_replace(output) {
        // The Windows library can fail after renaming the running executable.
        let restore = executable.try_exists().and_then(|intact| {
            if intact {
                Ok(())
            } else {
                fs::rename(&backup, executable)
            }
        });
        if let Err(restore) = restore {
            let location = backup.keep().map_err(io::Error::other)?;
            return Err(io::Error::other(format!(
                "{error}. Could not restore FrpcPilot from {}: {restore}",
                location.display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
fn copy_executable(mut entry: impl io::Read, output: &Path) -> io::Result<()> {
    use io::Read as _;
    let mut file = fs::File::create(output)?;
    let bytes = io::copy(&mut entry.by_ref().take(MAX_PACKAGE_SIZE + 1), &mut file)?;
    if bytes == 0 || bytes > MAX_PACKAGE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid FrpcPilot executable size",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    file.sync_all()
}

#[cfg(windows)]
fn extract_executable(package: &Path, output: &Path) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(package)?).map_err(io::Error::other)?;
    let entry = archive.by_name("frpcpilot.exe").map_err(io::Error::other)?;
    if !entry.is_file() || entry.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Windows update bundle",
        ));
    }
    copy_executable(entry, output)
}

#[cfg(target_os = "linux")]
fn extract_executable(package: &Path, output: &Path) -> io::Result<()> {
    use io::Read as _;
    let decoder = flate2::read::GzDecoder::new(fs::File::open(package)?);
    let mut archive = tar::Archive::new(decoder.take(2 * MAX_PACKAGE_SIZE));
    for entry in archive.entries()? {
        let entry = entry?;
        if entry.header().entry_type().is_file() && entry.path()? == Path::new("frpcpilot") {
            return copy_executable(entry, output);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "Missing Linux update executable",
    ))
}

#[cfg(target_os = "macos")]
fn replace(package: &Path, stage: &Path) -> io::Result<PathBuf> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt as _, process::Command};

    fn run(command: &mut Command) -> io::Result<()> {
        let result = command.output()?;
        if result.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                String::from_utf8_lossy(&result.stderr).into_owned(),
            ))
        }
    }

    let executable = std::env::current_exe()?;
    let current = executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| io::Error::other("FrpcPilot.app bundle was not found"))?;
    let parent = current
        .parent()
        .ok_or_else(|| io::Error::other("Missing app directory"))?;
    let swap = tempfile::Builder::new()
        .prefix(".frpcpilot-update-")
        .tempdir_in(parent)?;
    let mount = stage.join("mounted");
    fs::create_dir_all(&mount)?;
    let image = stage.join("FrpcPilot.dmg");
    if !image.is_file() {
        fs::hard_link(package, &image)?;
    }
    run(Command::new("/usr/bin/hdiutil")
        .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
        .arg(&mount)
        .arg(&image))?;
    let app = swap.path().join("FrpcPilot.app");
    let copy = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("FrpcPilot.app"))
        .arg(&app));
    let detach = run(Command::new("/usr/bin/hdiutil").arg("detach").arg(&mount));
    copy?;
    detach?;
    run(Command::new("/usr/bin/codesign")
        .args([
            "--verify",
            "--deep",
            "--strict",
            "-R=identifier \"com.frpcpilot.app\"",
        ])
        .arg(&app))?;
    if !app.join("Contents/MacOS/frpcpilot").is_file() {
        return Err(io::Error::other("Missing executable in FrpcPilot.app"));
    }
    let old = CString::new(current.as_os_str().as_bytes())?;
    let new = CString::new(app.as_os_str().as_bytes())?;
    // Swap the complete bundles in one operation on the same volume.
    if unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            old.as_ptr(),
            libc::AT_FDCWD,
            new.as_ptr(),
            libc::RENAME_SWAP,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(current.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_modified_update_package() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("package");
        let bytes = b"FrpcPilot release package";
        let expected = format!("{:x}", Sha256::digest(bytes));
        fs::write(&package, bytes).unwrap();
        verify(&package, &expected).unwrap();
        fs::write(&package, b"modified").unwrap();
        assert_eq!(
            verify(&package, &expected).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[cfg(windows)]
    #[test]
    fn extracts_only_the_windows_executable() {
        use io::Write as _;
        use zip::write::SimpleFileOptions;

        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("package");
        let mut archive = zip::ZipWriter::new(fs::File::create(&package).unwrap());
        archive
            .start_file("LICENSE", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"license").unwrap();
        archive
            .start_file("frpcpilot.exe", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"test executable").unwrap();
        archive.finish().unwrap();

        let output = dir.path().join("new-frpcpilot");
        extract_executable(&package, &output).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"test executable");
        assert!(!dir.path().join("LICENSE").exists());
    }

    #[cfg(windows)]
    #[test]
    fn replaces_running_windows_executable() {
        use std::os::windows::process::CommandExt as _;
        use std::process::Command;

        const CHILD: &str = "FRPCPILOT_TEST_REPLACE_CHILD";
        const MARKER: &[u8] = b"FrpcPilot replacement test";
        let executable = std::env::current_exe().unwrap();
        if let Some(candidate) = std::env::var_os(CHILD) {
            let replacement = executable.with_file_name(candidate);
            let result = replace_executable(&executable, &replacement);
            assert_eq!(result.is_ok(), replacement.is_file());
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let installed = dir.path().join("FrpcPilot test.exe");
        let replacement = dir.path().join("replacement.exe");
        fs::copy(&executable, &installed).unwrap();
        let mut bytes = fs::read(&executable).unwrap();
        bytes.extend_from_slice(MARKER);
        fs::write(&replacement, &bytes).unwrap();

        for (candidate, installed_new) in [("missing.exe", false), ("replacement.exe", true)] {
            let result = Command::new(&installed)
                .args([
                    "--exact",
                    "updater::install::tests::replaces_running_windows_executable",
                ])
                .env(CHILD, candidate)
                .creation_flags(0x0800_0000)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                fs::read(&installed).unwrap().ends_with(MARKER),
                installed_new
            );
        }
    }
}
