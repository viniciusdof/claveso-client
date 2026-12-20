use std::time::Duration;

use claveso_core::protocol::{AutoplaySeed, Id};
use claveso_core::testing::FakeServer;
use claveso_core::{Command, CoreError};

use super::{fixtures, signed_in_state, wait_until};
use crate::screens::Action;
use crate::state::{Banner, Detail, Route};

#[test]
fn autoplay_rows_queue_through_connect_and_report_outcomes() -> Result<(), CoreError> {
    let fixture = fixtures();
    let tracks = fixture.album_details[0].tracks.clone();
    let server = FakeServer::new(fixture);
    server.set_autoplay_tracks(vec![tracks[1].clone()]);
    let (mut state, core, root) = signed_in_state(&server)?;

    state.navigate(Route::SongDetail(Id::from(101)));
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.resolve_track(Id::from(101)).is_some() && s.library.similar_tracks.loaded
    });
    let view = crate::screens::view(&state);
    let command = view
        .rows
        .iter()
        .find_map(|row| match &row.action {
            Action::Commands(commands) if row.label.contains("Autoplay") => {
                commands.iter().find(|command| {
                    matches!(
                        command,
                        Command::Autoplay {
                            seed: AutoplaySeed::Track { id },
                            limit: None,
                        } if *id == Id::from(101)
                    )
                })
            }
            _ => None,
        })
        .cloned()
        .ok_or_else(|| CoreError::Storage("song autoplay row missing".to_owned()))?;
    state.dispatch(command);
    wait_until(&mut state, Duration::from_secs(3), |s| {
        s.snapshot.connect.session.queue.contains(&Id::from(102))
            && matches!(&s.banner, Some((Banner::Info(text), _)) if text.contains("Added"))
    });

    state.navigate(Route::ArtistDetail(Id::from(10)));
    wait_until(
        &mut state,
        Duration::from_secs(3),
        |s| matches!(&s.library.detail, Detail::Artist(detail) if detail.artist.id == Id::from(10)),
    );
    let view = crate::screens::view(&state);
    assert!(view.rows.iter().any(|row| row.label.contains("Autoplay")
        && matches!(&row.action, Action::Commands(commands) if commands.iter().any(|c| matches!(
            c,
            Command::Autoplay {
                seed: AutoplaySeed::Artist { id },
                limit: None,
            } if *id == Id::from(10)
        )))));

    server.set_autoplay_tracks(Vec::new());
    let before = state.snapshot.connect.session.queue.clone();
    state.dispatch(Command::Autoplay {
        seed: AutoplaySeed::Artist { id: Id::from(10) },
        limit: None,
    });
    wait_until(&mut state, Duration::from_secs(3), |s| {
        let expected: String = s.locale().t("common.autoplay_empty").into();
        matches!(&s.banner, Some((Banner::Info(text), _)) if *text == expected)
    });
    assert_eq!(state.snapshot.connect.session.queue, before);

    server.fail_autoplay(Some(CoreError::NotConnected));
    state.dispatch(Command::Autoplay {
        seed: AutoplaySeed::Artist { id: Id::from(10) },
        limit: None,
    });
    wait_until(&mut state, Duration::from_secs(3), |s| {
        let expected = s.locale().t("error.not_connected").to_string();
        matches!(&s.banner, Some((Banner::Error(text), _)) if *text == expected)
    });

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
