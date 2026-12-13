use rune::TextEdit;

use super::{signed_in_app, tap, wait_state};
use crate::state::Route;

#[test]
fn filters_modal_applies_genre_year_and_compilation() -> Result<(), String> {
    let (mut rt, core, _server, root) = signed_in_app()?;
    rt.state.navigate(Route::Albums);
    rt.invalidate();
    assert!(wait_state(&mut rt, |s| s.route == Route::Albums));

    tap(&mut rt, "albums-filters")?;
    assert!(
        rt.find("filters-input").is_some(),
        "filters modal must open"
    );
    rt.state.filter_input = TextEdit::new("genre:Jazz year:1974 compilation:only");
    rt.state.submit_filters();
    rt.invalidate();
    assert_eq!(rt.state.library.filter.genre.as_deref(), Some("Jazz"));
    assert_eq!(rt.state.library.filter.year, Some(1974));
    assert_eq!(rt.state.library.filter.compilation, Some(true));
    assert!(rt.state.library.albums.is_empty(), "lists reload from zero");

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
