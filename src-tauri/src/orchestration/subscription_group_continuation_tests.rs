//! Independently signed contributors to the same previously approved
//! run. No provider login, network, payment or external process is used.
use super::*;
use crate::orchestration::budget_cycles::restricted::OriginalFunding;

#[path = "subscription_ended_payer_tests.rs"]
mod ended_payers;
#[path = "subscription_exhausted_tests.rs"]
mod exhausted;
#[path = "subscription_expired_payer_tests.rs"]
mod expired_payers;
#[path = "subscription_expired_roster_tests.rs"]
mod expired_roster;
#[path = "subscription_inactive_tests.rs"]
mod inactive;
#[path = "subscription_lapsed_tests.rs"]
mod lapsed;
#[path = "subscription_mixed_tests.rs"]
mod mixed;
#[path = "subscription_subset_tests.rs"]
mod subset;
#[path = "subscription_unused_tests.rs"]
mod unused;
#[path = "subscription_voluntary_payer_tests.rs"]
mod voluntary;

const NEXT: &str = "7777777777777777777777777777777777777777777777777777777777777777";

struct Payer {
    identity: Identity,
    dispatch: String,
    session: String,
    end: i64,
    personal_end: Option<i64>,
    personal_amount: usize,
    agent: &'static str,
}

impl Payer {
    fn new(f: &Fixture, end: i64, other: bool) -> Self {
        let mut who = f.identity();
        if other {
            who["provider"] = json!("codex");
            who["issuer"] = json!("other");
            who["account"] = json!("verified-b");
            who["instance"] = json!("instance-b");
            who["proofId"] = json!("proof-b");
        }
        Self {
            identity: serde_json::from_value(who).unwrap(),
            dispatch: if other { "dispatch-b" } else { "dispatch-a" }.to_owned(),
            session: if other { "session-b" } else { "session-a" }.to_owned(),
            end,
            personal_end: None,
            personal_amount: 250,
            agent: if other { "Codex" } else { "Claude Code" },
        }
    }

    fn alias(&self) -> String {
        self.identity.account_alias("generation-a")
    }
    fn reset(&self) -> i64 {
        self.personal_end.unwrap_or(self.end - 60_000)
    }
    fn scope(&self, run: &str) -> String {
        build_budget_scope_key(
            &self.identity.account,
            &self.identity.provider,
            "local",
            run,
            Some(self.reset()),
        )
    }

    fn issue(&self, s: &mut OrchestrationStore, run: &str) -> Result<Member, OrchestrationError> {
        let issuer = hex::encode(Sha256::digest(
            json!([
                "taomni.subscription.issuer-alias.v1",
                "generation-a",
                self.identity.provider,
                self.identity.issuer
            ])
            .to_string()
            .as_bytes(),
        ));
        let participant = json!({"accountAlias":self.alias(),"provider":self.identity.provider,
                "issuerAlias":&issuer[..16],"planId":"monthly","revision":"1","endMs":self.end});
        let amount = self.personal_amount.to_string();
        let id = issue_test_limit(
            s,
            run,
            self.identity.clone(),
            &participant,
            self.reset(),
            101,
            &amount,
        )?;
        s.pin_login_witness(&self.identity, &"a".repeat(64), 101)?;
        Member::bind(s, &self.identity, run, self.reset(), &amount, &id)
    }

