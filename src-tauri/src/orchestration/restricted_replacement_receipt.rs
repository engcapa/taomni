//! Private receipts for one explicitly reviewed joint-departure replacement.
//! Old aggregate-only grants have no such evidence and cannot be inferred.
use super::*;
use serde_json::Value;

const CONSENT: &str = "budget.restricted.joint-replacement-consent.v1";
const MAX_BYTES: usize = 32 * 1024;
const MAX_RECEIPT: usize = 256 * 1024;
fn private_key(operation: &str) -> String {
    format!("budget.restricted.joint.v1.{operation}")
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct JointApproval {
    pub(super) prior: String,
    pub(super) prior_at: i64,
    pub(super) depth: usize,
    #[serde(deserialize_with = "bounded_seats")]
    pub(super) seats: Vec<JointSeat>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct JointSeat {
    pub(super) member: Member,
    #[serde(deserialize_with = "bounded_consent")]
    pub(super) consent: Value,
}

fn bounded_consent<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Value, D::Error> {
    let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
    if raw.get().len() > MAX_BYTES {
        return Err(serde::de::Error::custom("oversized replacement consent"));
    }
    serde_json::from_str(raw.get()).map_err(serde::de::Error::custom)
}
fn bounded_seats<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<JointSeat>, D::Error> {
    struct Seats;
    impl<'de> serde::de::Visitor<'de> for Seats {
        type Value = Vec<JointSeat>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("three to seven distinct replacement consents")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut seats = Vec::with_capacity(7);
            while seats.len() < 7 {
                let Some(seat) = seq.next_element::<JointSeat>()? else {
                    break;
                };
                seats.push(seat);
            }
            if seats.len() < 3 || seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                return Err(serde::de::Error::custom(
                    "invalid replacement consent count",
                ));
            }
            Ok(seats)
        }
    }
    d.deserialize_seq(Seats)
}

impl JointSeat {
    pub(super) fn role(&self) -> Result<&str> {
        self.consent["type"].as_str().ok_or_else(reset_required)
    }
    pub(super) fn alias(&self) -> Result<&str> {
        if matches!(self.role()?, "readmit" | "readmitInactive") {
            &self.consent["original"]["accountAlias"]
        } else {
            &self.consent["accountAlias"]
        }
        .as_str()
        .ok_or_else(reset_required)
    }
    fn matches_paid_terms(&self) -> Result<bool> {
        let Some((amount, turns)) = self.member.paid_summary() else {
            return Ok(false);
        };
        let earlier = self.member.prior_summary()?;
        let kind = self.role()?;
        if self.consent["settledNano"] != amount
            || self.consent["turns"] != turns
            || (kind == "carry" && earlier.is_none())
            || (kind == "continue" && earlier.is_some())
        {
            return Ok(false);
        }
        if kind == "continue" {
            return Ok(true);
        }
        let (paid, total, periods) = earlier.unwrap_or_else(|| ("0".into(), 0, 0));
        Ok(self.consent["earlierNano"] == paid
            && self.consent["earlierTurns"] == total
            && self.consent["earlierPeriods"] == periods)
    }
}

