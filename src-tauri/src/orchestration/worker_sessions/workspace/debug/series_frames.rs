//! Only synthetic protocol transcripts. Hosted tests exercise the actual adapter.
use super::super::{Request, series::following, session::trace_steps};
use super::*;
use crate::orchestration::worker_sessions::Failure;
use std::cell::Cell;

const SOURCE: &[u8] = b"int main(void) {\nint count = 41;\ncount += 1;\ncount -= 44;\ncount *= -7;\ncount %= 5;\nreturn 0;\n}\n";

fn transcript(steps: u32) -> Vec<Value> {
    let mut rows = frames();
    rows.truncate(19);
    for n in 2..=steps {
        let line = n + 3;
        let start = 5 * (n + 1);
        let num = match n {
            2 => "-2",
            3 => "14",
            4 => "4",
            _ => unreachable!(),
        };
        let mut set = rows[13..19].to_vec();
        for (i, row) in set.iter_mut().enumerate() {
            if row["type"] == "response" {
                row["request_seq"] = json!(start + i.saturating_sub(1) as u32);
            }
        }
        set[2]["body"]["stackFrames"][0]["id"] = json!(line);
        set[2]["body"]["stackFrames"][0]["line"] = json!(line);
        set[3]["body"]["scopes"][0]["variablesReference"] = json!(line + 10);
        set[4]["body"]["variables"][0]["value"] = json!(num);
        set[5]["body"]["result"] = json!(num);
        if n % 2 == 0 {
            set.swap(0, 1);
        }
        rows.extend(set);
    }
    rows.push(event("terminated", Value::Null));
    rows.push(reply(10 + steps * 5, "disconnect", Value::Null));
    rows
}

#[test]
fn r996_every_requested_assignment_targets_the_same_initialized_local_and_next_line() {
    assert_eq!(Sample::parse(SOURCE, 3, "count").unwrap(), sample());
    for n in 2..=4 {
        let rest = following(SOURCE, &sample(), n).unwrap();
        assert_eq!(rest.len(), n as usize - 1);
        assert_eq!(rest.last().unwrap().next, n + 3);
    }
    for n in [0, 1, 5, 6, u32::MAX] {
        assert!(following(SOURCE, &sample(), n).is_err());
    }
    let mixed=b"int main(void) {\nint count = 41;\nint other = 0;\ncount += 1;\nother -= 1;\ncount *= 3;\nreturn 0;\n}\n";
    let goal = Sample::parse(mixed, 4, "count").unwrap();
    assert!(following(mixed, &goal, 2).is_err());
    let end = Sample::parse(SOURCE, 6, "count").unwrap();
    assert!(following(SOURCE, &end, 2).is_err());
    let mut altered = sample();
    altered.after = 43;
    assert!(following(SOURCE, &altered, 2).is_err());
}

#[test]
fn r996_legacy_and_series_arguments_are_disjoint_and_cannot_add_adapter_controls() {
    let parse =
        |cmd: Value| serde_json::from_value::<Request>(json!({"subscriptionId":"s","command":cmd}));
    let simple =
        json!({"type":"inspect","relativePath":"sum.public.c","line":3,"variable":"count"});
    let mut series = simple.clone();
    series["type"] = json!("inspectSteps");
    series["stepCount"] = json!(4);
    let approval = json!({"review":"r","line":3,"variable":"count","targetDigest":"d","sha256":"s",
        "publicSource":true,"compileAndRun":true,"breakAndStep":true,"inspectLocals":true,"evaluateVariable":true,"releaseValues":true});
    let batch = json!({"dispatchId":"d","runId":"r","agentId":"a","stopLines":[3,4,5],"stepCount":2,"releaseAllSteps":true});
    let mut original = approval.clone();
    original["type"] = json!("start");
    let extended = json!({"type":"startSteps","approval":approval,"batch":batch});
    for cmd in [simple, series.clone(), original.clone(), extended.clone()] {
        assert!(parse(cmd.clone()).is_ok(), "{cmd}");
        for name in [
            "expression",
            "stepIn",
            "registers",
            "frame",
            "arguments",
            "source",
            "steps",
        ] {
            let mut changed = cmd.clone();
            changed[name] = json!(true);
            assert!(parse(changed).is_err());
        }
    }
    series["type"] = json!("inspect");
    assert!(parse(series).is_err());
    original["batch"] = batch;
    assert!(parse(original).is_err());
    for key in ["approval", "batch"] {
        let mut changed = extended.clone();
        changed[key]["frame"] = json!(0);
        assert!(parse(changed).is_err());
    }
}

