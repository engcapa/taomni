//! Only encrypted messages enter the mailbox. All transitions check the
//! authenticated route, the exact request transcript and the selected peer.
use super::*;
use remote::encode;
use serde::de::DeserializeOwned;
mod approval;
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn request_name(r: &Route) -> String {
    format!("q2-{}-{}", r.receiver.simple(), r.request.simple())
}
fn key(kind: &str, r: &Route) -> String {
    format!("{kind}2-{}", r.request.simple())
}
pub(super) fn ticket(r: &Route, check: &str) -> Value {
    json!({"request":r.request,"check":check,"expires":r.expires,"receiver":r.receiver})
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    delivery: Frame,
    archive: Frame,
}
impl Remote {
    async fn get_mail<T: DeserializeOwned>(&self, key: &str, ctx: &Context) -> Result<T> {
        serde_json::from_slice(&self.read(key, 32768, ctx).await?)
            .map_err(|_| "PAIR_MISMATCH".into())
    }
    async fn exists(&self, key: &str, ctx: &Context) -> Result<bool> {
        Ok(self.list(key, ctx).await?.iter().any(|k| k == key))
    }
}
fn message(device: Device, check: &str, state: &str) -> Message {
    Message {
        device,
        check: check.into(),
        state: state.into(),
        credential: None,
    }
}
fn matches(msg: &Message, id: Uuid, check: &str, state: &str) -> Result<()> {
    if msg.device.id != id || msg.check != check || msg.state != state {
        return Err("PAIR_MISMATCH".into());
    }
    msg.device.validate()
}
fn pending(local: &Enrollment, parent: &str, request: Uuid) -> Result<Route> {
    let route = &local.pending.as_ref().ok_or("PAIR_CLOSED")?.route;
    if local.parent != parent
        || route.request != request
        || route.sender != local.device
        || route.kind != "request"
        || !matches!(local.phase.as_str(), "waiting" | "installing")
    {
        return Err("PAIR_MISMATCH".into());
    }
    Ok(route.clone())
}

