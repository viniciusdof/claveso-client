use std::collections::HashMap;
use std::sync::Arc;

use claveso_sdk::protocol::limits::MAX_M3U_BYTES;
use claveso_sdk::protocol::{Id, PlaylistDetail, SmartRules, Track};
use tokio::sync::mpsc;

use super::{Apply, QueryDone, Reply, reply};
use crate::ports::ServerGateway;
use crate::{Command, CoreError, Event, RequestId};

pub(super) struct PlaylistLane {
    pub(super) gateway: Arc<dyn ServerGateway>,
    pub(super) revisions: HashMap<Id, i64>,
}

impl PlaylistLane {
    pub(super) async fn run(
        mut self,
        mut rx: mpsc::UnboundedReceiver<(RequestId, Command)>,
        tx: mpsc::UnboundedSender<QueryDone>,
        epoch: u64,
    ) {
        while let Some((request_id, command)) = rx.recv().await {
            let apply = self.handle(request_id, command).await;
            if tx
                .send(QueryDone {
                    epoch,
                    reply: Reply::Apply(apply),
                    in_flight: None,
                })
                .is_err()
            {
                return;
            }
        }
    }

    async fn handle(&mut self, request_id: RequestId, command: Command) -> Apply {
        let edited_id = match &command {
            Command::RenamePlaylist { id, .. }
            | Command::SetPlaylistRules { id, .. }
            | Command::AddToPlaylist { id, .. }
            | Command::RemoveFromPlaylist { id, .. }
            | Command::MoveInPlaylist { id, .. } => Some(*id),
            _ => None,
        };
        let result = match command {
            Command::LoadPlaylists { query } => {
                return reply(
                    request_id,
                    self.gateway.playlists(&query).await,
                    move |actor, page| {
                        actor
                            .shared
                            .emit(&Event::PlaylistsLoaded { request_id, page });
                    },
                );
            }
            Command::LoadPlaylist { id } => {
                let result = self.gateway.playlist(id).await;
                if let Ok(detail) = &result {
                    self.remember(detail);
                }
                return reply(request_id, result, move |actor, detail| {
                    actor.emit_playlist_loaded(request_id, detail);
                });
            }
            Command::DeletePlaylist { id } => {
                let result = self.gateway.delete_playlist(id).await;
                if result.is_ok() {
                    self.revisions.remove(&id);
                }
                return reply(request_id, result, move |actor, ()| {
                    actor
                        .shared
                        .emit(&Event::PlaylistDeleted { request_id, id });
                });
            }
            Command::CreatePlaylist { name, tracks } => {
                self.gateway.create_playlist(&name, &tracks).await
            }
            Command::CreateSmartPlaylist { name, rules } => {
                self.gateway.create_smart_playlist(&name, &rules).await
            }
            Command::ImportPlaylist { name, content } => {
                if content.len() > MAX_M3U_BYTES {
                    Err(CoreError::Validation(format!(
                        "M3U playlist exceeds the {MAX_M3U_BYTES} byte limit"
                    )))
                } else {
                    self.gateway
                        .import_playlist(name.as_deref(), &content)
                        .await
                }
            }
            Command::RenamePlaylist { id, name } => self.edit(id, PlaylistEdit::Rename(name)).await,
            Command::SetPlaylistRules { id, rules } => {
                self.edit(id, PlaylistEdit::Rules(rules)).await
            }
            Command::AddToPlaylist { id, tracks } => self.edit(id, PlaylistEdit::Add(tracks)).await,
            Command::RemoveFromPlaylist { id, position } => {
                self.edit(id, PlaylistEdit::Remove(position)).await
            }
            Command::MoveInPlaylist { id, from, to } => {
                self.edit(id, PlaylistEdit::Move { from, to }).await
            }
            _ => return Box::new(|_| {}),
        };
        match result {
            Ok(detail) => {
                self.remember(&detail);
                Box::new(move |actor| {
                    actor.shared.emit(&Event::PlaylistUpdated {
                        request_id,
                        detail: Box::new(detail),
                    });
                })
            }
            Err(CoreError::Conflict) => {
                let reloaded = match edited_id {
                    Some(id) => self.gateway.playlist(id).await.ok(),
                    None => None,
                };
                if let Some(detail) = &reloaded {
                    self.remember(detail);
                }
                Box::new(move |actor| {
                    if let Some(detail) = reloaded {
                        actor.emit_playlist_loaded(request_id, detail);
                    }
                    actor.emit_error(Some(request_id), CoreError::Conflict);
                })
            }
            Err(err) => Box::new(move |actor| actor.emit_error(Some(request_id), err)),
        }
    }

    fn remember(&mut self, detail: &PlaylistDetail) {
        self.revisions
            .insert(detail.playlist.id, detail.playlist.revision);
    }

    async fn edit(&self, id: Id, edit: PlaylistEdit) -> Result<PlaylistDetail, CoreError> {
        let gateway = &self.gateway;
        let revision = match (self.revisions.get(&id), &edit) {
            (Some(&revision), _) => revision,
            (None, PlaylistEdit::Rename(_) | PlaylistEdit::Rules(_) | PlaylistEdit::Add(_)) => {
                gateway.playlist(id).await?.playlist.revision
            }
            (None, PlaylistEdit::Remove(_) | PlaylistEdit::Move { .. }) => {
                return Err(CoreError::Conflict);
            }
        };
        match edit {
            PlaylistEdit::Rename(name) => gateway.rename_playlist(id, revision, &name).await,
            PlaylistEdit::Rules(rules) => gateway.set_playlist_rules(id, revision, &rules).await,
            PlaylistEdit::Add(tracks) => gateway.add_to_playlist(id, revision, &tracks).await,
            PlaylistEdit::Remove(position) => {
                gateway.remove_from_playlist(id, revision, position).await
            }
            PlaylistEdit::Move { from, to } => {
                gateway.move_in_playlist(id, revision, from, to).await
            }
        }
    }
}

enum PlaylistEdit {
    Rename(String),
    Rules(SmartRules),
    Add(Vec<Id>),
    Remove(usize),
    Move { from: usize, to: usize },
}

pub(super) fn playable_queue(
    detail: &PlaylistDetail,
    start_index: usize,
) -> Result<(Vec<Track>, usize), CoreError> {
    let playable = detail
        .entries
        .get(start_index)
        .is_some_and(|entry| entry.track.is_some());
    if !playable {
        return Err(CoreError::EntryUnavailable);
    }
    let start = detail.entries[..start_index]
        .iter()
        .filter(|entry| entry.track.is_some())
        .count();
    let tracks = detail
        .entries
        .iter()
        .filter_map(|entry| entry.track.clone())
        .collect();
    Ok((tracks, start))
}
