use std::path::Path;

use claveso_core::CoreError;
use opentui::prelude::Color;

use super::{mount_test_tui, sign_in, wait_frame};
use crate::theme::{Palette, ThemeVariant};

fn assert_no_palette_colors<'a>(
    colors: impl Iterator<Item = (Color, Color)> + 'a,
    forbidden: Palette,
) {
    let white = Color::rgb(255, 255, 255);
    let black = Color::rgb(0, 0, 0);
    let forbidden: Vec<Color> = [
        forbidden.bg,
        forbidden.panel,
        forbidden.well,
        forbidden.line,
        forbidden.fg,
        forbidden.soft,
        forbidden.faint,
        forbidden.accent,
        forbidden.ok,
        forbidden.warn,
    ]
    .into_iter()
    .filter(|color| *color != white && *color != black)
    .collect();
    for (fg, bg) in colors {
        assert!(!forbidden.contains(&fg), "old foreground color {fg:?}");
        assert!(!forbidden.contains(&bg), "old background color {bg:?}");
    }
}

fn assert_snapshot(name: &str, actual: &str) -> Result<(), CoreError> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/snapshots");
    let path = dir.join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(&dir).map_err(|err| CoreError::Storage(err.to_string()))?;
        std::fs::write(&path, actual).map_err(|err| CoreError::Storage(err.to_string()))?;
        return Ok(());
    }
    let expected = std::fs::read_to_string(&path)
        .map_err(|err| CoreError::Storage(format!("missing snapshot {}: {err}", path.display())))?;
    assert_eq!(
        actual, expected,
        "snapshot {name} changed; rerun with UPDATE_SNAPSHOTS=1"
    );
    Ok(())
}

#[test]
fn layout_and_theme_snapshots_cover_home_and_settings() -> Result<(), CoreError> {
    let (app, core, _server, root) = mount_test_tui(false)?;
    let _ = sign_in(&app);
    let _ = wait_frame(&app, std::time::Duration::from_secs(2), |text| {
        text.contains("Discovery")
    });
    assert_snapshot("home.txt", &app.render().text())?;

    app.press("6");
    let _ = wait_frame(&app, std::time::Duration::from_secs(2), |text| {
        text.contains("terminal-dark")
    });
    let dark_palette = Palette::new(ThemeVariant::Dark);
    let light_palette = Palette::new(ThemeVariant::Light);
    let dark = app.render();
    assert_eq!(dark.cell(0, 0).map(|cell| cell.bg), Some(dark_palette.bg));
    assert!(
        dark.cells.iter().any(|cell| cell.bg == dark_palette.well)
            && dark.cells.iter().any(|cell| cell.bg == dark_palette.panel)
    );
    assert_no_palette_colors(
        dark.cells.iter().map(|cell| (cell.fg, cell.bg)),
        light_palette,
    );
    assert_snapshot("settings-dark.txt", &dark.text())?;

    app.press("t");
    let _ = wait_frame(&app, std::time::Duration::from_secs(2), |text| {
        text.contains("terminal-light")
    });
    let light = app.render();
    assert_eq!(light.cell(0, 0).map(|cell| cell.bg), Some(light_palette.bg));
    assert!(
        light.cells.iter().any(|cell| cell.bg == light_palette.well)
            && light
                .cells
                .iter()
                .any(|cell| cell.bg == light_palette.panel)
    );
    assert_no_palette_colors(
        light.cells.iter().map(|cell| (cell.fg, cell.bg)),
        dark_palette,
    );
    assert_snapshot("settings-light.txt", &light.text())?;

    app.press("2");
    let _ = wait_frame(&app, std::time::Duration::from_secs(2), |text| {
        text.contains("Discovery")
    });
    app.press("shift+f");
    let _ = wait_frame(&app, std::time::Duration::from_secs(2), |text| {
        text.contains("genre:Jazz")
    });
    let filters = app.render();
    assert_no_palette_colors(
        filters.cells.iter().map(|cell| (cell.fg, cell.bg)),
        dark_palette,
    );
    assert_snapshot("filters-light.txt", &filters.text())?;

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