#[tokio::test]
async fn r996_one_breakpoint_and_two_to_four_next_commands_require_every_inspection_and_disconnect()
{
    for n in 2..=4 {
        let mut output = Vec::new();
        let rest = following(SOURCE, &sample(), n).unwrap();
        let result = trace_steps(
            encode(transcript(n)).as_slice(),
            &mut output,
            &sample(),
            &rest,
            || Ok(()),
        )
        .await
        .unwrap();
        assert_eq!(result, vec![41, 42, -2, 14, 4][..=n as usize]);
        let wire = String::from_utf8(output).unwrap();
        assert_eq!(wire.matches("Content-Length:").count(), 10 + 5 * n as usize);
        assert_eq!(wire.matches("\"command\":\"next\"").count(), n as usize);
        assert_eq!(wire.matches("\"command\":\"setBreakpoints\"").count(), 1);
        assert_eq!(
            wire.matches("\"context\":\"hover\"").count(),
            1 + n as usize
        );
        assert_eq!(
            wire.matches("\"expression\":\"count\"").count(),
            1 + n as usize
        );
        assert!(wire.contains("\"variablesReference\":15"));
        assert!(wire.contains("\"frameId\":5"));
        assert!(!wire.contains("stepIn"));
    }
}

#[tokio::test]
async fn r996_changed_thread_position_scope_or_value_at_a_later_stop_withholds_the_whole_series() {
    let rest = following(SOURCE, &sample(), 4).unwrap();
    for (i, pointer, bad) in [
        (19, "/body/threadId", json!(2)),
        (19, "/body/reason", json!("exception")),
        (20, "/request_seq", json!(10)),
        (21, "/body/stackFrames/0/line", json!(4)),
        (22, "/body/scopes/0/variablesReference", json!(0)),
        (23, "/body/variables/0/type", json!("long")),
        (24, "/body/result", json!("-02")),
        (25, "/success", json!(false)),
        (26, "/body/allThreadsStopped", json!(false)),
        (27, "/body/stackFrames/0/source/path", json!("other.c")),
        (29, "/body/variables/0/name", json!("other")),
        (30, "/body/result", json!("-7")),
        (31, "/body/reason", json!("breakpoint")),
        (33, "/body/stackFrames/0/name", json!("other")),
        (34, "/body/scopes/0/namedVariables", json!(2)),
        (35, "/body/variables/0/value", json!("5")),
        (36, "/body/result", json!("2")),
        (38, "/success", json!(false)),
    ] {
        let mut rows = transcript(4);
        *rows[i].pointer_mut(pointer).unwrap() = bad;
        assert!(
            trace_steps(
                encode(rows).as_slice(),
                Vec::new(),
                &sample(),
                &rest,
                || Ok(())
            )
            .await
            .is_err(),
            "{i} {pointer}"
        );
    }
    let mut rows = transcript(4);
    rows[35]["body"]["variables"][0]["value"] = json!("5");
    rows[36]["body"]["result"] = json!("5");
    assert!(
        trace_steps(
            encode(rows).as_slice(),
            Vec::new(),
            &sample(),
            &rest,
            || Ok(())
        )
        .await
        .is_err()
    );
    for n in 1..4 {
        assert!(
            trace_steps(
                encode(transcript(n)).as_slice(),
                Vec::new(),
                &sample(),
                &rest,
                || Ok(())
            )
            .await
            .is_err()
        );
    }
    let mut extra = transcript(4);
    extra[19]["body"]["hitBreakpointIds"] = json!([5]);
    assert!(
        trace_steps(
            encode(extra).as_slice(),
            Vec::new(),
            &sample(),
            &rest,
            || Ok(())
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn r996_revocation_at_any_later_frame_or_inexact_sequence_cannot_release_a_prefix() {
    let rest = following(SOURCE, &sample(), 4).unwrap();
    let wire = encode(transcript(4));
    let calls = Cell::new(0);
    trace_steps(wire.as_slice(), Vec::new(), &sample(), &rest, || {
        calls.set(calls.get() + 1);
        Ok(())
    })
    .await
    .unwrap();
    assert!(calls.get() >= 2 * 39 + 3 * 30 + 1);
    for cutoff in 0..calls.get() {
        let current = Cell::new(0);
        let answer = trace_steps(wire.as_slice(), Vec::new(), &sample(), &rest, || {
            if current.get() == cutoff {
                return Err(Failure::Revoked);
            }
            current.set(current.get() + 1);
            Ok(())
        })
        .await;
        assert!(matches!(answer, Err(Failure::Revoked)), "{cutoff}");
    }
    for mode in ["wrong", "extra", "gap", "other", "value"] {
        let mut chain = rest.clone();
        match mode {
            "wrong" => chain[1].line = 3,
            "extra" => chain.push(sample()),
            "gap" => chain[1].next = 7,
            "other" => chain[1].name = "other".into(),
            _ => chain[1].prior = 0,
        }
        let mut output = Vec::new();
        assert!(
            trace_steps(wire.as_slice(), &mut output, &sample(), &chain, || Ok(()))
                .await
                .is_err()
        );
        assert!(output.is_empty());
    }
}