    fn dispatch(&self, s: &mut OrchestrationStore, run: &str) -> Result<(), OrchestrationError> {
        let task=s.create_task(&CreateTaskParams{
            run_id:run.to_owned(),title:"review".into(),agent_id:self.agent.into(),
            parent_task_id:None,depends_on:vec![],branch:None,
            spec:json!({"estimatedTurnNano":"20","turnMode":"reserve","accountScope":self.identity.account}),
            requested_scope:vec!["worktree:read".into()],
        },103)?.0;
        s.conn
            .execute(
                "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
                grant_set_id,epoch,state,submission,created_at,fenced_at)
                VALUES(?1,?2,1,?3,'local','wt-'||?1,'grant-'||?1,1,'fenced','accepted',104,105)",
                params![self.dispatch, task, self.agent],
            )
            .unwrap();
        s.conn.execute(
            "UPDATE tasks SET state='failed',active_dispatch_id=?1,attempt_count=1,updated_at=105 WHERE id=?2",
            params![self.dispatch,task],
        ).unwrap();
        s.bind_billing_identity(
            &self.dispatch,
            &self.identity.provider,
            &self.session,
            Some(&self.identity),
            104,
        )?;
        s.conn.execute(
            "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
              VALUES('sess-'||?1,?1,?2,'fixture',?3,?4,'worktree',104)",
            params![self.dispatch,self.identity.provider,self.identity.account,self.session],
        ).unwrap();
        s.fence_stopped_actor(&self.dispatch, Some(1), &exit(true), 106)
    }

    fn settle(&self, d: &Data, cost: usize, next: bool) {
        self.settle_period(d, cost, if next { 2 } else { 1 });
    }

    fn settle_period(&self, d: &Data, cost: usize, number: usize) {
        self.settle_payment(d, cost, number, number);
    }

    fn settle_payment(&self, d: &Data, cost: usize, period: usize, number: usize) {
        let (turn, at) = match period {
            1 => ("turn-1", 104),
            2 => ("turn-2", 204),
            3 => ("turn-3", 304),
            4 => ("turn-4", 404),
            5 => ("turn-5", 504),
            6 => ("turn-6", 604),
            7 => ("turn-7", 704),
            8 => ("turn-8", 804),
            9 => ("turn-9", 904),
            _ => panic!("unexpected signed billing period"),
        };
        let native = format!("{}-{turn}", self.session);
        let receipt = format!("invoice-{native}");
        let cap = self.scope(&d.run);
        let mut bill = d.f.invoice(&self.dispatch);
        bill["cycleEndMs"] = json!(self.end);
        bill["identity"] = json!(self.identity);
        bill["nativeSession"] = json!(self.session);
        bill["nativeTurn"] = json!(native);
        bill["receiptId"] = json!(receipt);
        bill["reservationTurnId"] = json!(turn);
        bill["meteredAtMs"] = json!(at + 1);
        bill["issuedAtMs"] = json!(at + 4);
        let credit = 17 - cost;
        let estimate = Some(20.min((self.personal_amount / number) as u128));
        bill["subscription"] = json!({"planId":"monthly","coveredNano":credit.to_string()});
        bill["totalNano"] = json!(cost.to_string());
        d.owner
            .commit(|s| {
                s.reserve_budget_turn(&cap, &self.dispatch, turn, estimate, true, at)?;
                with_test_claim(
                    &self.dispatch,
                    self.identity.clone(),
                    "a".repeat(64),
                    || s.reserve_budget_turn(&d.scope, &self.dispatch, turn, estimate, true, at),
                )?;
                s.record_reservation_request_link(
                    &self.dispatch,
                    turn,
                    Some(turn),
                    Some(&native),
                    Some(&receipt),
                    at,
                )?;
                s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), at + 6)?;
                s.settle_dispatch_budgets(&self.dispatch, "unknown", at + 6)?;
                s.reconcile_dispatch_budgets_from_ledger(&self.dispatch, at + 7)?;
                assert_eq!(
                    s.query_budget_status(&cap)?.settled_nano,
                    (cost * number).to_string()
                );
                Ok(())
            })
            .unwrap();
        let mut report = covered(report(&d.f, &self.dispatch), credit * number);
        report["identity"] = json!(self.identity);
        report["cycleEndMs"] = json!(self.end);
        report["reportId"] = json!(format!("report-{}", self.dispatch));
        report["observedAtMs"] = json!(at + 16);
        report["issuedAtMs"] = json!(at + 17);
        report["revision"] = json!(number);
        d.install(&report);
    }
}

struct Joint {
    d: Data,
    payers: Vec<Payer>,
    review: &'static str,
}

fn joint(second: bool) -> Joint {
    with_payers(second, 2)
}

fn with_payers(second: bool, count: usize) -> Joint {
    with_deadlines(second, count, &[])
}

fn with_deadlines(second: bool, count: usize, boundaries: &[(usize, i64)]) -> Joint {
    source_periods(second, count, boundaries, &[])
}

fn source_periods(
    second: bool,
    count: usize,
    boundaries: &[(usize, i64)],
    personal: &[(usize, i64)],
) -> Joint {
    source_with_amounts(second, count, boundaries, personal, &[])
}

