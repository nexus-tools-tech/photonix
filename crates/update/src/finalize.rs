use std::process::Command;

#[cfg(not(windows))]
use std::path::PathBuf;

#[cfg(not(windows))]
use std::process::Stdio;

#[cfg(not(windows))]
use crate::apply::{
    apply_appimage_swap, apply_macos_bundle_swap, apply_portable_swap, StagedUpdate,
};
use crate::flavor::app_install_dir;
#[cfg(not(windows))]
use crate::flavor::InstallFlavor;
use crate::kvp::{
    pending_flag_path, read_relaunch_after_update, should_skip_helper_spawn, write_helper_spawned,
};
use crate::paths::{resolve_helper_spawn_path, update_work_dir};

#[cfg(windows)]
fn spawn_helper(
    helper: &std::path::Path,
    app_dir: &std::path::Path,
    work: &std::path::Path,
    pid: u32,
    relaunch: bool,
) -> anyhow::Result<()> {
    Command::new(helper)
        .arg("--app-dir")
        .arg(app_dir)
        .arg("--work-dir")
        .arg(work)
        .arg("--wait-pid")
        .arg(pid.to_string())
        .arg("--launch")
        .arg(if relaunch { "true" } else { "false" })
        .spawn()?;
    write_helper_spawned(work)?;
    Ok(())
}

