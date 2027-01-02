//! The portable profile's Reconfigure variant remains fail-closed on V2 and
//! on a second machine. A binding is usable only with Core's current, verified
//! projection for this exact identity. The plugin has no credential handle.
use super::{Application, Network, Routes, Uuid, Value, fingerprint, json};
use crate::profile::Settings;
use serde::Deserialize;

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Bound {
    identity_id: String,
    revision: String,
    network: Network,
    #[serde(default)]
    authenticated: bool,
    session: bool,
}

impl Application {
    pub(super) fn valid(&self) -> bool {
        !self.revision.is_empty()
            && self.revision.len() <= 128
            && self.revision.bytes().all(|b| b.is_ascii_hexdigit())
            && self.network != Network::Application
            && (!self.authenticated || matches!(self.network, Network::Manual { .. }))
            && self.independent.len() <= 256
            && self.independent.iter().all(|(binding, proxy)| {
                binding.get_version_num() == 4
                    && proxy.revision.len() == 64
                    && proxy.revision.bytes().all(|b| b.is_ascii_hexdigit())
                    && Uuid::parse_str(&proxy.identity_id)
                        .is_ok_and(|id| !id.is_nil() && id.to_string() == proxy.identity_id)
                    && matches!(proxy.network, Network::Manual { .. })
            })
    }

    fn get(&self, settings: &Settings, id: &str) -> Option<&Bound> {
        self.independent
            .get(settings.bindings.get(id)?)
            .filter(|item| item.identity_id == id)
    }

    pub(super) fn changed(
        &self,
        next: &Self,
        settings: &Settings,
        id: &str,
        selected: &Network,
    ) -> bool {
        match selected {
            Network::Application => {
                (self.authenticated, &self.network, &self.revision)
                    != (next.authenticated, &next.network, &next.revision)
            }
            Network::Reconfigure => self.get(settings, id) != next.get(settings, id),
            _ => false,
        }
    }
}

impl Routes {
    fn bound(&self, settings: &Settings, id: &str) -> Option<&Bound> {
        self.app.as_ref()?.get(settings, id)
    }

    pub(crate) fn route_for<'a>(
        &'a self,
        settings: &Settings,
        id: &str,
        selected: &'a Network,
    ) -> &'a Network {
        if selected == &Network::Reconfigure {
            return self.bound(settings, id).map_or(selected, |b| &b.network);
        }
        self.route(selected)
    }

    pub(crate) fn binding_for(&self, settings: &Settings, id: &str, selected: &Network) -> String {
        if selected == &Network::Reconfigure
            && let Some(proxy) = self.bound(settings, id)
        {
            return fingerprint(selected, &proxy.network, &proxy.revision);
        }
        self.binding(selected)
    }

    pub(crate) fn authenticated(&self, settings: &Settings, id: &str, selected: &Network) -> bool {
        match selected {
            Network::Application => self.app.as_ref().is_some_and(|a| a.authenticated),
            Network::Reconfigure => self.bound(settings, id).is_some_and(|b| b.authenticated),
            _ => false,
        }
    }

    pub(super) fn independent(&self, settings: &Settings, id: &str) -> Option<Value> {
        let binding = settings.bindings.get(id)?;
        Some(match self.bound(settings, id) {
            Some(item) => json!({"configured":true, "network":item.network,
                "authenticated":item.authenticated, "session":item.session}),
            None => json!({"configured":!binding.is_nil(), "network":null}),
        })
    }
}

impl crate::Session {
    pub(crate) fn suspend_routes(
        &mut self,
        value: Value,
    ) -> Result<(), taomni_plugin_api::RpcError> {
        #[derive(Deserialize)]
        #[serde(tag = "intent", rename_all = "camelCase", deny_unknown_fields)]
        enum Request {
            SuspendRoutes {
                application: bool,
                bindings: Option<Vec<Uuid>>,
            },
        }
        let Request::SuspendRoutes {
            application,
            bindings,
        } = serde_json::from_value(value).map_err(|_| crate::local_policy::stale())?;
        let Some(mut snapshot) = self.routes.app.clone() else {
            return Ok(());
        };
        if application {
            snapshot.network = Network::Reconfigure;
            snapshot.authenticated = false;
            snapshot.revision = Uuid::new_v4().simple().to_string();
        }
        snapshot.independent.retain(|binding, _| {
            bindings
                .as_ref()
                .is_some_and(|keys| !keys.contains(binding))
        });
        self.observe_application(Some(snapshot))
    }
}
