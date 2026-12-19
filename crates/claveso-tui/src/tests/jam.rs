use std::time::Duration;

use claveso_core::protocol::{Id, Invitation, Invitations, MemberRole, SessionMember};
use claveso_core::testing::FakeServer;
use claveso_core::{Command, CoreError, Event, RequestId};

use super::{fixtures, sign_in, start_fake_core, wait_frame, wait_until};
use crate::screens::Action;
use crate::state::Modal;
use crate::theme::ThemeVariant;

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
        sent: vec![Invitation {
            id: Id::from(43),
            session_id: Id::from(1),
            from: "vinicius".to_owned(),
            to: "carol".to_owned(),
            role: MemberRole::Contributor,
            expires_at_ms: i64::MAX,
        }],
    };
    fixture
}

#[test]
fn jam_popover_lists_invitations_members_and_invite_flow() -> Result<(), CoreError> {
    let server = FakeServer::new(jam_fixtures());
    let app = opentui::testing::TestApp::new(120, 36);
    let (wakeup, pending) = crate::app::build_wakeup(app.proxy());
    let (core, root) = start_fake_core(&server, false, wakeup)?;
    let tui = crate::app::mount(&app, core.clone(), pending, false, ThemeVariant::Dark);
    let _ = sign_in(&app);
    app.press("escape");
    app.press("shift+d");
    let _ = wait_frame(&app, Duration::from_secs(2), |text| {
        text.contains("invited you") && text.contains("bob")
    });

    let (accept, invite) = {
        let state = tui.state.borrow();
        let view = crate::overlays::view(&state)
            .ok_or_else(|| CoreError::Storage("devices overlay missing".to_owned()))?;
        let rows = view.rows().to_vec();
        let accept = rows.iter().find_map(|row| match &row.action {
            Action::Commands(commands) => commands.iter().find_map(|command| {
                matches!(command, Command::AcceptInvitation { id } if *id == Id::from(42))
                    .then(|| command.clone())
            }),
            _ => None,
        });
        let invite = rows
            .iter()
            .any(|row| matches!(row.action, Action::Modal(Modal::Invite)));
        assert!(
            rows.iter().any(|row| row.label.contains("carol")),
            "sent invitation row missing"
        );
        assert!(
            rows.iter().any(|row| row.label.contains("End Jam")),
            "end Jam row missing"
        );
        (accept, invite)
    };
    assert!(accept.is_some(), "accept invitation row missing");
    assert!(invite, "invite row missing");
    let _ = core.dispatch(accept.unwrap_or(Command::EndJam));
    {
        let mut state = tui.state.borrow_mut();
        wait_until(&mut state, Duration::from_secs(3), |state| {
            state.snapshot.connect.invitations.received.is_empty()
        });
        let _ = state.popover.take();
        state.open_modal(Modal::Invite);
        let prompt = crate::overlays::view(&state)
            .ok_or_else(|| CoreError::Storage("invite modal missing".to_owned()))?;
        assert_eq!(prompt.title.trim(), "Invite to Jam");
        state.submit_invite("dave");
    }
    {
        let mut state = tui.state.borrow_mut();
        wait_until(&mut state, Duration::from_secs(3), |state| {
            state
                .snapshot
                .connect
                .invitations
                .sent
                .iter()
                .any(|inv| inv.to == "dave")
        });
    }
    assert!(
        server
            .jam_calls
            .lock()
            .is_ok_and(|calls| { calls.iter().any(|call| call == "invite:dave:Contributor") })
    );
    {
        let mut state = tui.state.borrow_mut();
        state.open_modal(Modal::Invite);
        state.cycle_invite_role();
        state.submit_invite("erin");
    }
    {
        let mut state = tui.state.borrow_mut();
        wait_until(&mut state, Duration::from_secs(3), |state| {
            state
                .snapshot
                .connect
                .invitations
                .sent
                .iter()
                .any(|inv| inv.to == "erin")
        });
    }
    assert!(
        server
            .jam_calls
            .lock()
            .is_ok_and(|calls| { calls.iter().any(|call| call == "invite:erin:Controller") })
    );
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn jam_guest_only_sees_leave_and_update_keeps_invite_open() -> Result<(), CoreError> {
    let mut fixture = jam_fixtures();
    fixture.invitations = Invitations::default();
    fixture.session.members = vec![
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
    let server = FakeServer::new(fixture);
    let app = opentui::testing::TestApp::new(120, 36);
    let (wakeup, pending) = crate::app::build_wakeup(app.proxy());
    let (core, root) = start_fake_core(&server, false, wakeup)?;
    let tui = crate::app::mount(&app, core.clone(), pending, false, ThemeVariant::Dark);
    let _ = sign_in(&app);
    app.press("escape");
    app.press("shift+d");
    let _ = wait_frame(&app, Duration::from_secs(2), |text| {
        text.contains("Guest in bob")
    });
    {
        let state = tui.state.borrow();
        let view = crate::overlays::view(&state)
            .ok_or_else(|| CoreError::Storage("devices overlay missing".to_owned()))?;
        let rows = view.rows().to_vec();
        let has_label = |needle: &str| rows.iter().any(|row| row.label.contains(needle));
        assert!(has_label("Guest in"), "guest row missing");
        let commands: Vec<&Command> = rows
            .iter()
            .flat_map(|row| match &row.action {
                Action::Commands(commands) => commands.iter().collect(),
                _ => Vec::new(),
            })
            .collect();
        assert!(commands.iter().any(|cmd| matches!(cmd, Command::LeaveJam)));
        assert!(!commands.iter().any(|cmd| matches!(
            cmd,
            Command::SetMemberRole { .. } | Command::RemoveMember { .. }
        )));
        assert!(
            !rows
                .iter()
                .any(|row| matches!(row.action, Action::Modal(Modal::Invite)))
        );
    }
    {
        let mut state = tui.state.borrow_mut();
        state.open_modal(Modal::Invite);
        state.apply_event(Event::JamUpdated {
            request_id: RequestId(999),
        });
        assert_eq!(state.modal, Some(Modal::Invite));
    }
    core.shutdown();
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
