use std::sync::Arc;

use claveso_core::Command;
use claveso_core::protocol::{
    Condition, Rule, SmartLimit, SmartRules, SortBy, SortKey, TextMatch, TextOp,
};
use claveso_core::testing::FakeServer;
use rune::{Env, Runtime, TextEdit};

use super::{fill_smart_condition, signed_in_app, tap, wait_state};
use crate::fixtures::{fixtures, start_fake_core};
use crate::shell;
use crate::state::smart::{Field, Op};
use crate::state::{AppState, Detail, Modal, Route};

fn tap_refresh(rt: &mut Runtime<AppState>, key: &str) -> Result<(), String> {
    tap(rt, key)?;
    rt.invalidate();
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    Ok(())
}

fn genre_contains(value: &str) -> Rule {
    Rule::Where(Condition::Genre(TextMatch {
        op: TextOp::Contains,
        value: value.to_owned(),
    }))
}

fn create_chill_smart_playlist(
    rt: &mut Runtime<AppState>,
) -> Result<claveso_core::protocol::Id, String> {
    rt.state.navigate(Route::Playlists);
    rt.invalidate();
    assert!(wait_state(rt, |s| s.route == Route::Playlists
        && !s.library.playlists.is_empty()));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    tap(rt, "sidebar-new-playlist")?;
    assert_eq!(rt.state.modal, Some(Modal::NewPlaylist));
    assert!(rt.find("playlist-name-modal").is_some());
    tap_refresh(rt, "playlist-type-smart")?;
    assert_eq!(rt.state.modal, Some(Modal::SmartRules));
    assert!(rt.find("smart-modal").is_some());

    tap(rt, "smart-submit")?;
    assert_eq!(
        rt.state.modal,
        Some(Modal::SmartRules),
        "a nameless smart playlist must not be submitted"
    );

    tap_refresh(rt, "playlist-type-plain")?;
    assert_eq!(rt.state.modal, Some(Modal::NewPlaylist));
    rt.state.playlist_name = TextEdit::new("Chill");
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    tap_refresh(rt, "playlist-type-smart")?;
    assert_eq!(rt.state.modal, Some(Modal::SmartRules));
    assert_eq!(
        rt.state.smart.name.text, "Chill",
        "switching to smart must keep the typed name"
    );

    fill_smart_condition(
        &mut rt.state.smart,
        &[0],
        Field::Genre,
        Op::Contains,
        "jazz",
    );
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    tap(rt, "smart-submit")?;
    assert!(
        wait_state(rt, |s| s
            .library
            .playlists
            .iter()
            .any(|pl| pl.name == "Chill" && pl.rules.is_some())),
        "expected the created smart playlist in the library"
    );
    let summary = rt
        .state
        .library
        .playlists
        .iter()
        .find(|pl| pl.name == "Chill")
        .ok_or_else(|| "missing created playlist".to_owned())?
        .clone();
    assert_eq!(
        summary.rules.as_ref().map(|r| &r.matches),
        Some(&Rule::All(vec![genre_contains("jazz")]))
    );
    assert_eq!(
        summary.track_count, None,
        "smart playlists show no track count"
    );
    Ok(summary.id)
}

fn edit_smart_playlist_rules(
    rt: &mut Runtime<AppState>,
    id: claveso_core::protocol::Id,
) -> Result<(), String> {
    rt.state.navigate(Route::PlaylistDetail(id));
    rt.invalidate();
    assert!(
        wait_state(rt, |s| matches!(
            &s.library.detail,
            Detail::Playlist(detail) if detail.playlist.id == id && detail.playlist.rules.is_some()
        )),
        "expected the smart playlist detail"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("playlist-edit-rules-btn").is_some());

    tap(rt, "playlist-edit-rules-btn")?;
    assert_eq!(rt.state.modal, Some(Modal::SmartRules));
    let current = rt
        .state
        .smart
        .condition_mut(&[0])
        .ok_or_else(|| "missing existing condition".to_owned())?;
    assert_eq!(current.field, Field::Genre);
    assert_eq!(current.op, Op::Contains);
    assert_eq!(current.value.text, "jazz");
    current.value = TextEdit::new("rock");

    rt.invalidate();
    rt.frame(1.0 / 60.0);
    tap_refresh(rt, "smart-add-condition-root")?;
    fill_smart_condition(&mut rt.state.smart, &[1], Field::Year, Op::Between, "1960");
    if let Some(condition) = rt.state.smart.condition_mut(&[1]) {
        condition.to = TextEdit::new("1969");
    }
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    tap_refresh(rt, "smart-add-sort")?;
    assert_eq!(rt.state.smart.sort.len(), 1, "after add sort");
    tap_refresh(rt, "smart-sort-by-0")?;
    assert_eq!(rt.state.smart.sort[0].by, SortBy::Artist, "after sort-by");
    tap_refresh(rt, "smart-sort-desc-0")?;
    assert_eq!(rt.state.smart.sort.len(), 1, "after desc");
    tap_refresh(rt, "smart-limit-kind")?;
    tap_refresh(rt, "smart-limit-kind")?;
    rt.state.smart.limit_value_mut().text = "3600000".to_owned();
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    tap(rt, "smart-submit")?;

    let expected = SmartRules {
        matches: Rule::All(vec![
            genre_contains("rock"),
            Rule::Where(Condition::Year(
                claveso_core::protocol::NumberMatch::Between {
                    from: 1960,
                    to: 1969,
                },
            )),
        ]),
        sort: vec![SortKey {
            by: SortBy::Artist,
            desc: true,
        }],
        limit: Some(SmartLimit::DurationMs(3_600_000)),
    };
    assert!(
        wait_state(rt, |s| matches!(
            &s.library.detail,
            Detail::Playlist(detail)
                if detail.playlist.id == id
                    && detail.playlist.revision == 2
                    && detail.playlist.rules.as_ref() == Some(&expected)
        )),
        "expected the edited rules on the smart playlist, got {:?}",
        rt.state.library.detail
    );
    assert_eq!(rt.state.modal, None);
    Ok(())
}

