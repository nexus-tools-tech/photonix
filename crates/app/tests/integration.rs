//! Integration smoke tests for core/workspace integration with app types.

use photonix_ai::{build_inline_preview, AiOrchestrator, CompletionService, RewriteRequest};
use photonix_app::completion_from_user;
use photonix_app::session_store::{AppSession, TabState};
use photonix_core::{dedupe_lines, Buffer, LanguageHint};
use photonix_settings::UserSettings;
use photonix_workspace::Workspace;
use std::sync::atomic::AtomicBool;

#[test]
fn dedupe_lines_transaction() {
    let text = "a\na\nb\n";
    let mut buf = Buffer::from_text(text);
    let tx = dedupe_lines(text);
    buf.apply(tx).unwrap();
    assert_eq!(buf.materialize_text(), "a\nb\n");
}

#[test]
fn workspace_settings_overlay_from_toml() {
    let dir = tempfile::tempdir().unwrap();
    let photonix = dir.path().join(".photonix");
    std::fs::create_dir_all(&photonix).unwrap();
    std::fs::write(
        photonix.join("workspace.toml"),
        "[settings]\ntab_size = 2\ndefault_eol = \"lf\"\n",
    )
    .unwrap();
    let ws = Workspace::open(dir.path().to_path_buf());
    let overlay = ws.load_settings_overlay();
    assert_eq!(overlay.tab_size, 2);
}

#[test]
fn workspace_theme_overlay_from_toml() {
    let dir = tempfile::tempdir().unwrap();
    let photonix = dir.path().join(".photonix");
    std::fs::create_dir_all(&photonix).unwrap();
    std::fs::write(
        photonix.join("workspace.toml"),
        "[theme]\nname = \"photonix-high-contrast\"\nappearance = \"dark\"\n",
    )
    .unwrap();
    let ws = Workspace::open(dir.path().to_path_buf());
    let overlay = ws.load_theme_overlay().expect("theme overlay");
    assert_eq!(overlay.name.as_deref(), Some("photonix-high-contrast"));
}

#[test]
fn user_settings_default_deepseek() {
    let user = UserSettings::default();
    assert_eq!(user.ai.provider, "deepseek");
}

#[test]
fn buffer_goto_line() {
    let mut buf = Buffer::from_text("a\nb\nc");
    buf.goto_line(2);
    assert_eq!(buf.cursor_line_col().0, 2);
}

#[test]
fn session_tab_state_roundtrip() {
    let tab = TabState {
        path: Some(std::path::PathBuf::from("demo.md")),
        scroll_line: 3,
        cursor: 10,
        markdown_source_mode: true,
        untitled_id: None,
        backup_id: Some("backup-1".into()),
        dirty: true,
        title: None,
        encoding: Some("UTF-8".into()),
        eol: Some("lf".into()),
        language: Some("markdown".into()),
        bookmarks: vec![1, 4],
        disk_fingerprint: Some(42),
        selection_anchor: Some(8),
        backup_skipped: None,
    };
    let session = AppSession {
        last_workspace: None,
        tabs: vec![tab.clone()],
        active: 0,
        sidebar_panel_width: 240.,
        chat_panel_width: 280.,
        file_tree_collapsed: vec!["src".into()],
        bottom_panel_height: Some(220.),
        sidebar_visible: false,
        chat_visible: true,
        sidebar_tab: "outline".into(),
        bottom_panel: "terminal".into(),
        split_view: true,
        split_ratio: 0.62,
        ..AppSession::default()
    };
    let json = serde_json::to_string(&session).unwrap();
    let decoded: AppSession = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.tabs[0].scroll_line, 3);
    assert_eq!(decoded.tabs[0].cursor, 10);
    assert_eq!(decoded.tabs[0].selection_anchor, Some(8));
    assert_eq!(decoded.tabs[0].backup_id.as_deref(), Some("backup-1"));
    assert_eq!(decoded.tabs[0].bookmarks, vec![1, 4]);
    assert_eq!(decoded.file_tree_collapsed, vec!["src"]);
    assert_eq!(decoded.bottom_panel_height, Some(220.));
    assert!(!decoded.sidebar_visible);
    assert_eq!(decoded.split_ratio, 0.62);
}

