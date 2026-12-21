use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("storage-tests")
            .join(format!(
                "{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn paths(&self, name: &str) -> StoragePaths {
        StoragePaths {
            root: self.0.join(name),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn install_locations_cover_desktop_packages() {
    let f = Fixture::new();
    assert_eq!(
        installation_root(&f.0.join("Windows/FrpcPilot/frpcpilot.exe"), None, false).unwrap(),
        f.0.join("Windows/FrpcPilot")
    );
    assert_eq!(
        installation_root(&f.0.join("pilot/frpcpilot"), None, false).unwrap(),
        f.0.join("pilot")
    );
    assert_eq!(
        installation_root(
            &f.0.join(".mount_Pilot/usr/bin/frpcpilot"),
            Some(&f.0.join("apps/FrpcPilot.AppImage")),
            false
        )
        .unwrap(),
        f.0.join("apps")
    );
    assert_eq!(
        installation_root(
            &f.0.join("Applications/FrpcPilot.app/Contents/MacOS/frpcpilot"),
            None,
            true
        )
        .unwrap(),
        f.0.join("Applications/FrpcPilot-data")
    );
    assert!(installation_root(Path::new("relative/frpcpilot"), None, false).is_err());
}

#[tokio::test]
async fn fresh_install_and_exclusive_storage_lock() {
    let f = Fixture::new();
    let paths = f.paths("new");
    let storage = initialize(&paths).await.unwrap();
    assert!(paths.db().is_file());
    assert!(paths.run().is_dir());
    assert!(paths.logs().is_dir());
    assert!(paths.versions().is_dir());
    assert!(initialize(&paths).await.is_err());
    storage.pool.close().await;
    drop(storage.lock);
    let storage = initialize(&paths).await.unwrap();
    storage.pool.close().await;
}

#[cfg(target_os = "macos")]
#[test]
fn read_only_installation_prompts_to_move_the_app_in_finder() {
    let message = data_directory_error(
        Path::new("/Volumes/FrpcPilot/FrpcPilot-data/data"),
        io::ErrorKind::ReadOnlyFilesystem.into(),
    );
    assert!(message.contains("Finder"));
    assert!(message.contains("~/Applications"));
}
#[tokio::test]
async fn legacy_managed_download_paths_follow_the_installation() {
    use super::{StoragePaths, initialize};

    let old_root = tempfile::tempdir().unwrap();
    let new_root = tempfile::tempdir().unwrap();
    let paths = StoragePaths::from_root(new_root.path());
    let storage = initialize(&paths).await.unwrap();
    let relative = "frp/versions/v0.72.0-windows_amd64/frpc.exe";
    let old = old_root.path().join(relative);
    sqlx::query("INSERT INTO frp_downloads (version, os, arch, platform, file_name, frpc_path) VALUES ('v0.72.0', 'windows', 'amd64', 'windows_amd64', 'frpc.exe', ?)")
        .bind(old.to_string_lossy().as_ref())
        .execute(&storage.pool)
        .await
        .unwrap();
    drop(storage);

    let storage = initialize(&paths).await.unwrap();
    let stored: String = sqlx::query_scalar("SELECT frpc_path FROM frp_downloads")
        .fetch_one(&storage.pool)
        .await
        .unwrap();
    assert_eq!(stored, relative);
    let rows = crate::frp_release::installed(&storage.pool, &paths)
        .await
        .unwrap();
    assert_eq!(
        std::path::PathBuf::from(rows[0].frpc_path.as_ref().unwrap()),
        new_root.path().join(relative)
    );
}
