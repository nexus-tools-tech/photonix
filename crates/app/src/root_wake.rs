//! Editor → Root wake events for event-driven maintenance and selective invalidation.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootWakeEvent {
    /// Cursor or selection moved — status bar may need refresh.
    CursorOrSelection,
    /// Buffer text changed — tabs dirty, aux panels, LSP sync.
    BufferEdit,
}

pub type RootWakeTx = Sender<RootWakeEvent>;
pub type RootWakeRx = Receiver<RootWakeEvent>;

pub fn channel() -> (RootWakeTx, RootWakeRx) {
    mpsc::channel()
}

#[derive(Debug, Clone)]
pub enum MaintenanceWake {
    Editor(RootWakeEvent),
    FileWatch(crate::file_watch::FileWatchEvent),
}

pub type MaintenanceTx = SyncSender<MaintenanceWake>;
pub type MaintenanceRx = Receiver<MaintenanceWake>;

pub fn maintenance_channel() -> (MaintenanceTx, MaintenanceRx) {
    mpsc::sync_channel(256)
}

/// Merge editor + file-watch receivers into one blocking channel (zero idle polling).
pub fn spawn_maintenance_mux(
    editor_rx: RootWakeRx,
    file_rx: Receiver<crate::file_watch::FileWatchEvent>,
) -> MaintenanceRx {
    let (tx, rx) = maintenance_channel();
    let editor_tx = tx.clone();
    let file_tx = tx;
    thread::spawn(move || {
        while let Ok(ev) = editor_rx.recv() {
            if editor_tx.send(MaintenanceWake::Editor(ev)).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        while let Ok(ev) = file_rx.recv() {
            if file_tx.send(MaintenanceWake::FileWatch(ev)).is_err() {
                break;
            }
        }
    });
    rx
}

#[derive(Debug)]
pub enum WakeReason {
    Editor(RootWakeEvent),
    FileWatch(crate::file_watch::FileWatchEvent),
    Timeout,
    Shutdown,
}

/// Block until a merged maintenance event or optional timeout (tail-follow only).
pub fn wait_for_wake(
    maintenance_rx: &Mutex<MaintenanceRx>,
    timeout: Option<Duration>,
) -> WakeReason {
    let rx = maintenance_rx.lock().unwrap();
    match timeout {
        Some(t) => match rx.recv_timeout(t) {
            Ok(MaintenanceWake::Editor(ev)) => WakeReason::Editor(ev),
            Ok(MaintenanceWake::FileWatch(ev)) => WakeReason::FileWatch(ev),
            Err(RecvTimeoutError::Timeout) => WakeReason::Timeout,
            Err(RecvTimeoutError::Disconnected) => WakeReason::Shutdown,
        },
        None => match rx.recv() {
            Ok(MaintenanceWake::Editor(ev)) => WakeReason::Editor(ev),
            Ok(MaintenanceWake::FileWatch(ev)) => WakeReason::FileWatch(ev),
            Err(_) => WakeReason::Shutdown,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_without_timeout_blocks_until_event() {
        let (tx, rx) = channel();
        let mux = spawn_maintenance_mux(rx, mpsc::channel().1);
        let mux = Mutex::new(mux);
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            let _ = tx.send(RootWakeEvent::CursorOrSelection);
        });
        let reason = wait_for_wake(&mux, None);
        handle.join().unwrap();
        assert!(matches!(
            reason,
            WakeReason::Editor(RootWakeEvent::CursorOrSelection)
        ));
    }

    #[test]
    fn timeout_returns_when_no_events() {
        let (_tx, rx) = channel();
        let mux = Mutex::new(spawn_maintenance_mux(rx, mpsc::channel().1));
        let reason = wait_for_wake(&mux, Some(Duration::from_millis(30)));
        assert!(matches!(reason, WakeReason::Timeout));
    }

    #[test]
    fn file_watch_wakes_without_editor_event() {
        let (_etx, erx) = channel();
        let (ftx, frx) = mpsc::channel();
        let mux = Mutex::new(spawn_maintenance_mux(erx, frx));
        let path = std::path::PathBuf::from("test.txt");
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            let _ = ftx.send(crate::file_watch::FileWatchEvent::FileChanged(path));
        });
        let reason = wait_for_wake(&mux, None);
        handle.join().unwrap();
        assert!(matches!(reason, WakeReason::FileWatch(_)));
    }
}