pub(super) fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Funding {
    // A legacy decision predates both kinds of consent evidence. Removing
    // only the master field cannot disable a proven joint restriction.
    pub(super) fn has_joint_fragments(&self, s: &OrchestrationStore) -> Result<bool> {
        s.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)
                OR EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?2)",
                params![
                    private_key(&self.operation),
                    format!("joint-replacement:{}", self.operation)
                ],
                |r| r.get(0),
            )
            .map_err(|_| reset_required())
    }

    fn seat_digest(&self, proof: &JointApproval, index: usize, at: i64) -> Result<String> {
        let seat = proof.seats.get(index).ok_or_else(reset_required)?;
        let body = json!(seat).to_string();
        if body.len() > MAX_BYTES {
            return Err(reset_required());
        }
        Ok(hash(
            &json!([
                CONSENT,
                self.operation,
                self.review,
                self.profile,
                self.authorities,
                self.scope,
                self.previous,
                self.next,
                self.amount,
                at,
                proof.prior,
                proof.prior_at,
                proof.depth,
                index,
                body
            ])
            .to_string(),
        ))
    }

    pub(in crate::orchestration) fn capture_joint_seats(
        &mut self,
        s: &OrchestrationStore,
        prior: &OriginalFunding,
        depth: usize,
        closing: &[Member],
        consents: &Value,
        at: i64,
    ) -> Result<()> {
        let consents = consents.as_array().ok_or_else(reset_required)?;
        if s.conn.is_autocommit()
            || !(2..=6).contains(&closing.len())
            || closing.len() != self.members.len()
            || !(2..=MAX_REVIEW_PERIODS).contains(&depth)
            || consents.len() != closing.len() + 1
        {
            return Err(reset_required());
        }
        let newcomer = self
            .members
            .iter()
            .filter(|m| closing.iter().all(|p| p.key != m.key))
            .collect::<Vec<_>>();
        let [returned] = newcomer.as_slice() else {
            return Err(reset_required());
        };
        let seats = closing
            .iter()
            .chain(std::iter::once(*returned))
            .zip(consents)
            .map(|(member, consent)| JointSeat {
                member: member.clone(),
                consent: consent.clone(),
            })
            .collect();
        let (prior, prior_at) = prior.joint_parent();
        let proof = JointApproval {
            prior: prior.into(),
            prior_at,
            depth,
            seats,
        };
        let operation = format!("joint-replacement:{}", self.operation);
        for i in 0..proof.seats.len() {
            // Leave full consent and private opening ancestry only in the
            // controlled grant, not as public audit payloads.
            let digest = self.seat_digest(&proof, i, at)?;
            if s.conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                VALUES(?1,'desktop:main',?2,'confirmed',?3,?4)",
                    params![operation, CONSENT, digest, at],
                )
                .map_err(|_| reset_required())?
                != 1
            {
                return Err(reset_required());
            }
        }
        let body = json!(&proof).to_string();
        if body.len() > MAX_RECEIPT
            || s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                    params![private_key(&self.operation), body, at],
                )
                .map_err(|_| reset_required())?
                != 1
        {
            return Err(reset_required());
        }
        let anchor = hash(&body);
        self.joint_receipt(s, at, &anchor)?;
        self.joint_replacement = Some(anchor);
        Ok(())
    }

    pub(super) fn joint_receipt(
        &self,
        s: &OrchestrationStore,
        at: i64,
        anchor: &str,
    ) -> Result<JointApproval> {
        let raw: String = s
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1 AND updated_at=?2
             AND length(CAST(value_json AS BLOB)) BETWEEN 2 AND ?3",
                params![private_key(&self.operation), at, MAX_RECEIPT as i64],
                |r| r.get(0),
            )
            .map_err(|_| reset_required())?;
        if !valid_digest(anchor) || hash(&raw) != anchor {
            return Err(reset_required());
        }
        let proof: JointApproval = serde_json::from_str(&raw).map_err(|_| reset_required())?;
        if json!(&proof).to_string() != raw {
            return Err(reset_required());
        }
        self.verify_seats(s, at, &proof)?;
        Ok(proof)
    }

    fn verify_seats(&self, s: &OrchestrationStore, at: i64, proof: &JointApproval) -> Result<()> {
        if !valid_digest(&proof.prior)
            || !(2..=MAX_REVIEW_PERIODS).contains(&proof.depth)
            || proof.prior_at >= self.previous
            || !(2..=6).contains(&self.members.len())
        {
            return Err(reset_required());
        }
        let mut statement=s.conn.prepare("SELECT CASE WHEN actor='desktop:main' AND policy=?2
            AND decision='confirmed' AND created_at=?3 AND length(CAST(result AS BLOB))=64 THEN result END
            FROM audit_log WHERE operation_id=?1 ORDER BY id LIMIT 8").map_err(|_|reset_required())?;
        let rows = statement
            .query_map(
                params![format!("joint-replacement:{}", self.operation), CONSENT, at],
                |r| r.get::<_, String>(0),
            )
            .map_err(|_| reset_required())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| reset_required())?;
        if rows.len() != self.members.len() + 1 || proof.seats.len() != rows.len() {
            return Err(reset_required());
        }
        let (mut keys, mut aliases, mut refs) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let (mut exits, mut restored) = (0, 0);
        for (idx, row) in rows.iter().enumerate() {
            if self.seat_digest(proof, idx, at)? != *row {
                return Err(reset_required());
            }
            let seat = &proof.seats[idx];
            let r = seat.consent["reference"]
                .as_str()
                .filter(|x| valid_digest(x))
                .ok_or_else(reset_required)?;
            if !keys.insert(seat.member.key.clone())
                || !aliases.insert(seat.alias()?.to_owned())
                || !refs.insert(r.to_owned())
            {
                return Err(reset_required());
            }
            let current = self.members.iter().find(|m| m.key == seat.member.key);
            match seat.role()? {
                "continue" | "carry" | "leave" if idx < self.members.len() => {
                    let leave = seat.role()? == "leave";
                    if !seat.matches_paid_terms()?
                        || (leave && current.is_some())
                        || (!leave && current != Some(&seat.member))
                        || seat.consent["remainingNano"]
                            != seat.member.closing_balance()?.to_string()
                        || seat.consent["limitNano"] != seat.member.limit
                        || seat.consent["resetAtMs"] != seat.member.end
                    {
                        return Err(reset_required());
                    }
                    exits += usize::from(leave);
                }
                "readmit" | "readmitInactive"
                    if idx == self.members.len() && current == Some(&seat.member) =>
                {
                    if (seat.role()? == "readmit") != seat.member.opening.is_none() {
                        return Err(reset_required());
                    }
                    restored += 1;
                }
                _ => return Err(reset_required()),
            }
        }
        if exits != 1 || restored != 1 {
            return Err(reset_required());
        }
        Ok(())
    }
}