impl Access<'_> {
    async fn close_pair(
        &self,
        settings: &mut Settings,
        local: &mut Enrollment,
        state: &str,
    ) -> Result<Value> {
        secrets::forget(self.profile, local.id()).await?;
        local.phase = "closed".into();
        local.pending = None;
        self.persist(settings, local)?;
        Ok(json!({"state":state}))
    }
    pub(super) async fn request(
        &self,
        settings: &mut Settings,
        parent: String,
        id: Uuid,
        receiver: Uuid,
        name: String,
        password: Zeroizing<String>,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let remote = self.locate(settings, &parent, id).await?;
        let old = if settings.stores.iter().any(|s| s.id() == id) {
            Some(self.enrolled(settings, id)?)
        } else {
            None
        };
        let head = remote.current(old.as_ref(), self.ctx).await?;
        let peer = head.identity(receiver)?;
        if let Some(mut old) = old {
            if old.parent != parent {
                return Err("IDENTITY_CHANGED".into());
            }
            if old.phase == "waiting" {
                let frame = old.pending.as_ref().ok_or("PAIR_CLOSED")?;
                if frame.route.expires <= now() {
                    self.close_pair(settings, &mut old, "expired").await?;
                } else {
                    frame
                        .route
                        .validate(&remote.context, head.generation, now())?;
                    if frame.route.receiver != receiver {
                        return Err("PAIR_MISMATCH".into());
                    }
                    let locker = secrets::unlock(self.app, self.profile, &old).await?;
                    self.check(&auth)?;
                    remote
                        .put(
                            &request_name(&frame.route),
                            &encode(frame)?,
                            frame.route.request,
                            self.ctx,
                        )
                        .await?;
                    return Ok(ticket(
                        &frame.route,
                        locker.check.as_deref().ok_or("PAIR_CLOSED")?,
                    ));
                }
            }
            if old.phase != "closed" {
                return Err("STORAGE_EXISTS".into());
            }
            if now().saturating_sub(old.last_request) < 5000 {
                return Err("RATE_LIMITED".into());
            }
        }
        let mut local = self.new_local(
            parent,
            remote.folder.clone(),
            id,
            head.generation,
            "waiting",
        )?;
        local.pin(&head)?;
        let mut locker = Locker::new(name, None)?;
        let temp = DeviceKey::generate()?;
        let created = now();
        let route = Route {
            context: remote.context.clone(),
            generation: head.generation,
            request: Uuid::now_v7(),
            receiver,
            sender: local.device,
            created,
            expires: created + 600_000,
            kind: "request".into(),
        };
        let (frame, check) = temp.send(
            &route,
            peer,
            &message(locker.device(local.device), "", "waiting"),
        )?;
        locker.temporary = Some(temp);
        locker.check = Some(check.clone());
        local.pending = Some(frame.clone());
        local.last_request = created;
        self.check(&auth)?;
        secrets::lock(self.app, self.profile, &local, &locker).await?;
        self.persist(settings, &local)?;
        self.check(&auth)?;
        remote
            .put(
                &request_name(&route),
                &encode(&frame)?,
                route.request,
                self.ctx,
            )
            .await?;
        self.check(&auth)?;
        Ok(ticket(&route, &check))
    }
    pub(super) async fn cancel_request(
        &self,
        settings: &mut Settings,
        parent: &str,
        id: Uuid,
        request: Uuid,
    ) -> Result<Value> {
        let mut local = self.enrolled(settings, id)?;
        let route = pending(&local, parent, request)?;
        if local.phase != "waiting" {
            return Err("PAIR_CLOSED".into());
        }
        if route.expires <= now() {
            return self.close_pair(settings, &mut local, "expired").await;
        }
        let remote = self.locate(settings, parent, id).await?;
        let head = remote.current(Some(&local), self.ctx).await?;
        route.validate(&remote.context, head.generation, now())?;
        let locker = secrets::unlock(self.app, self.profile, &local).await?;
        if remote.exists(&key("d", &route), self.ctx).await? {
            return Err("PAIR_CLOSED".into());
        }
        let cancel = key("x", &route);
        if !remote.exists(&cancel, self.ctx).await? {
            let peer = head.identity(route.receiver)?;
            let msg = message(
                locker.device(local.device),
                locker.check.as_deref().ok_or("PAIR_CLOSED")?,
                "cancelled",
            );
            let (frame, _) = locker.temporary.as_ref().ok_or("PAIR_CLOSED")?.send(
                &route.next("cancel", false),
                peer,
                &msg,
            )?;
            remote
                .put(&cancel, &encode(&frame)?, request, self.ctx)
                .await?;
        }
        self.close_pair(settings, &mut local, "cancelled").await
    }
    pub(super) async fn receive(
        &self,
        settings: &mut Settings,
        parent: &str,
        id: Uuid,
        request: Uuid,
        check: &str,
        password: Zeroizing<String>,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let mut local = self.enrolled(settings, id)?;
        let route = pending(&local, parent, request)?;
        if route.expires <= now() && local.phase == "waiting" {
            return self.close_pair(settings, &mut local, "expired").await;
        }
        let remote = self.locate(settings, parent, id).await?;
        let head = remote.current(Some(&local), self.ctx).await?;
        let peer = head.identity(route.receiver)?;
        let mut locker = secrets::unlock(self.app, self.profile, &local).await?;
        if locker.check.as_deref() != Some(check) {
            return Err("PAIR_MISMATCH".into());
        }
        if remote.exists(&key("x", &route), self.ctx).await? {
            if local.phase == "installing" {
                return Err("PAIR_MISMATCH".into());
            }
            return self.close_pair(settings, &mut local, "cancelled").await;
        }
        let decision = key("d", &route);
        if !remote.exists(&decision, self.ctx).await? {
            if local.phase == "installing" {
                return Err("HISTORY_MISSING".into());
            }
            let original = local.pending.as_ref().ok_or("PAIR_CLOSED")?;
            self.check(&auth)?;
            remote
                .put(&request_name(&route), &encode(original)?, request, self.ctx)
                .await?;
            return Ok(json!({"state":"waiting"}));
        }
        let device = locker.device(local.device);
        let answer: Answer = remote.get_mail(&decision, self.ctx).await?;
        let answer_hash = digest(&encode(&answer)?);
        if local.phase == "installing" && local.decision_hash.as_ref() != Some(&answer_hash) {
            return Err("PAIR_MISMATCH".into());
        }
        if local.phase == "waiting" {
            route.validate(&remote.context, head.generation, now())?;
            let temp = locker.temporary.as_ref().ok_or("PAIR_CLOSED")?;
            let (mut msg, _, _) =
                temp.read(&answer.delivery, &route.next("decision", true), Some(peer))?;
            if msg.device.key != peer {
                return Err("PAIR_MISMATCH".into());
            }
            if msg.state == "rejected" {
                matches(&msg, route.receiver, check, "rejected")?;
                return self.close_pair(settings, &mut local, "rejected").await;
            }
            matches(&msg, route.receiver, check, "approved")?;
            locker.code = Some(msg.credential.take().ok_or("PAIR_MISMATCH")?);
            let directory = remote.open(&locker.recovery()?, &head, self.ctx).await?;
            if !directory.catalog.devices.contains(&device)
                || !directory.catalog.devices.contains(&msg.device)
            {
                return Err("PAIR_MISMATCH".into());
            }
            route.validate(&remote.context, head.generation, now())?;
            self.check(&auth)?;
            // Keep the request key until installation is durable so a crash
            // between credential and settings writes can replay this decision.
            secrets::lock(self.app, self.profile, &local, &locker).await?;
            local.pin(&head)?;
            local.phase = "installing".into();
            local.decision_hash = Some(answer_hash);
            let (receipt, _) = locker.key.send(
                &route.next("receipt", false),
                peer,
                &message(device, check, "joined"),
            )?;
            local.receipt = Some(receipt);
            self.persist(settings, &local)?;
        }
        if head.identity(local.device)? != locker.key.public {
            return Err("ACCESS_REVOKED".into());
        }
        self.check(&auth)?;
        locker.temporary = None;
        secrets::lock(self.app, self.profile, &local, &locker).await?;
        let ack = key("a", &route);
        let receipt = local.receipt.as_ref().ok_or("PAIR_MISMATCH")?;
        remote
            .put(&ack, &encode(receipt)?, request, self.ctx)
            .await?;
        local.decision_hash = None;
        local.receipt = None;
        self.check(&auth)?;
        local.phase = "bound".into();
        local.pending = None;
        self.persist(settings, &local)?;
        Ok(json!({"state":"joined"}))
    }
}
