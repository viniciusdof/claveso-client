use std::time::Duration;

use claveso_core::CoreError;

use super::{mount_test_tui, sign_in, wait_frame};

#[test]
fn filters_modal_applies_genre_year_and_compilation() -> Result<(), CoreError> {
    let (app, _core, _server, root) = mount_test_tui(false)?;
    sign_in(&app);
    app.press("2");
    app.press("shift+f");
    app.type_text("genre:Jazz year:1974 compilation:only");
    app.press("enter");
    let text = wait_frame(&app, Duration::from_secs(2), |screen| {
        screen.contains("genre:Jazz")
    });
    assert!(text.contains("year:1974"), "filter note missing: {text}");
    assert!(
        text.contains("compilation:only"),
        "filter note missing: {text}"
    );

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
