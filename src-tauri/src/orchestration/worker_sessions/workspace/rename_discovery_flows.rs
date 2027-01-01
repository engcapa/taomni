//! Review mode and content binding. No process starts in these tests.
use super::*;

fn request_preview(sub: &str, command: Value) -> Value {
    json!({"type":"headerDiscovery","discovery":{"subscriptionId":sub,"previewOnly":true,"command":command}})
}

pub(super) fn begin_review(sub: &str, n: usize) -> Value {
    let mut request = select(n);
    request.as_object_mut().unwrap().remove("headerNames");
    request["type"] = json!("begin");
    request["limit"] = json!(n);
    request["publicSource"] = json!(true);
    request_preview(sub, request)
}

pub(super) fn read_next(sub: &str, row: &Value) -> Value {
    let index = &row["target"]["discovery"];
    let mut next = index["next"].clone();
    next["type"] = json!("read");
    next["indexDigest"] = index["indexDigest"].clone();
    next["review"] = row["review"].clone();
    next["publicHeader"] = json!(true);
    request_preview(sub, next)
}

pub(super) fn finish_review(sub: &str, row: &Value) -> Value {
    request_preview(
        sub,
        json!({"type":"finish","review":row["review"],
         "indexDigest":row["target"]["discovery"]["indexDigest"],"confirmedIndex":true}),
    )
}

#[tokio::test]
async fn r1732_preview_requires_a_separate_consent_for_each_header_and_the_final_read_only_set() {
    if !available() {
        return;
    }
    for n in [1, 2, 8] {
        let (f, sub) = inputs(n);
        let mut request = begin_review(&sub, n);
        request["discovery"]
            .as_object_mut()
            .unwrap()
            .remove("previewOnly");
        assert!(f.command(request).is_err());
        let mut row = f.command(begin_review(&sub, n)).unwrap();
        assert_eq!(row["target"]["query"]["replacement"], "amount");
        for i in 0..n {
            assert_eq!(row["status"], "dependencies");
            let index = &row["target"]["discovery"];
            assert_eq!(index["reviewed"].as_array().unwrap().len(), i);
            assert_eq!(index["next"]["ordinal"], i + 1);
            assert_eq!(index["next"]["name"], select(n)["headerNames"][i]);
            let next = read_next(&sub, &row);
            let mut ordinary = next.clone();
            ordinary["discovery"]
                .as_object_mut()
                .unwrap()
                .remove("previewOnly");
            assert!(f.command(ordinary).is_err());
            let new = f.command(next.clone()).unwrap();
            assert!(f.command(next).is_err());
            assert_ne!(row["review"], new["review"]);
            assert_ne!(
                index["indexDigest"],
                new["target"]["discovery"]["indexDigest"]
            );
            row = new;
        }
        let finish = finish_review(&sub, &row);
        let final_review = f.command(finish.clone()).unwrap();
        assert!(f.command(finish).is_err());
        assert_eq!(final_review["status"], "review");
        assert!(final_review["target"]["header"].is_null());
        assert!(final_review["target"]["discovery"].is_null());
        assert_eq!(
            final_review["target"]["headerSet"]["members"]
                .as_array()
                .unwrap()
                .len(),
            n
        );
        assert_eq!(final_review["target"]["query"], select(n)["query"]);
        assert_ne!(row["review"], final_review["review"]);
        assert_eq!(history(&f), json!([]));
        f.command(json!({"type":"dismiss","review":final_review["review"]}))
            .unwrap();
        assert!(f.command(preview(&sub, confirm(&final_review))).is_err());
    }
}

#[tokio::test]
async fn r1733_interrupted_or_altered_input_never_produces_a_rename_review() {
    if !available() {
        return;
    }
    for cause in [
        "partial",
        "replaced",
        "colliding",
        "missing-consent",
        "wrong-scope",
    ] {
        let (f, sub) = inputs(2);
        let mut begin = begin_review(&sub, 2);
        if cause == "wrong-scope" {
            begin["discovery"]["command"]["recipe"] = json!(Recipe::CppReferences);
            assert!(f.command(begin).is_err());
            continue;
        }
        let first = f.command(begin).unwrap();
        if cause == "partial" {
            assert!(f.command(finish_review(&sub, &first)).is_err());
            continue;
        }
        if cause == "colliding" {
            fs::write(
                f.tree.join(SECOND),
                "#pragma once\ninline int amount() { return 7; }\n",
            )
            .unwrap();
        }
        let bridge = f.command(read_next(&sub, &first)).unwrap();
        let last = read_next(&sub, &bridge);
        if cause == "colliding" {
            assert!(f.command(last).is_err());
            continue;
        }
        let all = f.command(last).unwrap();
        let mut finish = finish_review(&sub, &all);
        if cause == "replaced" {
            fs::rename(f.tree.join(SECOND), f.tree.join("previous.hpp")).unwrap();
            write(&f.tree.join(SECOND), HEADER);
        } else {
            finish["discovery"]["command"]["confirmedIndex"] = json!(false);
        }
        assert!(f.command(finish).is_err());
        assert_eq!(history(&f), json!([]));
    }
}
