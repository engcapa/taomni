//! An approver checks only its own mailbox. An encrypted copy addressed to
//! the sender authenticates its previous decision without storing another
//! copy of the delegated credential.
use super::*;
struct Invitation {
    route: Route,
    check: String,
    device: Device,
    temporary: String,
}
fn archive(route: &Route, delivery: &Frame) -> Result<Route> {
    let mut route = route.next(&format!("archive/{}", digest(&encode(delivery)?)), true);
    route.receiver = route.sender;
    Ok(route)
}
impl Opened {
    async fn invitation(&self, name: &str, ctx: &Context) -> Result<Invitation> {
        let frame: Frame = self.remote.get_mail(name, ctx).await?;
        let route = &frame.route;
        if request_name(route) != name
            || route.receiver != self.local.device
            || route.kind != "request"
        {
            return Err("PAIR_MISMATCH".into());
        }
        // Historical envelopes can be inspected for terminal receipts.
        // Only a live request can enter the decision path below.
        route.validate(
            &self.remote.context,
            self.head.generation,
            now().min(route.created),
        )?;
        if route.created > now().saturating_add(30_000) {
            return Err("PAIR_MISMATCH".into());
        }
        let (msg, check, temporary) = self.locker.key.read(&frame, route, None)?;
        matches(&msg, route.sender, "", "waiting")?;
        if msg.credential.is_some() || msg.device.key == temporary {
            return Err("PAIR_MISMATCH".into());
        }
        Ok(Invitation {
            route: route.clone(),
            check,
            device: msg.device.clone(),
            temporary,
        })
    }
    async fn state(
        &self,
        i: &Invitation,
        mail: &[String],
        ctx: &Context,
    ) -> Result<Option<&'static str>> {
        let route = &i.route;
        let present = |kind| mail.binary_search(&key(kind, route)).is_ok();
        let mut cancelled = false;
        if present("x") {
            let cancel: Frame = self.remote.get_mail(&key("x", route), ctx).await?;
            let (msg, _, _) =
                self.locker
                    .key
                    .read(&cancel, &route.next("cancel", false), Some(&i.temporary))?;
            matches(&msg, route.sender, &i.check, "cancelled")?;
            if msg.device != i.device {
                return Err("PAIR_MISMATCH".into());
            }
            cancelled = true;
        }
        if present("d") {
            if cancelled {
                return Err("PAIR_MISMATCH".into());
            }
            let result: Answer = self.remote.get_mail(&key("d", route), ctx).await?;
            let (msg, _, _) = self.locker.key.read(
                &result.archive,
                &archive(route, &result.delivery)?,
                Some(&self.locker.key.public),
            )?;
            if msg.state == "rejected" {
                matches(&msg, self.local.device, &i.check, "rejected")?;
                if present("a") {
                    return Err("PAIR_MISMATCH".into());
                }
                return Ok(Some("rejected"));
            }
            matches(&msg, self.local.device, &i.check, "approved")?;
            if !self.directory.catalog.devices.contains(&i.device) {
                return Err("PAIR_MISMATCH".into());
            }
            if present("a") {
                let receipt: Frame = self.remote.get_mail(&key("a", route), ctx).await?;
                let (msg, _, _) = self.locker.key.read(
                    &receipt,
                    &route.next("receipt", false),
                    Some(&i.device.key),
                )?;
                matches(&msg, route.sender, &i.check, "joined")?;
                if msg.device != i.device {
                    return Err("PAIR_MISMATCH".into());
                }
                return Ok(Some("joined"));
            }
            return Ok(Some("approved"));
        }
        if present("a") {
            return Err("PAIR_MISMATCH".into());
        }
        Ok(cancelled.then_some("cancelled"))
    }
}

