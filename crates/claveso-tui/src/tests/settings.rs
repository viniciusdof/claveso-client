use std::sync::Arc;
use std::time::{Duration, Instant};

use claveso_core::testing::{FakeServer, temp_root};
use claveso_core::{
    ClientFlavor, Core, CoreConfig, CoreError, InMemorySecretStore, PlatformAdapters,
};
use opentui::testing::TestApp;

use crate::app;
use crate::fixtures::{fixtures, start_fake_core};
use crate::theme::ThemeVariant;

use super::{mount_test_tui, sign_in, wait_frame};

#[test]
fn persisted_theme_is_applied_and_saved_on_toggle() -> Result<(), CoreError> {
    let root = temp_root("tui-theme");
    let settings_path = root.join("config.toml");
    std::fs::create_dir_all(&root).map_err(|err| CoreError::Storage(err.to_string()))?;
    std::fs::write(&settings_path, "[ui]\ntheme = \"light\"\n")
        .map_err(|err| CoreError::Storage(err.to_string()))?;

    let app = TestApp::new(120, 36);
    let server = FakeServer::new(fixtures());
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let adapters = PlatformAdapters::builder(Arc::new(InMemorySecretStore::default()))
        .gateway_factory(server.factory())
        .on_wake(wakeup)
        .build();
    let config = CoreConfig::builder(ClientFlavor::Tui, root.join("data"), root.join("cache"))
        .settings_file(&settings_path)
        .build()?;
    let core = Core::start_in_memory(config, adapters)?;
    let theme = core.snapshot().ui.theme;
    assert_eq!(theme, ThemeVariant::Light);

    let tui = crate::app::mount(&app, core.clone(), pending, false, theme);
    assert_eq!(tui.state.borrow().theme, ThemeVariant::Light);
    app.press("escape");
    app.press("t");
    let deadline = Instant::now() + Duration::from_secs(3);
    while tui.state.borrow().theme != ThemeVariant::Dark && Instant::now() < deadline {
        app.advance(Duration::from_millis(10));
    }
    assert_eq!(tui.state.borrow().theme, ThemeVariant::Dark);

    core.shutdown();
    let body = std::fs::read_to_string(&settings_path)
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    assert!(body.contains("theme = \"dark\""), "{body}");
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn library_lists_follow_the_server_total_across_pages() -> Result<(), CoreError> {
    let (app, core, server, root) = mount_test_tui(false)?;
    server.set_page_size(1);
    sign_in(&app);
    let home = wait_frame(&app, Duration::from_secs(3), |s| s.contains("Homework"));
    assert!(
        home.contains("Discovery") && home.contains("Homework"),
        "expected the second album page to load on its own:\n{home}"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn language_rows_switch_the_settings_labels() -> Result<(), CoreError> {
    let app = TestApp::new(120, 36);
    let server = FakeServer::new(fixtures());
    let (wakeup, pending) = app::build_wakeup(app.proxy());
    let (core, root) = start_fake_core(&server, false, wakeup)?;
    let tui = crate::app::mount(&app, core.clone(), pending, false, ThemeVariant::Dark);
    let labels = || -> Vec<String> {
        crate::screens::settings::view(&tui.state.borrow())
            .rows
            .into_iter()
            .map(|row| row.label)
            .collect()
    };
    let has = |labels: &[String], text: &str| labels.iter().any(|label| label.contains(text));

    let english = labels();
    assert!(has(&english, "● Language: System (English)"), "{english:?}");
    assert!(
        has(&english, "○ Language: Português (Brasil)"),
        "{english:?}"
    );

    let _ = core.dispatch(claveso_core::Command::SetLocale {
        locale: Some(claveso_core::i18n::Locale::PtBr),
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while !has(&labels(), "● Idioma: Português (Brasil)") && Instant::now() < deadline {
        app.advance(Duration::from_millis(10));
    }
    let portuguese = labels();
    assert!(
        has(&portuguese, "● Idioma: Português (Brasil)"),
        "{portuguese:?}"
    );
    assert!(
        has(&portuguese, "○ Idioma: Sistema (English)"),
        "{portuguese:?}"
    );
    assert!(has(&portuguese, "● Qualidade: Original"), "{portuguese:?}");
    assert!(has(&portuguese, "ReplayGain: Desligado"), "{portuguese:?}");
    assert!(has(&portuguese, "● Waveform: Ligada"), "{portuguese:?}");
    assert!(has(&portuguese, "○ Waveform: Desligada"), "{portuguese:?}");
    assert!(
        has(
            &portuguese,
            "Fila de histórico offline: 0 escutas pendentes"
        ),
        "{portuguese:?}"
    );
    assert_eq!(
        crate::screens::settings::view(&tui.state.borrow()).title,
        "Configurações"
    );

    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn devices_popover_lists_local_outputs_except_in_remote_mode_and_settings_lists_cache()
-> Result<(), CoreError> {
    for remote_mode in [false, true] {
        let app = TestApp::new(120, 36);
        let server = FakeServer::new(fixtures());
        let (wakeup, pending) = app::build_wakeup(app.proxy());
        let (core, root) = start_fake_core(&server, remote_mode, wakeup)?;
        let tui = crate::app::mount(&app, core.clone(), pending, remote_mode, ThemeVariant::Dark);
        sign_in(&app);
        app.press("escape");
        app.press("6");
        wait_frame(&app, Duration::from_secs(3), |s| {
            s.contains("Quality: Original")
        });

        let labels: Vec<String> = crate::screens::settings::view(&tui.state.borrow())
            .rows
            .into_iter()
            .map(|row| row.label)
            .collect();
        let has = |text: &str| labels.iter().any(|label| label.contains(text));
        assert!(has("Cache: 0.0 MB of 200.0 MB"), "{labels:?}");
        assert!(has("● Cache limit: 200 MB"), "{labels:?}");
        assert!(!has("Output"), "{labels:?}");

        app.press("shift+d");
        let frame = wait_frame(&app, Duration::from_secs(3), |s| {
            s.contains("Nothing playing")
        });
        assert!(frame.contains("Other devices"), "{frame}");
        assert!(frame.contains("Audio settings"), "{frame}");
        assert_eq!(
            frame.contains("This computer") && frame.contains("System default"),
            !remote_mode,
            "remote_mode={remote_mode}:\n{frame}"
        );
        core.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
    Ok(())
}

#[test]
fn profile_popover_displays_the_account_url() -> Result<(), CoreError> {
    let (app, core, _server, root) = mount_test_tui(false)?;
    let _ = sign_in(&app);
    app.press("shift+p");
    let profile = wait_frame(&app, Duration::from_secs(2), |s| {
        s.contains("Account settings")
    });
    assert!(
        profile.contains("http://127.0.0.1:3000/account"),
        "expected account URL in profile popover:\n{profile}"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