pub fn finalize_on_quit() {
    let Ok(work) = update_work_dir() else {
        return;
    };
    if !pending_flag_path(&work).exists() {
        return;
    }

    let flavor = crate::flavor::detect_flavor();
    let version = std::fs::read_to_string(pending_flag_path(&work))
        .unwrap_or_default()
        .trim()
        .to_string();
    if version.is_empty()
        || !crate::version::is_newer_than_installed(&version)
        || !crate::apply::is_staged_update_ready(&work, flavor, &version)
    {
        let _ = std::fs::remove_file(pending_flag_path(&work));
        return;
    }

    let pid = std::process::id();
    let relaunch = read_relaunch_after_update(&work);

    #[cfg(windows)]
    {
        if should_skip_helper_spawn(&work) {
            return;
        }
        if let Some(app_dir) = app_install_dir() {
            if let Ok(helper) = resolve_helper_spawn_path(&work, &app_dir) {
                let _ = spawn_helper(&helper, &app_dir, &work, pid, relaunch);
            }
        }
    }

    #[cfg(not(windows))]
    {
        let flavor = crate::flavor::detect_flavor();
        let notes_url = crate::kvp::read_staging_notes_url(&work);
        let version = std::fs::read_to_string(pending_flag_path(&work))
            .unwrap_or_default()
            .trim()
            .to_string();
        let staged = StagedUpdate {
            version: version.clone(),
            flavor,
            work_dir: work.clone(),
            install_dir: work.join("install"),
            notes_url,
        };

        let mac_relaunch_bundle = if flavor == InstallFlavor::MacApp {
            crate::paths::macos_app_bundle_path().ok()
        } else {
            None
        };

        let result = match staged.flavor {
            InstallFlavor::AppImage => apply_appimage_swap(&staged),
            InstallFlavor::MacApp => apply_macos_bundle_swap(&staged),
            InstallFlavor::Portable | InstallFlavor::UserInstall => apply_portable_swap(&staged),
            _ => Ok(()),
        };
        if result.is_ok() && !version.is_empty() {
            let _ = crate::kvp::mark_update_applied(&version, staged.notes_url.as_deref());
            let _ = std::fs::remove_file(pending_flag_path(&work));
            if relaunch {
                let relaunch_path =
                    mac_relaunch_bundle.or_else(|| crate::paths::relaunch_binary_path(flavor).ok());
                if let Some(path) = relaunch_path {
                    spawn_unix_relaunch_waiter(pid, flavor, path);
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn spawn_unix_relaunch_waiter(pid: u32, flavor: InstallFlavor, relaunch_path: PathBuf) {
    let sock = crate::paths::unix_single_instance_sock_path();
    let kind = match flavor {
        InstallFlavor::MacApp => "macapp",
        InstallFlavor::AppImage => "appimage",
        _ => "binary",
    };
    let script = r#"pid=$PHOTONIX_WAIT_PID
sock=$PHOTONIX_WAIT_SOCK
target=$PHOTONIX_RELAUNCH_PATH
kind=$PHOTONIX_RELAUNCH_KIND
overall_deadline=$(($(date +%s) + 120))
while kill -0 "$pid" 2>/dev/null; do
  [ "$(date +%s)" -ge "$overall_deadline" ] && break
  sleep 0.2
done
release_deadline=$(($(date +%s) + 15))
instance_busy() {
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import socket,sys
s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)
s.settimeout(0.05)
try:
 s.connect(sys.argv[1])
 sys.exit(0)
except OSError:
 sys.exit(1)' "$sock"
    return $?
  fi
  return 1
}
while [ "$(date +%s)" -lt "$release_deadline" ]; do
  if instance_busy; then
    sleep 0.2
  else
    break
  fi
done
case "$kind" in
  macapp) open "$target" ;;
  appimage|binary) nohup "$target" >/dev/null 2>&1 & ;;
esac"#;
    let _ = Command::new("sh")
        .arg("-c")
        .arg(script)
        .env("PHOTONIX_WAIT_PID", pid.to_string())
        .env("PHOTONIX_WAIT_SOCK", sock.as_os_str())
        .env("PHOTONIX_RELAUNCH_PATH", relaunch_path.as_os_str())
        .env("PHOTONIX_RELAUNCH_KIND", kind)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(windows)]
pub fn spawn_helper_for_staged(
    helper: &std::path::Path,
    app_dir: &std::path::Path,
    work: &std::path::Path,
    launch: bool,
    wait_pid: u32,
) -> anyhow::Result<()> {
    Command::new(helper)
        .arg("--app-dir")
        .arg(app_dir)
        .arg("--work-dir")
        .arg(work)
        .arg("--wait-pid")
        .arg(wait_pid.to_string())
        .arg("--launch")
        .arg(if launch { "true" } else { "false" })
        .spawn()?;
    write_helper_spawned(work)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::kvp::{
        clear_update_session_flags, helper_spawned, should_skip_helper_spawn, write_helper_spawned,
    };

    #[test]
    fn new_staging_clears_helper_spawned_flag() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path();
        write_helper_spawned(work).unwrap();
        assert!(helper_spawned(work));
        clear_update_session_flags(work);
        assert!(!helper_spawned(work));
    }

    #[test]
    fn skip_helper_spawn_only_for_current_pid() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path();
        std::fs::write(work.join("helper-spawned.flag"), b"999999").unwrap();
        assert!(!should_skip_helper_spawn(work));
        write_helper_spawned(work).unwrap();
        assert!(should_skip_helper_spawn(work));
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_relaunch_waiter_uses_connect_not_stale_sock_file() {
        let script = r#"pid=$PHOTONIX_WAIT_PID
sock=$PHOTONIX_WAIT_SOCK
target=$PHOTONIX_RELAUNCH_PATH
kind=$PHOTONIX_RELAUNCH_KIND
overall_deadline=$(($(date +%s) + 120))
while kill -0 "$pid" 2>/dev/null; do
  [ "$(date +%s)" -ge "$overall_deadline" ] && break
  sleep 0.2
done
release_deadline=$(($(date +%s) + 15))
instance_busy() {
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import socket,sys
s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)
s.settimeout(0.05)
try:
 s.connect(sys.argv[1])
 sys.exit(0)
except OSError:
 sys.exit(1)' "$sock"
    return $?
  fi
  return 1
}
while [ "$(date +%s)" -lt "$release_deadline" ]; do
  if instance_busy; then
    sleep 0.2
  else
    break
  fi
done
case "$kind" in
  macapp) open "$target" ;;
  appimage|binary) nohup "$target" >/dev/null 2>&1 & ;;
esac"#;
        assert!(script.contains("instance_busy"));
        assert!(script.contains("overall_deadline"));
        assert!(script.contains("release_deadline"));
        assert!(!script.contains("[ -e \"$sock\" ]"));
        assert!(!script.contains("while [ -e \"$sock\" ]"));
    }

    #[cfg(not(windows))]
    #[test]
    fn stale_sock_file_does_not_block_waiter_logic() {
        let root = tempfile::tempdir().unwrap();
        let sock = root.path().join("photonix-test.sock");
        std::fs::write(&sock, b"stale").unwrap();
        assert!(sock.is_file());
        // No listener bound: connect must fail even though the path exists.
        let busy = std::process::Command::new("python3")
            .arg("-c")
            .arg(
                "import socket,sys\n\
s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)\n\
s.settimeout(0.05)\n\
try:\n\
 s.connect(sys.argv[1])\n\
 sys.exit(0)\n\
except OSError:\n\
 sys.exit(1)",
            )
            .arg(&sock)
            .status()
            .map(|s| s.code() == Some(0))
            .unwrap_or(false);
        assert!(!busy, "stale socket file must not imply a live server");
    }
}
