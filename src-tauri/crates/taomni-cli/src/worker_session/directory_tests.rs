use super::*;
use crate::worker_session::{expected, supports as routed, valid as checked};

const ID: &str = "cb77b4ae-7083-498f-b082-4ecf1ae7566a";
const FIRST: &str = "999a0430-1096-4cdb-8a19-02bc808fbcdd";
const SECOND: &str = "a31931ec-5ac8-46af-94c5-2b1062179c97";
const NEXT: &str = "faa4af7c-9550-4aaa-a11b-f10e3eb7cc8a";

fn command(name: &str, flags: &str) -> Option<Value> {
    let args = format!("orchestration {name} {flags}")
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let (kind, request) = crate::parse_subcommand(name, &args).ok()?;
    assert_eq!(kind, "domain.execute");
    assert_eq!(expected(&request).as_ref(), Some(&request));
    Some(request)
}
fn flags() -> String {
    format!("--operation-id {ID} --json --lease-stdin")
}
fn list() -> Value {
    command(LIST, &flags()).unwrap()
}
fn get() -> Value {
    command(GET, &format!("{} --entry {SECOND} --purpose api", flags())).unwrap()
}
fn ok(body: Value) -> Value {
    json!({"ok":true,"requestId":"one","seq":"42","result":body})
}
fn page() -> Value {
    ok(
        json!({"action":ACTION,"view":VIEW,"operationId":ID,"after":null,"nextCursor":NEXT,
        "items":[{"purpose":"frontend","entry":FIRST},{"purpose":"api","entry":SECOND}]}),
    )
}
fn claim() -> Value {
    ok(
        json!({"action":ACTION,"view":VIEW,"operationId":ID,"purpose":"api","entry":SECOND,
        "profile":{"name":"Dev · Example QA","protocol":"Browser","developmentOnly":true,"hasCredentials":false}}),
    )
}

#[test]
fn r1046_directory_cli_uses_distinct_views_and_rejects_retries_raw_ids_and_mixed_selectors() {
    assert!(routed(LIST) && routed(GET));
    assert_eq!(
        list(),
        json!({"action":"session.list","operationId":ID,"view":VIEW})
    );
    assert_eq!(
        get(),
        json!({"action":"session.get","operationId":ID,"view":VIEW,"purpose":"api","entry":SECOND})
    );
    let full = format!("{} --entry {SECOND} --purpose api", flags());
    for (name, base) in [(LIST, flags()), (GET, full.clone())] {
        for extra in [
            "--lease-stdin",
            "--json",
            "--name word",
            "--session-id secret",
            "--fields password",
            "--role worker",
            "--retry-request dead",
            "--limit 50",
            "--host example",
            "--all",
            "--page 1",
            "--request-id=stale",
            "--request-id --json",
        ] {
            assert!(
                command(name, &format!("{base} {extra}")).is_none(),
                "{extra}"
            );
        }
        for flag in ["--lease-stdin", "--json"] {
            assert!(command(name, &base.replace(flag, "")).is_none());
        }
        for malformed in [
            ID.to_uppercase(),
            ID.replace("-49", "-19"),
            ID.replace("-b0", "-f0"),
            "xyz".into(),
        ] {
            assert!(command(name, &base.replace(ID, &malformed)).is_none());
        }
    }
    for purpose in ["FRONTEND", "other", "http://127.0.0.1", "123", "ssh"] {
        assert!(command(GET, &full.replace("api", purpose)).is_none());
    }
    for purpose in [
        "frontend",
        "api",
        "docs",
        "admin",
        "preview",
        "testing",
        "monitoring",
        "sandbox",
    ] {
        assert!(command(GET, &full.replace("api", purpose)).is_some());
    }
    assert!(command(GET, &full.replace(SECOND, ID)).is_none());
    assert!(command(GET, &flags()).is_none());
    assert!(command(GET, &format!("{full} --after {NEXT}")).is_none());
    assert!(command(LIST, &full).is_none());
    assert!(command(LIST, &format!("{} --after {ID}", flags())).is_none());
    assert!(command(LIST, &format!("{} --after {NEXT} --after {NEXT}", flags())).is_none());
    assert!(command("session-get", &full).is_none());
}

