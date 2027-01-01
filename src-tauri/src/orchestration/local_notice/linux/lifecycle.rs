//! State changes have separate commit, external submission and readback
//! boundaries. Never hold a SQLite guard across transport discovery or a reply.
use super::*;

impl Client {
    fn manager(&self) -> &Manager {
        &self.service.desktop_actions.notifications
    }
    fn binding(&self) -> &Binding {
        &self.original.binding
    }
    fn valid(&self) -> Result<()> {
        verify_live_mutation(&self.service, COMMAND, self.original.epoch)?;
        if !self.window.current(self.original.renderer)
            || !self.service.is_primary_writer()
            || self.service.is_read_only()
            || self.binding().generation != self.service.generation()
        {
            return Err(denied());
        }
        Ok(())
    }

    fn owned<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _guard = self.service.authority_guard(COMMAND, self.original.epoch)?;
        self.service
            .with_owner_subscription(&self.binding().subscription_id, || {
                self.valid()?;
                f()
            })
    }

    fn source(&self, store: &OrchestrationStore, expires: i64) -> Result<Source> {
        self.valid()?;
        if self.binding().generation != store.generation() {
            return Err(denied());
        }
        let source = proof::load(store, &self.binding().target)?;
        proof::scope(store, self.original.epoch, expires)?;
        Ok(source)
    }

    fn response(&self, view: Value) -> Value {
        json!({"binding":self.binding(),"result":view})
    }

    pub(super) fn inspect<T>(&self, check: impl FnOnce(Source, Status) -> Result<T>) -> Result<T> {
        let store = self.service.store_guard()?;
        let source = self.source(&store, now_ms().saturating_add(TTL))?;
        let status = receipt::status(&store, &source, now_ms())?;
        self.owned(|| check(source, status))
    }

    pub(super) fn stage(
        &self,
        source: Source,
        language: Language,
        endpoint: transport::Endpoint,
    ) -> Result<Value> {
        if !self.window.local() {
            return Err(denied());
        }
        self.inspect(|current, status| {
            if current != source || status != Status::Available {
                return Err(denied());
            }
            let ticket = Ticket {
                owner: self.original.clone(),
                source,
                endpoint,
                language,
                token: fresh(),
                started: now_ms(),
                timer: Instant::now(),
            };
            self.manager().stage(ticket).map(|v| self.response(v))
        })
    }

    pub(super) fn claim(&self, review: &str, language: Language) -> Result<Arc<Ticket>> {
        if !uuid(review) {
            return Err(denied());
        }
        if !self.window.local() {
            return Err(denied());
        }
        self.owned(|| self.manager().claim(&self.original, review, language))
    }

    pub(super) fn reserve(&self, t: &Arc<Ticket>) -> Result<Attempt> {
        self.service
            .commit_admitted(COMMAND, self.original.epoch, |store| {
                if self.original != t.owner || self.source(store, t.expires())? != t.source {
                    return Err(denied());
                }
                self.service
                    .with_owner_subscription(&self.binding().subscription_id, || {
                        self.manager().guarded(t, false, || {
                            receipt::reserve(store, &t.source, t.language, now_ms())
                        })
                    })
            })
    }

    pub(super) fn enqueue(
        &self,
        t: &Arc<Ticket>,
        attempt: &Attempt,
        submit: impl FnOnce() -> bool,
    ) -> Result<bool> {
        // At this point the private socket is already connected, the service
        // identity rechecked and the frame prepared. Never wait on a writer,
        // a transport, a reply or a second submission inside admission.
        if !self.window.local() {
            return Err(denied());
        }
        let store = self.service.try_store_guard()?;
        if self.original != t.owner || self.source(&store, t.expires())? != t.source {
            return Err(denied());
        }
        receipt::verify(&store, &t.source, attempt, now_ms())?;
        self.owned(|| {
            self.manager().guarded(t, true, || {
                self.window
                    .enqueue(self.original.renderer, || t.live(now_ms()) && submit())
            })
        })
    }

    pub(super) fn conclude(
        &self,
        t: &Arc<Ticket>,
        attempt: &Attempt,
        result: Outcome,
    ) -> Result<Value> {
        self.manager().finish(t);
        if self.original != t.owner {
            return Err(denied());
        }
        // No action can be reconstructed from the attempt itself. Failure
        // to persist a final decision leaves the durable uncertain state.
        self.service
            .commit_admitted(COMMAND, self.original.epoch, |store| {
                if store.generation() != self.binding().generation {
                    return Err(denied());
                }
                receipt::finish(store, &t.source, attempt, result, now_ms())
            })?;
        self.inspect(|source, status| {
            if source != t.source || status != Status::Recorded(attempt.clone(), Some(result)) {
                return Err(denied());
            }
            Ok(self.response(status.view()))
        })
    }

    async fn blocking<T: Send + 'static>(
        self: &Arc<Self>,
        task: impl FnOnce(&Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let current = Arc::clone(self);
        tokio::task::spawn_blocking(move || task(&current))
            .await
            .map_err(|_| denied())?
    }

    async fn review(self: &Arc<Self>, language: Language) -> Result<Value> {
        let _permit = self.manager().busy.try_lock().map_err(|_| denied())?;
        let (source, eligibility) = self
            .blocking(|c| c.inspect(|s, state| Ok((s, state))))
            .await?;
        if eligibility != Status::Available {
            return Err(denied());
        }
        // Probe only after an explicit request. No Notify call, permission
        // prompt, shell execution or service activation occurs here.
        let Ok(endpoint) = transport::inspect().await else {
            return self
                .blocking(move |c| {
                    c.inspect(|current, status| {
                        if current != source || status != Status::Available {
                            return Err(denied());
                        }
                        Ok(c.response(json!({"status":"unavailable"})))
                    })
                })
                .await;
        };
        self.blocking(move |c| c.stage(source, language, endpoint))
            .await
    }

    async fn send(self: &Arc<Self>, review: &str, language: Language) -> Result<Value> {
        let _permit = self.manager().busy.try_lock().map_err(|_| denied())?;
        let t = self.claim(review, language)?;
        let item = Arc::clone(&t);
        let attempt = match self.blocking(move |c| c.reserve(&item)).await {
            Ok(attempt) => attempt,
            Err(err) => {
                self.manager().finish(&t);
                return Err(err);
            }
        };
        let result =
            match transport::Submission::open(&t.endpoint, self.binding().target.state, language)
                .await
            {
                Err(_) => Outcome::NotAccepted,
                Ok(submission) => match self.enqueue(&t, &attempt, || submission.enqueue()) {
                    Err(_) => Outcome::NotAccepted,
                    Ok(false) => Outcome::Uncertain,
                    Ok(true) => submission.wait().await,
                },
            };
        self.blocking(move |c| c.conclude(&t, &attempt, result))
            .await
    }

    pub(super) async fn run(self, command: Command) -> Result<Value> {
        let client = Arc::new(self);
        match command {
            Command::Status {} => {
                client
                    .blocking(|c| c.inspect(|_, status| Ok(c.response(status.view()))))
                    .await
            }
            Command::Review { language } => client.review(language).await,
            Command::Cancel { review } if uuid(&review) => client.owned(|| {
                client
                    .manager()
                    .cancel(&client.original, &review)
                    .map(|v| client.response(v))
            }),
            Command::Submit {
                review,
                language,
                confirmed: true,
            } => client.send(&review, language).await,
            _ => Err(denied()),
        }
    }
}