#[test]
fn smart_playlist_is_created_and_its_rules_are_edited() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    let id = create_chill_smart_playlist(&mut rt)?;
    edit_smart_playlist_rules(&mut rt, id)?;
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn conflict_keeps_the_editor_open_for_retry() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    let id = create_chill_smart_playlist(&mut rt)?;
    rt.state.navigate(Route::PlaylistDetail(id));
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| matches!(
            &s.library.detail,
            Detail::Playlist(detail) if detail.playlist.id == id
        )),
        "expected the smart playlist detail"
    );
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    tap(&mut rt, "playlist-edit-rules-btn")?;
    if let Some(condition) = rt.state.smart.condition_mut(&[0]) {
        condition.value = TextEdit::new("rock");
    }
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    server.bump_playlist_revision(id);
    tap(&mut rt, "smart-submit")?;
    assert!(
        wait_state(&mut rt, |s| s.modal == Some(Modal::SmartRules)
            && s.smart_error.is_some()),
        "a conflict must keep the editor open with a visible error"
    );
    assert_eq!(
        rt.state
            .smart
            .condition_mut(&[0])
            .map(|condition| condition.value.text.clone()),
        Some("rock".to_owned()),
        "the typed rules must survive the conflict"
    );

    tap(&mut rt, "smart-submit")?;
    assert!(
        wait_state(&mut rt, |s| s.modal.is_none()
            && matches!(
                &s.library.detail,
                Detail::Playlist(detail)
                    if detail.playlist.revision == 3
                        && detail.playlist.rules.as_ref().is_some_and(|rules| {
                            rules.matches == Rule::All(vec![genre_contains("rock")])
                        })
            )),
        "retrying after the conflict must save the same rules"
    );
    assert_eq!(rt.state.smart_error, None);

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn smart_editor_fits_the_minimum_window_in_every_locale() -> Result<(), String> {
    for locale in claveso_core::i18n::Locale::ALL {
        let server = FakeServer::new(fixtures());
        let (core, root) = start_fake_core(&server).map_err(|e| e.to_string())?;
        let mut state = AppState::default();
        state.attach_image_cache(Arc::new(|| {}));
        state.attach_core(core.clone());
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(state, shell::view, (960.0, 640.0), env);
        rt.frame(0.0);
        let _ = core.dispatch(Command::SetLocale {
            locale: Some(locale),
        });
        assert!(wait_state(&mut rt, |s| s.snapshot.ui.locale() == locale));
        rt.state.sign_in.user = TextEdit::new("vinicius");
        rt.state.sign_in.pass = TextEdit::new("secret");
        rt.invalidate();
        tap(&mut rt, "signin-submit")?;
        assert!(wait_state(&mut rt, |s| s.modal.is_none()
            && !s.library.playlists.is_empty()));
        tap(&mut rt, "sidebar-new-playlist")?;
        tap_refresh(&mut rt, "playlist-type-smart")?;
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
        for key in ["smart-modal", "smart-submit"] {
            let (rect, _) = rt
                .presented(key)
                .ok_or_else(|| format!("missing {key:?} in {locale:?}"))?;
            assert!(
                rect[0] >= 0.0
                    && rect[1] >= 0.0
                    && rect[0] + rect[2] <= 961.0
                    && rect[1] + rect[3] <= 641.0,
                "{key} clipped outside 960x640 in {locale:?}: {rect:?}"
            );
        }
        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}