impl Access<'_> {
    pub(in crate::storage::security) async fn requests(
        &self,
        settings: &mut Settings,
        id: Uuid,
    ) -> Result<Value> {
        let opened = self.open_store(settings, id).await?;
        let prefix = format!("q2-{}-", opened.local.device.simple());
        let mail = opened.remote.list("", self.ctx).await?;
        let mut incoming = Vec::new();
        let mut decisions = Vec::new();
        for name in mail
            .iter()
            .rev()
            .filter(|n| n.starts_with(&prefix))
            .take(128)
        {
            let i = opened.invitation(name, self.ctx).await?;
            let route = &i.route;
            let terminal = opened.state(&i, &mail, self.ctx).await?;
            let state = if route.expires <= now() && matches!(terminal, None | Some("approved")) {
                Some("expired")
            } else {
                terminal
            };
            if let Some(state) = state {
                decisions.push(json!({"request":route.request,"state":state}));
            } else {
                incoming.push(json!({"request":route.request,"receiver":route.receiver,
                    "check":i.check,"created":route.created,"expires":route.expires,
                    "name":i.device.name,"platform":i.device.platform}));
            }
        }
        self.app.state::<AppState>().core.vault.storage_session()?;
        Ok(json!({"incoming":incoming,"decisions":decisions}))
    }
    pub(in crate::storage::security) async fn decide(
        &self,
        settings: &mut Settings,
        id: Uuid,
        request: Uuid,
        check: &str,
        approve: bool,
        password: Zeroizing<String>,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let mut opened = self.open_store(settings, id).await?;
        let name = format!("q2-{}-{}", opened.local.device.simple(), request.simple());
        let invitation = opened.invitation(&name, self.ctx).await?;
        if check != invitation.check {
            return Err("PAIR_MISMATCH".into());
        }
        let route = &invitation.route;
        route.validate(&opened.remote.context, opened.head.generation, now())?;
        let mail = opened.remote.list("", self.ctx).await?;
        if let Some(state) = opened.state(&invitation, &mail, self.ctx).await? {
            if matches!(
                (state, approve),
                ("rejected", false) | ("approved" | "joined", true)
            ) {
                return Ok(json!({"state":state}));
            }
            return Err("PAIR_CLOSED".into());
        }
        if approve
            && !opened
                .directory
                .catalog
                .devices
                .contains(&invitation.device)
        {
            opened
                .directory
                .catalog
                .register(invitation.device.clone())?;
            self.publish(settings, &mut opened, &auth).await?;
        }
        let state = if approve { "approved" } else { "rejected" };
        let device = opened.locker.device(opened.local.device);
        let mut msg = message(device, check, state);
        if approve {
            msg.credential = Some(opened.locker.recovery()?.code().to_string());
        }
        let (delivery, _) =
            opened
                .locker
                .key
                .send(&route.next("decision", true), &invitation.temporary, &msg)?;
        let copy = message(msg.device.clone(), check, state);
        let (archive, _) = opened.locker.key.send(
            &archive(route, &delivery)?,
            &opened.locker.key.public,
            &copy,
        )?;
        let answer = Answer { delivery, archive };
        let remote = &opened.remote;
        let head = remote.current(Some(&opened.local), self.ctx).await?;
        if head.hash()? != opened.local.hash {
            return Err("STALE_REVIEW".into());
        }
        let mail = remote.list("", self.ctx).await?;
        if opened.state(&invitation, &mail, self.ctx).await?.is_some() {
            return Err("PAIR_CLOSED".into());
        }
        route.validate(&remote.context, head.generation, now())?;
        self.check(&auth)?;
        remote
            .put(&key("d", route), &encode(&answer)?, request, self.ctx)
            .await?;
        Ok(json!({"state":state}))
    }
}

#[test]
fn archived_decision_is_bound_to_delivery_and_contains_no_grant() {
    let a = Locker::new("a".into(), None).unwrap();
    let b = DeviceKey::generate().unwrap();
    let route = Route {
        context: "test".into(),
        generation: 1,
        request: Uuid::new_v4(),
        receiver: Uuid::new_v4(),
        sender: Uuid::new_v4(),
        created: 1,
        expires: 600001,
        kind: "request".into(),
    };
    let mut answer = message(a.device(route.receiver), "transcript", "approved");
    answer.credential = Some("synthetic-only".into());
    let (mut delivery, _) = a
        .key
        .send(&route.next("decision", true), &b.public, &answer)
        .unwrap();
    let copy = message(answer.device.clone(), "transcript", "approved");
    let reference = archive(&route, &delivery).unwrap();
    let (sealed, _) = a.key.send(&reference, &a.key.public, &copy).unwrap();
    let (opened, _, _) = a
        .key
        .read(&sealed, &reference, Some(&a.key.public))
        .unwrap();
    assert!(opened.credential.is_none());
    delivery.body.push('0');
    assert!(
        a.key
            .read(
                &sealed,
                &archive(&route, &delivery).unwrap(),
                Some(&a.key.public)
            )
            .is_err()
    );
}
