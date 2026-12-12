//! Persist agent conversation in workspace `.photonix/agent-session.json`.

use photonix_ai::AgentSession;
use photonix_workspace::Workspace;

const MAX_STORED_MESSAGES: usize = 80;

pub fn load_session(workspace: &Workspace) -> AgentSession {
    let path = workspace.photonix_dir().join("agent-session.json");
    if !path.exists() {
        return AgentSession::default();
    }
    let Ok(bytes) = std::fs::read(path) else {
        return AgentSession::default();
    };
    let Ok(mut session) = serde_json::from_slice::<AgentSession>(&bytes) else {
        return AgentSession::default();
    };
    session.sanitize_tool_history();
    if session.messages.len() > MAX_STORED_MESSAGES {
        let drop = session.messages.len() - MAX_STORED_MESSAGES;
        session.messages.drain(0..drop);
    }
    session
}

pub fn save_session(workspace: &Workspace, session: &AgentSession) {
    let dir = workspace.photonix_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("agent-session.json");
    let mut to_save = session.clone();
    to_save.sanitize_tool_history();
    if to_save.messages.len() > MAX_STORED_MESSAGES {
        let drop = to_save.messages.len() - MAX_STORED_MESSAGES;
        to_save.messages.drain(0..drop);
    }
    to_save.sanitize_tool_history();
    if let Ok(json) = serde_json::to_vec_pretty(&to_save) {
        let _ = std::fs::write(path, json);
    }
}

pub fn clear_session(workspace: &Workspace) {
    let path = workspace.photonix_dir().join("agent-session.json");
    let _ = std::fs::remove_file(path);
}
