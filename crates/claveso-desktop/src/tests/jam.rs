use std::path::PathBuf;
use std::sync::Arc;

use claveso_core::protocol::{Id, Invitation, Invitations, MemberRole, SessionMember};
use claveso_core::testing::FakeServer;
use claveso_core::{Command, CoreHandle, Event, RequestId};
use rune::{Env, Runtime, TextEdit};

use super::{tap, wait_state};
use crate::fixtures::{fixtures, start_fake_core};
use crate::shell;
use crate::state::{AppState, Modal, Popover};

fn jam_fixtures() -> claveso_core::testing::Fixtures {
    let mut fixture = fixtures();
    fixture.session.members = vec![
        SessionMember {
            user_id: Id::from(1),
            username: "vinicius".to_owned(),
            role: MemberRole::Owner,
        },
        SessionMember {
            user_id: Id::from(2),
            username: "bob".to_owned(),
            role: MemberRole::Contributor,
        },
    ];
    fixture.invitations = Invitations {
        received: vec![Invitation {
            id: Id::from(42),
            session_id: Id::from(9),
            from: "bob".to_owned(),
            to: "vinicius".to_owned(),
            role: MemberRole::Controller,
            expires_at_ms: i64::MAX,
        }],
        sent: Vec::new(),
    };
    fixture
}

fn scroll_devices_popover(rt: &mut Runtime<AppState>) -> Result<(), String> {
    let (x, y) = rt
        .find("devices-now")
        .ok_or_else(|| "devices popover missing".to_owned())?;
    rt.window_wheel(x, y + 120.0, -240.0);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    Ok(())
}

fn mount_jam_app(
    fixtures: claveso_core::testing::Fixtures,
) -> Result<(Runtime<AppState>, CoreHandle, Arc<FakeServer>, PathBuf), String> {
    let server = FakeServer::new(fixtures);
    let (core, root) = start_fake_core(&server).map_err(|err| err.to_string())?;
    let mut state = AppState::default();
    state.attach_image_cache(Arc::new(|| {}));
    state.attach_core(core.clone());
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(state, shell::view, (1440.0, 900.0), env);
    rt.frame(0.0);
    rt.state.sign_in.user = TextEdit::new("vinicius");
    rt.state.sign_in.pass = TextEdit::new("secret");
    rt.invalidate();
    tap(&mut rt, "signin-submit")?;
    assert!(wait_state(&mut rt, |s| {
        s.modal.is_none() && s.snapshot.connect.session.members.len() == 2
    }));
    Ok((rt, core, server, root))
}

#[test]
fn jam_devices_popover_accepts_invitations_and_invites_users() -> Result<(), String> {
    let (mut rt, core, server, root) = mount_jam_app(jam_fixtures())?;
    tap(&mut rt, "player-devices-btn")?;
    assert_eq!(rt.state.popover, Some(Popover::Devices));
    let _ = wait_state(&mut rt, |_| true);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("jam-accept-42").is_some(), "accept row missing");
    assert!(rt.find("jam-invite").is_some(), "invite row missing");

    scroll_devices_popover(&mut rt)?;
    tap(&mut rt, "jam-invite")?;
    assert_eq!(rt.state.modal, Some(Modal::Invite));
    assert!(rt.find("jam-invite-modal").is_some());
    rt.state.invite_username = TextEdit::new("carol");
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    tap(&mut rt, "jam-invite-submit")?;
    assert!(wait_state(&mut rt, |s| {
        s.modal.is_none()
            && s.snapshot
                .connect
                .invitations
                .sent
                .iter()
                .any(|invitation| invitation.to == "carol")
    }));
    assert!(
        server
            .jam_calls
            .lock()
            .is_ok_and(|calls| { calls.iter().any(|call| call == "invite:carol:Contributor") })
    );

    tap(&mut rt, "player-devices-btn")?;
    tap(&mut rt, "jam-accept-42")?;
    assert!(wait_state(&mut rt, |s| {
        let snapshot = &s.snapshot;
        snapshot.connect.invitations.received.is_empty()
            && snapshot.connect.session.id == Id::from(9)
            && snapshot.is_jam_guest()
    }));
    assert!(
        server
            .jam_calls
            .lock()
            .is_ok_and(|calls| calls.iter().any(|call| call == "accept:42"))
    );

    let _ = core.dispatch(Command::LeaveJam);
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn jam_guest_does_not_see_host_only_member_actions() -> Result<(), String> {
    let mut fixtures = jam_fixtures();
    fixtures.session.members = vec![
        SessionMember {
            user_id: Id::from(1),
            username: "vinicius".to_owned(),
            role: MemberRole::Contributor,
        },
        SessionMember {
            user_id: Id::from(2),
            username: "bob".to_owned(),
            role: MemberRole::Owner,
        },
    ];
    let (mut rt, core, _server, root) = mount_jam_app(fixtures)?;
    tap(&mut rt, "player-devices-btn")?;
    let _ = wait_state(&mut rt, |_| true);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("jam-guest").is_some(), "guest row missing");
    assert!(rt.find("jam-leave").is_some(), "leave row missing");
    assert!(
        rt.find("jam-role-2").is_none(),
        "role action leaked to guest"
    );
    assert!(
        rt.find("jam-remove-2").is_none(),
        "remove action leaked to guest"
    );
    assert!(
        rt.find("jam-invite").is_none(),
        "invite action leaked to guest"
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn jam_update_keeps_a_new_invite_modal_open() -> Result<(), String> {
    let (mut rt, core, _server, root) = mount_jam_app(jam_fixtures())?;
    rt.state.start_invite();
    assert_eq!(rt.state.modal, Some(Modal::Invite));
    rt.state.apply_event(Event::JamUpdated {
        request_id: RequestId(999),
    });
    assert_eq!(rt.state.modal, Some(Modal::Invite));
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
