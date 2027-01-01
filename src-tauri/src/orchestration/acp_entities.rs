//! ACP v2 live entity authority. IDs, session relationships and provider
//! content stay inside the actor. Only ephemeral ordinals cross the UI.
use super::{OrchestrationError, Value, invalid, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[cfg(target_os = "linux")]
#[path = "acp_background_retention.rs"]
mod retention;
#[cfg(target_os = "linux")]
pub(in crate::orchestration::acp_actor) use retention::Retained;

const LIMIT: usize = 4096;
const LIST_LIMIT: usize = 1024;
const VALID_MS: i64 = 60_000;
type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Terminal,
    Tool,
    Child,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Tool => "toolCall",
            Self::Child => "subagent",
        }
    }

    fn field(self) -> &'static str {
        match self {
            Self::Terminal => "terminalId",
            Self::Tool => "toolCallId",
            Self::Child => "sessionId",
        }
    }
}

fn id(raw: &Value) -> Result<&str> {
    raw.as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control))
        .ok_or_else(invalid)
}

#[derive(Clone, PartialOrd, Ord, PartialEq, Eq)]
struct Key {
    owner: String,
    kind: Kind,
    native: String,
}

impl Key {
    fn new(owner: &str, kind: Kind, value: &Value) -> Result<Self> {
        Ok(Self {
            owner: owner.into(),
            kind,
            native: id(&value[kind.field()])?.into(),
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Unknown,
    Running,
    Ended,
}

#[derive(Default)]
struct Item {
    ordinal: usize,
    phase: Phase,
    cancel: bool,
    attempted: bool,
    // Child sessions can be used again. A new turn must be observed after
    // the previous one stopped before a new decision may be taken.
    idle_seen: bool,
}

impl Item {
    fn control_visible(&self) -> bool {
        self.phase == Phase::Running && self.cancel
    }

    fn update_phase(&mut self, kind: Kind, phase: Phase) {
        if kind == Kind::Child {
            if phase == Phase::Ended {
                self.idle_seen = true;
            } else if phase == Phase::Running && self.idle_seen {
                self.idle_seen = false;
                self.attempted = false;
            }
        } else if self.phase == Phase::Ended {
            return;
        }
        self.phase = phase;
    }
}

struct Review {
    token: String,
    authority: String,
    expires: i64,
    revision: u64,
}

#[derive(Default)]
pub(super) struct Entities {
    #[cfg(target_os = "linux")]
    tracker: Option<retention::Tracker>,
    root: String,
    resume: bool,
    replayed: BTreeSet<String>,
    parents: BTreeMap<String, Key>,
    items: BTreeMap<Key, Item>,
    lists: BTreeMap<String, Vec<Key>>,
    listed: usize,
    revision: u64,
    review: Option<Review>,
}

pub(in crate::orchestration::acp_actor) struct Selection {
    pub method: &'static str,
    pub params: Value,
    pub kind: &'static str,
    pub ordinal: usize,
    key: Key,
    expires: i64,
    revision: u64,
}

impl Entities {
    pub(super) fn child_of(&self, root: &str, session: &str) -> bool {
        self.root == root && self.parents.contains_key(session)
    }

    pub(super) fn bind(&mut self, session: &str, resume: bool) -> Result<()> {
        if self.root.is_empty() {
            self.root = session.to_owned();
            self.resume = resume;
        } else if self.root != session {
            return Err(invalid());
        }
        Ok(())
    }

    fn changed(&mut self) -> Result<()> {
        self.review = None;
        self.revision = self.revision.checked_add(1).ok_or_else(invalid)?;
        Ok(())
    }

    // Only a known parent may announce a child. Because each new child is
    // fresh and the root already exists this also excludes longer cycles.
    fn announce(&mut self, key: &Key) -> Result<()> {
        if key.native == self.root || key.native == key.owner {
            return Err(invalid());
        }
        if let Some(previous) = self.parents.get(&key.native) {
            if previous != key {
                return Err(invalid());
            }
        } else {
            if self.parents.len() >= LIMIT {
                return Err(invalid());
            }
            self.parents.insert(key.native.clone(), key.clone());
        }
        Ok(())
    }

    pub(super) fn observe(&mut self, session: &str, update: &Value) -> Result<()> {
        if session != self.root && !self.parents.contains_key(session) {
            // Foreign notifications never establish authority.
            return Ok(());
        }
        let name = update["sessionUpdate"].as_str().ok_or_else(invalid)?;
        #[cfg(target_os = "linux")]
        self.seal_before_completion(session, update);
        #[cfg(target_os = "linux")]
        if let Some(tracker) = &mut self.tracker {
            tracker.observe(
                &self.root,
                session,
                update,
                self.resume && !self.replayed.contains(session),
            )?;
        }
        if name == "replay_complete" {
            if self.resume && !self.replayed.insert(session.to_owned()) {
                return Err(invalid());
            }
            return self.changed();
        }
        let replay = self.resume && !self.replayed.contains(session);
        if name == "subagent_update" {
            self.announce(&Key::new(session, Kind::Child, update)?)?;
        }
        if replay {
            // Ancestry is useful for interpreting a child's replay marker.
            // Historical capabilities and state must never be actionable.
            return Ok(());
        }
        let kind = match name {
            "terminal_update" => Kind::Terminal,
            "tool_call_update" => Kind::Tool,
            "subagent_update" => Kind::Child,
            "state_update" => return self.snapshot(session, update),
            _ => return Ok(()),
        };
        let key = Key::new(session, kind, update)?;
        let ordinal = self.items.len() + 1;
        if ordinal > LIMIT && !self.items.contains_key(&key) {
            return Err(invalid());
        }
        let item = self.items.entry(key.clone()).or_insert_with(|| Item {
            ordinal,
            phase: if kind == Kind::Terminal {
                Phase::Running
            } else {
                Phase::Unknown
            },
            ..Default::default()
        });
        let before = (item.cancel, item.phase);
        // An omitted patch keeps the old value. null and {} both remove
        // cancellation. A boolean is never a capability object.
        if let Some(caps) = update.get("capabilities") {
            item.cancel = caps["cancel"].is_object();
        }
        match kind {
            Kind::Terminal => {
                if let Some(exit) = update.get("exitStatus").filter(|v| !v.is_null()) {
                    if !exit.is_object() {
                        return Err(invalid());
                    }
                    item.update_phase(kind, Phase::Ended);
                }
            }
            Kind::Tool => {
                if let Some(status) = update.get("status") {
                    let phase = match status.as_str() {
                        Some("in_progress" | "paused" | "pending") => Phase::Running,
                        Some("completed" | "failed" | "cancelled") => Phase::Ended,
                        _ => Phase::Unknown,
                    };
                    item.update_phase(kind, phase);
                }
            }
            Kind::Child => {
                if let Some(state) = update.get("state") {
                    // The parent can advertise a live child before that
                    // child's own replay barrier. Only its mirror applies.
                    self.snapshot(&key.native, state)?;
                    return self.changed();
                }
            }
        }
        if before != (item.cancel, item.phase) {
            self.changed()?;
        }
        Ok(())
    }

    fn snapshot(&mut self, session: &str, update: &Value) -> Result<()> {
        if let Some(key) = self.parents.get(session) {
            let phase = match update["state"].as_str() {
                Some("running" | "requires_action") => Phase::Running,
                Some("idle") => Phase::Ended,
                _ => Phase::Unknown,
            };
            if let Some(item) = self.items.get_mut(key) {
                item.update_phase(Kind::Child, phase);
            }
        }
        if let Some(old) = self.lists.remove(session) {
            self.listed -= old.len();
        }
        self.changed()?;
        let raw = &update["background"];
        if raw.is_null() {
            return Ok(());
        }
        let rows = raw
            .as_array()
            .filter(|list| list.len() <= LIST_LIMIT)
            .ok_or_else(invalid)?;
        let mut unique = BTreeSet::new();
        for row in rows {
            let kind = match id(&row["type"])? {
                "terminal" => Kind::Terminal,
                "tool_call" => Kind::Tool,
                "subagent" => Kind::Child,
                _ => continue,
            };
            let key = Key::new(session, kind, row)?;
            if (kind == Kind::Child && key.native == session) || !unique.insert(key) {
                return Err(invalid());
            }
        }
        self.listed += unique.len();
        if self.listed > LIMIT {
            return Err(invalid());
        }
        self.lists
            .insert(session.into(), unique.into_iter().collect());
        Ok(())
    }

    fn visible(&self) -> Vec<(&Key, &Item, usize)> {
        let mut todo = vec![(self.root.as_str(), 0)];
        let mut entries = Vec::new();
        while let Some((session, parent)) = todo.pop() {
            let Some(keys) = self.lists.get(session) else {
                continue;
            };
            for key in keys {
                let Some(item) = self.items.get(key) else {
                    continue;
                };
                if item.control_visible() {
                    entries.push((key, item, parent));
                }
                if key.kind == Kind::Child && self.parents.get(&key.native) == Some(key) {
                    todo.push((&key.native, item.ordinal));
                }
            }
        }
        entries.sort_unstable_by_key(|(_, item, _)| item.ordinal);
        entries
    }

    pub(super) fn inspect(&mut self, authority: String, now: i64) -> Result<Value> {
        let review = Review {
            token: Uuid::new_v4().to_string(),
            expires: now.checked_add(VALID_MS).ok_or_else(invalid)?,
            revision: self.revision,
            authority,
        };
        let rows = self.visible().into_iter().map(|(key,item,parent)| json!({
            "ordinal":item.ordinal, "kind":key.kind.name(),"parent":parent,"attempted":item.attempted
        })).collect::<Vec<_>>();
        let view = json!({"status":"available","review":review.token,"expiresAtMs":review.expires,"items":rows});
        #[cfg(target_os = "linux")]
        let view = if let Some(tree) = self.tree_review()? {
            let mut value = view;
            value["tree"] = tree;
            value
        } else if let Some(counts) = self.unavailable_direct()? {
            let mut value = view;
            value["unavailable"] = json!(counts);
            value
        } else {
            view
        };
        self.review = Some(review);
        Ok(view)
    }

    pub(super) fn select(
        &mut self,
        token: &str,
        ordinal: usize,
        authority: &str,
        now: i64,
    ) -> Result<Selection> {
        #[cfg(target_os = "linux")]
        let _ = self.tree_review()?;
        let review = self.review.as_ref().ok_or_else(invalid)?;
        if review.revision != self.revision
            || review.authority != authority
            || review.token != token
            || review.expires <= now
        {
            return Err(invalid());
        }
        let (key, _, _) = self
            .visible()
            .into_iter()
            .find(|(_, item, _)| item.ordinal == ordinal && !item.attempted)
            .ok_or_else(invalid)?;
        let key = key.clone();
        let (method, params) = match key.kind {
            Kind::Child => ("session/cancel", json!({"sessionId":key.native})),
            Kind::Tool => (
                "tool_call/cancel",
                json!({"sessionId":key.owner,"toolCallId":key.native}),
            ),
            Kind::Terminal => (
                "terminal/cancel",
                json!({"sessionId":key.owner,"terminalId":key.native}),
            ),
        };
        let expires = review.expires;
        self.changed()?;
        self.items.get_mut(&key).ok_or_else(invalid)?.attempted = true;
        Ok(Selection {
            key: key.clone(),
            method,
            params,
            kind: key.kind.name(),
            ordinal,
            expires,
            revision: self.revision,
        })
    }

    pub(super) fn current(&self, selection: &Selection, now: i64) -> bool {
        #[cfg(target_os = "linux")]
        if self.tree_review().is_err() {
            return false;
        }
        self.revision == selection.revision
            && now < selection.expires
            && self.items.get(&selection.key).is_some_and(|item| {
                item.ordinal == selection.ordinal
                    && item.attempted
                    && item.phase == Phase::Running
                    && item.cancel
            })
    }
}