#[test]
fn session_v1_json_backward_compat() {
    let json = r#"{
        "tabs":[{"path":"demo.md","cursor":1,"scroll_line":2,"markdown_source_mode":true}],
        "active":0,
        "sidebar_panel_width":240.0,
        "chat_panel_width":280.0
    }"#;
    let decoded: AppSession = serde_json::from_str(json).unwrap();
    assert_eq!(decoded.tabs[0].cursor, 1);
    assert_eq!(decoded.tabs[0].selection_anchor, None);
    assert!(decoded.sidebar_visible);
    assert_eq!(decoded.schema_version, 1);
    assert!(decoded.tabs[0].backup_id.is_none());
}

#[test]
fn workspace_extra_roots_session_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let extra = dir.path().join("extra");
    std::fs::create_dir_all(&extra).unwrap();
    let mut ws = Workspace::open(dir.path().to_path_buf());
    ws.extra_roots.push(extra.clone());
    let session = photonix_workspace::Session {
        workspace_id: Some(ws.id.clone()),
        documents: vec![],
        work_mode: photonix_workspace::WorkMode::Create,
        layout: photonix_workspace::SessionLayout::default(),
        extra_roots: ws.extra_roots.clone(),
    };
    ws.save_session(&session).unwrap();
    let loaded = ws.load_session();
    assert_eq!(loaded.extra_roots, vec![extra]);
}

#[tokio::test]
async fn ai_inline_preview_from_mock_stream() {
    let ai = AiOrchestrator::mock();
    let cancel = AtomicBool::new(false);
    let mut last = String::new();
    let result = ai
        .stream_rewrite_selection(
            RewriteRequest {
                selection: "hello world".into(),
                instruction: "polish".into(),
                context_prefix: String::new(),
            },
            0..5,
            &cancel,
            |partial| last = partial.to_string(),
        )
        .await
        .unwrap();
    assert!(!last.is_empty());
    let preview = build_inline_preview("hello world", 0..5, &result.replacement);
    assert_eq!(preview.original, "hello");
}

#[test]
fn ghost_completion_settings_gate() {
    let mut user = UserSettings::default();
    user.ai.enabled = true;
    user.ai.ghost_completion = true;
    user.ai.provider = "ollama".into();
    assert!(completion_from_user(&user).is_some());

    user.ai.ghost_completion = false;
    assert!(completion_from_user(&user).is_none());
}

#[test]
fn ghost_pending_polls_once() {
    let mut pending = true;
    assert!(photonix_app::consume_ghost_pending(true, &mut pending));
    assert!(!pending);
    assert!(!photonix_app::consume_ghost_pending(true, &mut pending));
}

#[tokio::test]
async fn consult_cancel_returns_cancelled_error() {
    use photonix_ai::AiError;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let ai = AiOrchestrator::mock();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let handle = tokio::spawn(async move {
        ai.consult(
            &[photonix_ai::ConsultMessage {
                role: "user".into(),
                content: "hello".into(),
            }],
            &flag,
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(5)).await;
    cancel.store(true, Ordering::Relaxed);
    let result = handle.await.unwrap();
    assert!(matches!(result, Err(AiError::Cancelled)));
}

#[tokio::test]
async fn ghost_completion_from_mock_provider() {
    let service = CompletionService::mock();
    let cancel = AtomicBool::new(false);
    let pack = photonix_ai::CompletionPack {
        prefix: "before ".into(),
        suffix: " after".into(),
        line_prefix: String::new(),
        language: LanguageHint::Plain,
        block_kind: photonix_ai::BlockKind::Sentence,
        heading_path: String::new(),
        style_suffix: String::new(),
        file_hint: String::new(),
        max_tokens: 48,
        few_shot: vec![],
        related_snippets: vec![],
        recent_reject: false,
        user_instruction: String::new(),
    };
    let partials = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let partials_clone = partials.clone();
    let result = service
        .complete_pack(&pack, &cancel, "test", move |p| {
            partials_clone.lock().unwrap().push(p.to_string());
        })
        .await
        .expect("mock provider should return completion");
    assert!(!result.is_empty());
    assert!(!partials.lock().unwrap().is_empty());
}
