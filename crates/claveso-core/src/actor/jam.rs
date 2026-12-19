use super::CoreActor;
use crate::ports::ServerGateway;
use crate::{Command, Event, RequestId};

impl CoreActor {
    pub(super) fn handle_jam_command(
        &self,
        request_id: RequestId,
        gateway: std::sync::Arc<dyn ServerGateway>,
        command: Command,
    ) {
        self.spawn_query(
            request_id,
            async move {
                let result = match command {
                    Command::InviteToSession { username, role } => {
                        gateway.invite(&username, role).await.map(|_| ())
                    }
                    Command::AcceptInvitation { id } => gateway.accept_invitation(id).await,
                    Command::DismissInvitation { id } => gateway.dismiss_invitation(id).await,
                    Command::SetMemberRole { user_id, role } => {
                        gateway.set_member_role(user_id, role).await
                    }
                    Command::RemoveMember { user_id } => gateway.remove_member(user_id).await,
                    Command::EndJam => gateway.end_jam().await,
                    Command::LeaveJam => gateway.leave_jam().await,
                    _ => Ok(()),
                };
                result?;
                gateway.invitations().await
            },
            move |actor, invitations| {
                actor.shared.update_snapshot(|snapshot| {
                    snapshot.connect.invitations = invitations;
                });
                actor.shared.emit(&Event::JamUpdated { request_id });
            },
        );
    }
}