fn source_with_amounts(
    second: bool,
    count: usize,
    boundaries: &[(usize, i64)],
    personal: &[(usize, i64)],
    amounts: &[(usize, usize)],
) -> Joint {
    let f = Fixture::new();
    authorize("codex", "other");
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("joint");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let end = now_ms() + 600_000;
    let mut payers = vec![
        Payer::new(&f, end, false),
        Payer::new(&f, end + 60_000, true),
    ];
    assert!((2..=7).contains(&count));
    for n in 2..count {
        let mut payer = Payer::new(&f, end + 60_000 * n as i64, false);
        let label = (b'a' + n as u8) as char;
        payer.identity.account = format!("verified-{label}");
        payer.identity.instance = format!("instance-{label}");
        payer.identity.proof_id = format!("proof-{label}");
        payer.dispatch = format!("dispatch-{label}");
        payer.session = format!("session-{label}");
        payers.push(payer);
    }
    for &(index, reset) in boundaries {
        payers[index].end = reset + 60_000;
    }
    for &(index, amount) in amounts {
        payers[index].personal_amount = amount;
    }
    for &(index, reset) in personal {
        payers[index].personal_end = Some(reset);
    }
    let run = owner
        .commit(|s| {
            let run = s
                .create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "project".into(),
                        base_ref: "main".into(),
                        objective: "compare".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    100,
                )?
                .0;
            let scope = format!("run:{run}");
            s.set_budget_policy(&scope, 200, Some(102), 101)?;
            let mut members = payers
                .iter()
                .map(|p| p.issue(s, &run))
                .collect::<Result<Vec<_>, _>>()?;
            if payers[0].alias() < payers[1].alias() {
                members.reverse();
            }
            let initial = Funding::new(s, PREVIOUS.into(), &scope, 102, 200, "200".into(), members);
            let human = AuthenticatedPrincipal::desktop_human("main", 103);
            s.renew_funded_cycle(&human, &scope, 102, 200, 200, 103, None, Some(&initial))?;
            initial.record(s, &scope, 103)?;
            for p in &payers {
                p.dispatch(s, &run)?;
            }
            Ok(run)
        })
        .unwrap();
    let mut r = report(&f, &payers[0].dispatch);
    r["cycleEndMs"] = json!(end);
    let d = Data {
        f,
        owner,
        scope: format!("run:{run}"),
        run,
        previous: r.clone(),
        next: r,
        _folder: folder,
    };
    for payer in &payers {
        attest(&d, &payer.dispatch, &json!(payer.identity));
    }
    payers[0].settle(&d, 10, false);
    if second {
        payers[1].settle(&d, 13, false);
    }
    Joint {
        d,
        payers,
        review: PREVIOUS,
    }
}

impl Joint {
    fn open(&self) -> Value {
        let mut cmd = recheck(&self.d);
        cmd["type"] = json!("recheckGroup");
        cmd["previousFunding"] = json!(self.review);
        cmd["previousAccounts"] = json!(2);
        cmd
    }

    fn ask(&self, amount: u128) -> Value {
        let mut cmd = self.open();
        cmd["terms"] = super::request(&self.d, amount)["terms"].clone();
        cmd
    }

    fn approve(&self, amount: u128) -> Value {
        let preview = inspect(&self.d, self.ask(amount)).unwrap();
        let mut cmd = confirm(&preview);
        cmd["previousAccounts"] = json!(2);
        cmd
    }

    fn advance(&mut self) {
        self.advance_members(true);
    }

    fn advance_members(&mut self, second: bool) {
        let d = &self.d;
        d.owner
            .commit(|s| {
                let original =
                    OriginalFunding::load(s, &d.scope, 200, PREVIOUS, self.payers.len(), 201)?;
                let mut scopes = Vec::new();
                let mut members = Vec::new();
                for (p, amount) in self.payers.iter().zip([10, 13, 15, 15, 15, 15, 15]) {
                    let prior = original.payer(&p.identity)?;
                    let mut m = prior.0.clone();
                    let scope = p.scope(&d.run);
                    let turns = [((p.dispatch.clone(), "turn-1".into()), amount)]
                        .into_iter()
                        .collect();
                    m.attach_paid(s, &scope, &d.scope, 200, &turns, Some(&prior), 101, 201)?;
                    scopes.push(scope);
                    members.push(m);
                }
                original.verify_members(s, &scopes, &members)?;
                let grant = Funding::new(s, NEXT.into(), &d.scope, 200, 300, "200".into(), members);
                let owner = AuthenticatedPrincipal::desktop_human("main", 201);
                s.renew_funded_cycle(&owner, &d.scope, 200, 300, 200, 201, None, Some(&grant))?;
                grant.record(s, &d.scope, 201)?;
                Ok(())
            })
            .unwrap();
        self.payers[0].settle(d, 10, true);
        if second {
            self.payers[1].settle(d, 13, true);
        }
        self.review = NEXT;
    }
}

