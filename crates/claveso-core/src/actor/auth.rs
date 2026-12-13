use std::sync::Arc;

use tracing::{debug, warn};

use super::CoreActor;
use crate::config::{ProfileId, ServerProfile};
use crate::ports::SecretKey;
use crate::snapshot::AuthState;
use crate::{CoreError, Event, RequestId};

impl CoreActor {
    #[expect(
        clippy::too_many_arguments,
        reason = "maps fields directly from Command::SignIn"
    )]
    pub(super) async fn handle_sign_in(
        &mut self,
        request_id: RequestId,
        profile_id: ProfileId,
        label: String,
        base_url: String,
        username: String,
        password: &str,
        device_name: Option<String>,
    ) {
        match self
            .try_sign_in(profile_id, label, base_url, username, password, device_name)
            .await
        {
            Ok(()) => {
                self.shared.emit(&Event::SignedIn { request_id });
                self.handle_connect(Some(request_id)).await;
                self.flush_history(false);
            }
            Err(err) => {
                self.reset_signed_out();
                self.emit_error(Some(request_id), err);
            }
        }
    }

    async fn try_sign_in(
        &mut self,
        profile_id: ProfileId,
        label: String,
        base_url: String,
        username: String,
        password: &str,
        device_name: Option<String>,
    ) -> Result<(), CoreError> {
        self.disconnect_session();
        self.shared.update_snapshot(|snapshot| {
            snapshot.auth = AuthState::SigningIn {
                profile_id: profile_id.clone(),
            };
        });

        let gateway = self.gateway_factory.build(&base_url, None)?;
        let server_info = gateway.info().await?;
        let device_name = device_name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.config.device_name.clone());
        let sign_in = gateway.sign_in(&username, password, &device_name).await?;
        let authed_gateway = self
            .gateway_factory
            .build(&base_url, Some(&sign_in.token))?;

        let secret_key = SecretKey::new(profile_id.clone(), self.config.client_flavor);
        self.secrets.set(&secret_key, &sign_in.token)?;

        let profile = ServerProfile {
            id: profile_id.clone(),
            label,
            base_url,
            username: sign_in.user.username.clone(),
        };
        if let Err(err) = self.store.upsert_profile(&profile, true) {
            let _ = self.secrets.delete(&secret_key);
            return Err(err);
        }

        self.active_profile = Some(profile);
        self.set_gateway(Some(authed_gateway));
        self.server_info = Some(server_info.clone());

        let (profiles, _) = self.store.list_profiles().unwrap_or_default();
        let pending = self
            .store
            .pending_history_count(Some(&profile_id))
            .unwrap_or(0);
        self.shared.update_snapshot(|snapshot| {
            snapshot.profiles = Arc::new(profiles);
            snapshot.active_profile_id = Some(profile_id.clone());
            snapshot.pending_history_count = pending;
            snapshot.auth = AuthState::SignedIn {
                profile_id: profile_id.clone(),
                user: sign_in.user,
                device_id: Some(sign_in.device_id),
                server_info: Box::new(server_info),
            };
        });
        self.sync_quality_with_server();
        self.load_listen_rule().await;
        Ok(())
    }

    pub(super) async fn activate_profile(
        &mut self,
        request_id: Option<RequestId>,
        profile_id: &ProfileId,
    ) {
        match self.try_activate_profile(profile_id).await {
            Ok(()) => {
                self.handle_connect(request_id).await;
                self.flush_history(false);
            }
            Err(err) => {
                self.reset_signed_out();
                if request_id.is_some() || !matches!(err, CoreError::AuthRequired) {
                    self.emit_error(request_id, err);
                }
            }
        }
    }

    async fn try_activate_profile(&mut self, profile_id: &ProfileId) -> Result<(), CoreError> {
        self.disconnect_session();
        let (profiles, _) = self.store.list_profiles()?;
        let profile = profiles
            .iter()
            .find(|profile| profile.id == *profile_id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("profile {profile_id} not found")))?;
        let _ = self.store.set_active_profile(profile_id);
        let pending = self
            .store
            .pending_history_count(Some(profile_id))
            .unwrap_or(0);
        self.shared.update_snapshot(|snapshot| {
            snapshot.active_profile_id = Some(profile_id.clone());
            snapshot.pending_history_count = pending;
            snapshot.auth = AuthState::SigningIn {
                profile_id: profile_id.clone(),
            };
        });

        let key = SecretKey::new(profile_id.clone(), self.config.client_flavor);
        let token = self.secrets.get(&key)?.ok_or(CoreError::AuthRequired)?;
        let gateway = self
            .gateway_factory
            .build(&profile.base_url, Some(&token))?;
        let (user, server_info) = tokio::try_join!(gateway.me(), gateway.info())?;

        self.active_profile = Some(profile);
        self.set_gateway(Some(gateway));
        self.server_info = Some(server_info.clone());

        self.shared.update_snapshot(|snapshot| {
            snapshot.auth = AuthState::SignedIn {
                profile_id: profile_id.clone(),
                user,
                device_id: None,
                server_info: Box::new(server_info),
            };
        });
        self.sync_quality_with_server();
        self.load_listen_rule().await;
        Ok(())
    }

    async fn load_listen_rule(&self) {
        let Some(gateway) = self.active_gateway.clone() else {
            return;
        };
        match gateway.listen_rule().await {
            Ok(rule) => self
                .shared
                .update_snapshot(|snapshot| snapshot.listen_rule = Some(rule)),
            Err(err) => debug!(%err, "listen rule unavailable"),
        }
    }

    pub(super) async fn handle_sign_out(&mut self, request_id: RequestId) {
        self.disconnect_session();
        if let Some(gateway) = self.set_gateway(None)
            && let Err(err) = gateway.sign_out().await
        {
            warn!(%err, "server sign-out failed; clearing local token anyway");
        }
        if let Some(profile) = self.active_profile.take() {
            let key = SecretKey::new(profile.id, self.config.client_flavor);
            if let Err(err) = self.secrets.delete(&key) {
                self.emit_error(Some(request_id), err);
            }
        }
        self.server_info = None;
        self.reset_signed_out();
    }

    pub(super) async fn handle_remove_profile(
        &mut self,
        request_id: RequestId,
        profile_id: &ProfileId,
    ) {
        let removing_active = self
            .active_profile
            .as_ref()
            .is_some_and(|active| active.id == *profile_id);
        if removing_active {
            self.handle_sign_out(request_id).await;
        } else {
            let key = SecretKey::new(profile_id.clone(), self.config.client_flavor);
            let _ = self.secrets.delete(&key);
        }
        if let Err(err) = self.store.remove_profile(profile_id) {
            self.emit_error(Some(request_id), err);
            return;
        }
        let (profiles, active_id) = self.store.list_profiles().unwrap_or_default();
        self.shared.update_snapshot(|snapshot| {
            snapshot.profiles = Arc::new(profiles);
            snapshot.active_profile_id = active_id;
        });
    }
}
