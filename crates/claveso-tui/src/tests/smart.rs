use std::time::Duration;

use claveso_core::protocol::{Condition, Rule, SmartRules, TextMatch, TextOp};
use claveso_core::testing::{FakeServer, playlist};
use claveso_core::{CoreError, Event};

use super::{fixtures, mount_test_tui, sign_in, signed_in_state, wait_frame, wait_until};
use crate::state::{Modal, SmartAction, SmartPromptKind};

#[test]
fn smart_editor_builds_creates_and_edits_rules() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    wait_until(&mut state, Duration::from_secs(3), |s| {
        !s.library.playlists.is_empty()
    });

    state.apply_smart_action(SmartAction::New);
    assert_eq!(state.modal, Some(Modal::SmartRules));
    state.apply_smart_action(SmartAction::EditName);
    assert_eq!(state.modal, Some(Modal::SmartPrompt));
    assert_eq!(state.smart_prompt, Some(SmartPromptKind::Name));
    state.submit_smart_prompt("Roadtrip");
    assert_eq!(state.modal, Some(Modal::SmartRules));
    assert_eq!(state.smart.name, "Roadtrip");

    for _ in 0..3 {
        state.apply_smart_action(SmartAction::CycleField(vec![0]));
    }
    state.apply_smart_action(SmartAction::CycleOp(vec![0]));
    state.apply_smart_action(SmartAction::CycleOp(vec![0]));
    state.apply_smart_action(SmartAction::EditConditionValue {
        path: vec![0],
        second: false,
    });
    state.submit_smart_prompt("Jazz");
    let expected = SmartRules {
        matches: Rule::All(vec![Rule::Where(Condition::Genre(TextMatch {
            op: TextOp::Contains,
            value: "Jazz".to_owned(),
        }))]),
        sort: Vec::new(),
        limit: None,
    };
    assert_eq!(state.smart.build_rules(), Ok(expected.clone()));

    state.apply_smart_action(SmartAction::Submit);
    assert!(state.pending.smart.is_some());
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.modal.is_none()
            && s.library
                .playlists
                .iter()
                .any(|playlist| playlist.name == "Roadtrip")
    });
    assert!(matches!(
        state.banner,
        Some((crate::state::Banner::Info(_), _))
    ));
    let created = state
        .library
        .playlists
        .iter()
        .find(|playlist| playlist.name == "Roadtrip")
        .ok_or_else(|| CoreError::Storage("created smart playlist missing".to_owned()))?;
    assert_eq!(created.rules.as_ref(), Some(&expected));
    let id = created.id;

    state.apply_smart_action(SmartAction::Edit(id));
    assert_eq!(state.modal, Some(Modal::SmartRules));
    assert_eq!(state.smart.id, Some(id));
    state.apply_smart_action(SmartAction::CycleField(vec![0]));
    state.apply_smart_action(SmartAction::Submit);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.modal.is_none()
            && s.library
                .playlists
                .iter()
                .find(|playlist| playlist.id == id)
                .and_then(|playlist| playlist.rules.as_ref())
                .is_some_and(|rules| rules != &expected)
    });

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn smart_playlist_editor_is_reachable_from_the_playlists_screen() -> Result<(), CoreError> {
    let (app, core, _server, root) = mount_test_tui(false)?;
    let _ = sign_in(&app);
    app.press("4");
    let frame = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("New smart playlist")
    });
    assert!(frame.contains("Favorites"), "{frame}");
    app.press("j");
    app.press("enter");
    let modal = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("All conditions")
    });
    assert!(modal.contains("New smart playlist"), "{modal}");
    assert!(modal.contains("Create"), "{modal}");
    assert!(modal.contains("All conditions"), "{modal}");

    app.press("enter");
    let prompt = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Playlist name")
    });
    assert!(prompt.contains("Playlist name"), "{prompt}");
    app.type_text("Roadtrip");
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Roadtrip"));
    for _ in 0..7 {
        app.press("j");
    }
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Value"));
    app.type_text("Jazz");
    app.press("enter");
    let edited = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Value: Jazz"));
    assert!(edited.contains("Value: Jazz"), "{edited}");
    for _ in 0..12 {
        app.press("j");
    }
    app.press("enter");
    let done = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Playlist updated")
    });
    assert!(done.contains("Roadtrip"), "{done}");

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn stale_smart_reply_does_not_reset_a_reopened_editor() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    wait_until(&mut state, Duration::from_secs(3), |s| {
        !s.library.playlists.is_empty()
    });

    state.apply_smart_action(SmartAction::New);
    state.apply_smart_action(SmartAction::EditName);
    state.submit_smart_prompt("First");
    state.apply_smart_action(SmartAction::EditConditionValue {
        path: vec![0],
        second: false,
    });
    state.submit_smart_prompt("Jazz");
    state.apply_smart_action(SmartAction::Submit);
    let old_request = state
        .pending
        .smart
        .ok_or_else(|| CoreError::Storage("missing pending smart request".to_owned()))?;
    assert!(state.close_overlay());
    state.apply_smart_action(SmartAction::New);
    state.apply_smart_action(SmartAction::EditName);
    state.submit_smart_prompt("Second");

    state.apply_event(Event::PlaylistUpdated {
        request_id: old_request,
        detail: Box::new(playlist(999, "Old", &[])),
    });
    assert_eq!(state.modal, Some(Modal::SmartRules));
    assert_eq!(state.smart.name, "Second");

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn smart_error_keeps_the_editor_open_with_its_rules() -> Result<(), CoreError> {
    let server = FakeServer::new(fixtures());
    let (mut state, core, root) = signed_in_state(&server)?;
    wait_until(&mut state, Duration::from_secs(3), |s| {
        !s.library.playlists.is_empty()
    });
    state.apply_smart_action(SmartAction::New);
    state.apply_smart_action(SmartAction::EditName);
    state.submit_smart_prompt("Bad");
    state.apply_smart_action(SmartAction::EditConditionValue {
        path: vec![0],
        second: false,
    });
    state.submit_smart_prompt("Jazz");
    state.apply_smart_action(SmartAction::Submit);
    let request = state
        .pending
        .smart
        .ok_or_else(|| CoreError::Storage("missing pending smart request".to_owned()))?;
    state.apply_event(Event::Error {
        request_id: Some(request),
        error: CoreError::Validation("rejected".to_owned()),
    });
    assert_eq!(state.modal, Some(Modal::SmartRules));
    assert_eq!(state.smart.name, "Bad");
    assert!(state.smart_error.is_some());
    assert!(state.pending.smart.is_none());

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
