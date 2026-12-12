//! End-to-end portable swap test (file-level; helper spawn path validation).

#[cfg(windows)]
#[test]
fn portable_swap_e2e_preserves_data_and_updates_binary() {
    use photonix_update::{resolve_helper_spawn_path, swap_portable_into};

    let root = tempfile::tempdir().unwrap();
    let app_dir = root.path().join("app");
    let work = root.path().join("work");
    let install_dir = work.join("install");
    std::fs::create_dir_all(app_dir.join("data")).unwrap();
    std::fs::write(app_dir.join("data/secrets.toml"), b"secret=1").unwrap();
    std::fs::write(app_dir.join("photonix.exe"), b"old-exe").unwrap();
    std::fs::write(app_dir.join("photonix-update-helper.exe"), b"old-helper").unwrap();

    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("photonix.exe"), b"new-exe").unwrap();
    std::fs::write(
        install_dir.join("photonix-update-helper.exe"),
        b"new-helper",
    )
    .unwrap();
    std::fs::create_dir_all(install_dir.join("data")).unwrap();
    std::fs::write(install_dir.join("data/secrets.toml"), b"ignored").unwrap();

    let helper = resolve_helper_spawn_path(&work, &app_dir).unwrap();
    assert_eq!(
        helper,
        work.join(format!("helper-run-{}.exe", std::process::id()))
    );
    assert_ne!(helper, app_dir.join("photonix-update-helper.exe"));

    swap_portable_into(&app_dir, &install_dir).unwrap();

    assert_eq!(
        std::fs::read(app_dir.join("data/secrets.toml")).unwrap(),
        b"secret=1"
    );
    assert_eq!(
        std::fs::read(app_dir.join("photonix.exe")).unwrap(),
        b"new-exe"
    );
    assert_eq!(
        std::fs::read(app_dir.join("photonix-update-helper.exe")).unwrap(),
        b"new-helper"
    );
}

#[cfg(windows)]
#[test]
fn running_helper_cannot_be_overwritten_in_place() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("photonix-update-helper.exe");
    std::fs::write(&helper, b"live").unwrap();
    let _locked = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&helper)
        .unwrap();
    let staging = root.path().join("staging.exe");
    std::fs::write(&staging, b"new").unwrap();
    let copy_result = std::fs::copy(&staging, &helper);
    assert!(
        copy_result.is_err(),
        "copy over exclusively locked helper should fail on Windows"
    );
}

fn helper_test_binary() -> std::path::PathBuf {
    if let Ok(path) = std::env::var("CARGO_BIN_EXE_photonix-update-helper") {
        return std::path::PathBuf::from(path);
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug/photonix-update-helper.exe");
    assert!(
        path.is_file(),
        "build photonix-update-helper first: cargo build -p photonix-update-helper"
    );
    path
}

#[cfg(windows)]
#[test]
fn helper_subprocess_swap_e2e_preserves_data() {
    use photonix_update::resolve_helper_spawn_path;
    use std::process::Command;

    let helper_bin = helper_test_binary();

    let root = tempfile::tempdir().unwrap();
    let app_dir = root.path().join("app");
    let work = root.path().join("work");
    let install_dir = work.join("install");
    std::fs::create_dir_all(app_dir.join("data")).unwrap();
    std::fs::write(app_dir.join("data/secrets.toml"), b"secret=1").unwrap();
    std::fs::write(app_dir.join("photonix.exe"), b"old-exe").unwrap();
    std::fs::write(app_dir.join("photonix-update-helper.exe"), b"old-helper").unwrap();

    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("photonix.exe"), b"new-exe").unwrap();
    std::fs::write(
        install_dir.join("photonix-update-helper.exe"),
        b"new-helper",
    )
    .unwrap();

    let helper = resolve_helper_spawn_path(&work, &app_dir).unwrap();
    assert_eq!(
        helper,
        work.join(format!("helper-run-{}.exe", std::process::id()))
    );

    let mut waiter = Command::new("cmd")
        .args(["/C", "ping -n 2 127.0.0.1 > nul"])
        .spawn()
        .expect("spawn waiter");
    let pid = waiter.id();

    let status = Command::new(helper_bin)
        .arg("--app-dir")
        .arg(&app_dir)
        .arg("--work-dir")
        .arg(&work)
        .arg("--wait-pid")
        .arg(pid.to_string())
        .arg("--launch")
        .arg("false")
        .status()
        .expect("spawn helper");
    waiter.wait().expect("wait waiter");
    assert!(status.success(), "helper subprocess swap failed");
    assert!(!work.join("helper-spawned.flag").exists());

    assert_eq!(
        std::fs::read(app_dir.join("data/secrets.toml")).unwrap(),
        b"secret=1"
    );
    assert_eq!(
        std::fs::read(app_dir.join("photonix.exe")).unwrap(),
        b"new-exe"
    );
    assert_eq!(
        std::fs::read(app_dir.join("photonix-update-helper.exe")).unwrap(),
        b"new-helper"
    );
}
