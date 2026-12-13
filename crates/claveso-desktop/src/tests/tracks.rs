use super::{signed_in_app, wait_state};
use crate::state::Route;

#[test]
fn tracks_route_loads_pages_until_the_viewport_is_filled() -> Result<(), String> {
    let (mut rt, core, server, root) = signed_in_app()?;
    server.set_page_size(2);
    rt.state.library.tracks.clear();
    rt.state.library.tracks_total = 0;
    rt.state.library.tracks_cursor = 0;
    rt.state.navigate(Route::Tracks);
    rt.invalidate();
    assert!(
        wait_state(&mut rt, |s| s.route == Route::Tracks
            && s.library.tracks_total == 3
            && s.library.tracks.len() == 2),
        "expected the first tracks page"
    );
    rt.state.maybe_load_more_tracks(true);
    assert!(
        wait_state(&mut rt, |s| s.library.tracks.len() == 3),
        "expected the next page to load while the viewport is not filled"
    );
    let titles: Vec<&str> = rt
        .state
        .library
        .tracks
        .iter()
        .map(|track| track.title.as_str())
        .collect();
    assert_eq!(titles, ["Aerodynamic", "Digital Love", "Instant Crush"]);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let first = rt.state.library.tracks[0].id;
    assert!(rt.find(&format!("tracks-item-{first}")).is_some());

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
