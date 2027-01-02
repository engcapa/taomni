//! Actual paired reservation, signed statement, reconciliation and report for this fixture.
use super::*;
impl Payer {
    pub(super) fn settle_payment(&self, d: &Data, cost: usize, period: usize, number: usize) {
        d.install(&self.settle_rows_at(d, cost, period, number, 100 * period as i64 + 4));
    }

    // The caller may publish the signed subscription report separately.
    // An advanced fixture clock must not submit a future-dated report to
    // today's desktop, even though its signed invoice is reconciled at at+7.
    pub(super) fn settle_rows_at(
        &self,
        d: &Data,
        cost: usize,
        period: usize,
        number: usize,
        at: i64,
    ) -> Value {
        assert!(
            (1..=13).contains(&period),
            "unexpected signed billing period"
        );
        let turn = format!("turn-{period}");
        let turn = turn.as_str();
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
        report
    }
}
