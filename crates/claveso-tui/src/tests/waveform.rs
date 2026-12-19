use std::time::Duration;

use claveso_core::CoreError;
use claveso_core::protocol::{Id, SessionCommand};

use super::{mount_test_tui, seek_count, sign_in, wait_frame};

fn waveform_glyph(glyph: &str) -> bool {
    glyph
        .chars()
        .next()
        .is_some_and(|c| ('\u{2581}'..='\u{2588}').contains(&c))
}

fn waveform_width(frame: &str) -> usize {
    frame
        .lines()
        .map(|line| {
            line.chars()
                .filter(|c| ('\u{2581}'..='\u{2588}').contains(c))
                .count()
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn waveform_renders_for_the_played_track_and_scrubs_with_the_mouse() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
    let _ = sign_in(&app);

    app.press("2");
    let _ = wait_frame(&app, Duration::from_secs(2), |s| s.contains("Discovery"));
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Get Lucky"));
    for _ in 0..4 {
        app.press("j");
    }
    app.press("enter");
    let _ = wait_frame(&app, Duration::from_secs(3), |s| s.contains("[⏸ Pause]"));
    assert!(
        core.snapshot().now_playing.waveform.is_some(),
        "expected the waveform for the current track in the snapshot"
    );
    let frame = wait_frame(&app, Duration::from_secs(3), |s| waveform_width(s) >= 20);
    assert!(
        waveform_width(&frame) >= 20,
        "expected the waveform to fill the seek bar:\n{frame}"
    );

    let cap = app.render();
    let mut bounds: Option<(u32, u32, u32)> = None;
    for y in 0..cap.height {
        for x in 0..cap.width {
            let Some(cell) = cap.cell(x, y) else {
                continue;
            };
            if waveform_glyph(&cell.symbol) {
                bounds = Some(match bounds {
                    None => (y, x, x),
                    Some((row, left, right)) if row == y => (row, left.min(x), right.max(x)),
                    Some(existing) => existing,
                });
            }
        }
    }
    let Some((row, left, right)) = bounds else {
        panic!("expected waveform blocks in the player bar");
    };
    assert!(
        right - left >= 20,
        "expected a full-width waveform, got columns {left}..={right}"
    );
    let to_u16 =
        |value: u32| u16::try_from(value).map_err(|err| CoreError::Storage(err.to_string()));
    let from = (to_u16(left + (right - left) / 4)?, to_u16(row)?);
    let to = (to_u16(left + 3 * (right - left) / 4)?, to_u16(row)?);

    let before = seek_count(&server);
    app.drag(from, to);
    let _ = wait_frame(&app, Duration::from_secs(3), |_| {
        seek_count(&server) > before
    });
    let last = server.connect_commands.lock().map_or(0, |g| {
        g.iter()
            .rev()
            .find_map(|c| match c {
                SessionCommand::Seek { position_ms } => Some(*position_ms),
                _ => None,
            })
            .unwrap_or(0)
    });
    assert!(
        (150_000..=200_000).contains(&last),
        "expected a seek around 75% of the track, got {last}"
    );

    let _ = core.dispatch(claveso_core::Command::SetWaveform { enabled: false });
    let frame = wait_frame(&app, Duration::from_secs(3), |s| waveform_width(s) < 20);
    assert!(
        waveform_width(&frame) < 20,
        "disabling the waveform should show the plain slider:\n{frame}"
    );
    let _ = core.dispatch(claveso_core::Command::SetWaveform { enabled: true });
    let frame = wait_frame(&app, Duration::from_secs(3), |s| waveform_width(s) >= 20);
    assert!(
        waveform_width(&frame) >= 20,
        "enabling the waveform should draw it again:\n{frame}"
    );

    let _ = core.dispatch(claveso_core::Command::PlayAlbum {
        album_id: Id::from(55),
        start_index: 1,
    });
    let frame = wait_frame(&app, Duration::from_secs(3), |s| {
        s.contains("Instant Crush  ·") && waveform_width(s) < 20
    });
    assert!(
        waveform_width(&frame) < 20,
        "expected the plain slider when the track has no waveform:\n{frame}"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