#[test]
fn r811_joint_approval_pairs_every_original_payer_by_identity_and_never_replenishes_the_totals() {
    let f = joint(true);
    let d = &f.d;
    let view = done(d, read(d, f.open()).unwrap()).unwrap();
    assert_eq!(view["previousFunding"], PREVIOUS);
    assert_eq!(view["accounts"].as_array().unwrap().len(), 2);
    for i in 0..2 {
        assert_eq!(
            view["payerHistory"][i]["accountAlias"],
            view["accounts"][i]["accountAlias"]
        );
        assert!(view["payerHistory"][i]["earlier"].is_null());
    }
    let before = status(d);
    assert!(inspect(d, f.ask(478)).is_err());
    assert!(inspect(d, request(d, 477)).is_err());
    assert_eq!(status(d), before);
    let action = f.approve(477);
    assert_eq!(action["consents"].as_array().unwrap().len(), 2);
    for consent in action["consents"].as_array().unwrap() {
        let first = consent["accountAlias"] == f.payers[0].alias();
        assert_eq!(consent["type"], "continue");
        assert_eq!(consent["remainingNano"], if first { "240" } else { "237" });
    }
    let receipt = renewal(d, action.clone()).unwrap();
    assert_eq!(receipt["previousAccounts"], 2);
    assert_eq!(receipt["previousFunding"], PREVIOUS);
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "23");
    assert!(renewal(d, action).is_err());
    let mut s = d.owner.store_guard().unwrap();
    for (p, available) in f.payers.iter().zip([240, 237]) {
        let cap = p.scope(&d.run);
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &cap,
                "overdraw",
                p.identity.clone(),
                &"a".repeat(64),
                available + 1
            )
            .is_err()
        );
        reserve(
            &mut s,
            &d.scope,
            &cap,
            &format!("next-{}", p.dispatch),
            p.identity.clone(),
            &"a".repeat(64),
            available,
        )
        .unwrap();
        assert_eq!(
            s.query_budget_status(&cap).unwrap().total_committed_nano,
            "250"
        );
    }
}

#[test]
fn r811_mixed_or_missing_group_decisions_cannot_renew_or_silently_exclude_a_payer() {
    let f = joint(true);
    let before = status(&f.d);
    for count in [0, 1, 3, 8] {
        let mut wrong = f.ask(12);
        wrong["previousAccounts"] = json!(count);
        assert!(inspect(&f.d, wrong).is_err());
    }
    let decision = f.approve(12);
    for i in 0..6 {
        let mut wrong = decision.clone();
        match i {
            0 => {
                wrong.as_object_mut().unwrap().remove("previousAccounts");
            }
            1 => wrong["previousAccounts"] = json!(3),
            2 => wrong["consents"].as_array_mut().unwrap().reverse(),
            3 => {
                wrong["consents"].as_array_mut().unwrap().pop();
            }
            4 => {
                wrong["consents"][0]["remainingNano"] =
                    wrong["consents"][1]["remainingNano"].clone()
            }
            _ => wrong["previousFunding"] = json!(NEXT),
        }
        assert!(renewal(&f.d, wrong).is_err(), "{i}");
    }
    assert_eq!(status(&f.d), before);
    let partial = joint(false);
    assert!(inspect(&partial.d, partial.ask(12)).is_err());
    assert!(inspect(&partial.d, request(&partial.d, 12)).is_err());
}

#[test]
fn r811_changed_group_member_or_mismatched_audit_rolls_back_the_entire_approval() {
    for update in [
        "UPDATE budget_reservations SET reserved_nano='15' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",
        "DELETE FROM audit_log WHERE policy='budget.direct.limit.v1' AND rowid=(SELECT MAX(rowid) FROM audit_log WHERE policy='budget.direct.limit.v1')",
        "CREATE TRIGGER reject_group BEFORE INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1' BEGIN SELECT RAISE(ABORT,'blocked'); END;",
    ] {
        let f = joint(true);
        let action = f.approve(40);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(update)
            .unwrap();
        let before = status(&f.d);
        assert!(renewal(&f.d, action.clone()).is_err());
        assert!(renewal(&f.d, action).is_err());
        assert_eq!(before, status(&f.d));
        assert_eq!(before["restrictedFunding"]["review"], PREVIOUS);
    }
}

#[test]
fn r811_each_earlier_charge_is_matched_before_new_capacity_or_a_later_dispatch() {
    let mut f = joint(true);
    f.advance();
    let action = f.approve(454);
    let d = &f.d;
    for row in action["consents"].as_array().unwrap() {
        let first = row["accountAlias"] == f.payers[0].alias();
        assert_eq!(row["type"], "carry");
        assert_eq!(row["earlierNano"], if first { "10" } else { "13" });
        assert_eq!(row["remainingNano"], if first { "230" } else { "224" });
        assert_eq!(row["earlierPeriods"], 1);
        assert_eq!(row["earlierTurns"], 1);
    }
    let receipt = renewal(d, action).unwrap();
    assert_eq!(receipt["previousFunding"], NEXT);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "46");
    let mut s = d.owner.store_guard().unwrap();
    let p = &f.payers[1];
    let cap = p.scope(&d.run);
    assert_eq!(s.conn.execute("UPDATE budget_reservations SET reserved_nano='16' WHERE scope_key=?1 AND turn_id='turn-1'",[&cap]).unwrap(),1);
    assert!(
        reserve(
            &mut s,
            &d.scope,
            &cap,
            "changed",
            p.identity.clone(),
            &"a".repeat(64),
            30
        )
        .is_err()
    );
    assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
}