#[test]
fn r1046_directory_cli_pages_only_return_unique_opaque_entries_and_fixed_categories() {
    assert!(checked(&list(), &page(), "one"));
    let after = command(LIST, &format!("{} --after {NEXT}", flags())).unwrap();
    let mut last = page();
    last["result"]["after"] = json!(NEXT);
    last["result"]["nextCursor"] = Value::Null;
    last["result"]["items"].as_array_mut().unwrap().pop();
    assert!(checked(&after, &last, "one"));
    assert!(!checked(&list(), &last, "one"));
    assert!(!checked(&after, &page(), "one"));
    assert!(!checked(&get(), &page(), "one"));
    for error in 0..19 {
        let mut reply = page();
        let r = &mut reply["result"];
        match error {
            0 => r["items"][0]["entry"] = json!(SECOND),
            1 => r["items"][1]["purpose"] = json!("frontend"),
            2 => r["items"][1]["purpose"] = json!("private"),
            3 => r["items"][0]["name"] = json!("Dev · secret-title"),
            4 => r["items"][1]["profileOperationId"] = json!(FIRST),
            5 => r["nextCursor"] = json!(FIRST),
            6 => r["nextCursor"] = json!(ID),
            7 => r["after"] = json!(NEXT),
            8 => r["items"] = json!([]),
            9 => {
                r["items"].as_array_mut().unwrap().pop();
            }
            10 => r["items"]
                .as_array_mut()
                .unwrap()
                .push(json!({"purpose":"admin","entry":ID})),
            11 => r["profile"] = claim()["result"]["profile"].clone(),
            12 => {
                r.as_object_mut().unwrap().remove("after");
                r["url"] = json!("secret");
            }
            13 => {
                r.as_object_mut().unwrap().remove("nextCursor");
                r["id"] = json!(ID);
            }
            14 => r["operationId"] = json!(NEXT),
            15 => r["action"] = json!(public_names::ACTION),
            16 => r["view"] = json!("publicDevelopmentNames"),
            17 => r["items"][1]["entry"] = json!("raw"),
            _ => r["items"][1]["entry"] = json!(ID),
        }
        assert!(!checked(&list(), &reply, "one"), "{error}");
    }
}

#[test]
fn r1046_directory_cli_exact_entry_and_category_must_bind_the_only_selected_name() {
    assert!(checked(&get(), &claim(), "one"));
    assert!(!checked(&get(), &claim(), "another"));
    for expected in [
        list(),
        json!({"action":"session.list"}),
        json!({"action":"session.get","operationId":ID}),
        json!({"action":"session.get","view":"publicDevelopmentNames","operationId":ID}),
        json!({"action":"session.get","view":"publicDevelopment","operationId":ID}),
    ] {
        assert!(!checked(&expected, &claim(), "one"));
    }
    let status = ok(json!({"action":ACTION,"operationId":ID,"state":"ready","expiresAtMs":1}));
    assert!(checked(
        &json!({"action":"session.get","operationId":ID}),
        &status,
        "one"
    ));
    assert!(!checked(&get(), &status, "one"));
    for error in 0..13 {
        let mut reply = claim();
        let r = &mut reply["result"];
        match error {
            0 => r["profile"]["name"] = json!("Dev · ghp_key"),
            1 => r["profile"]["hasCredentials"] = json!(true),
            2 => r["profile"]["address"] = json!("http://127.0.0.1:5173/"),
            3 => r["profile"]["protocol"] = json!("SSH"),
            4 => r["profile"]["developmentOnly"] = json!(false),
            5 => r["profile"]["name"] = json!("Dev · x\nsecret"),
            6 => r["entry"] = json!(FIRST),
            7 => r["purpose"] = json!("frontend"),
            8 => r["items"] = page()["result"]["items"].clone(),
            9 => r["view"] = json!("publicDevelopment"),
            10 => r["action"] = json!(public_name::ACTION),
            11 => r["operationId"] = json!(NEXT),
            _ => r["profile"]["name"] = json!("Dev · ".to_owned() + &"名".repeat(33)),
        }
        assert!(!checked(&get(), &reply, "one"), "{error}");
    }
}

#[test]
fn r1046_directory_cli_diagnostics_never_echo_claims_ids_or_error_details() {
    let mut failure_response = claim();
    failure_response["ok"] = json!(false);
    failure_response["error"] = json!({"code":"SCOPE_DENIED","message":"secret","entry":FIRST});
    for (request, exit) in [("one", 3), ("old", 6)] {
        let (code, reply) = failure(&failure_response, request);
        assert_eq!(code, exit);
        assert_eq!(reply["requestId"], request);
        let encoded = reply.to_string();
        for forbidden in [FIRST, SECOND, ID, "secret", "Example", "entry", "profile"] {
            assert!(!encoded.contains(forbidden));
        }
    }
}
#[test]
fn r1046_directory_cli_embeds_worker_help_alongside_existing_profile_and_word_actions() {
    let doc = crate::ORCHESTRATION_SKILL_DOC.replace("\r\n", "\n");
    for command in [
        LIST,
        GET,
        "session-list",
        "session-get",
        "session-public-name",
        "session-public-names",
        "word-table-cells",
    ] {
        assert_eq!(
            doc.matches(&format!("taomni-cli orchestration {command} "))
                .count(),
            1
        );
    }
    assert!(
        doc.contains("session.read_public_directory")
            && doc.contains("--entry <entry> --purpose <purpose>")
    );
}
