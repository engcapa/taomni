//! Disposable Mail migration fixture. No user cache or network is used.
#[cfg(unix)]
use super::*;

pub(in crate::orchestration::personal_mail) fn seed(db: &rusqlite::Connection) {
    use taomni_mail_storage::cache::{upsert_folder, upsert_message};
    let folder = taomni_mail_api::message::MailFolder {
        account_id: "default".into(),
        name: "Evidence".into(),
        display_name: "Evidence".into(),
        uid_validity: Some(57),
        updated_at: 10,
        ..Default::default()
    };
    upsert_folder(db, &folder).unwrap();
    for n in [1u32, 2] {
        let mut mime = format!(
            "From: Local <private@example.org>\r\n\
             To: Inbox <receiver@example.org>\r\n\
             Date: Sat, 01 Jan 2022 00:00:0{n} +0000\r\n\
             Subject: Private notes {n}\r\n\
             Message-ID: <fixture-{n}@example.org>\r\n\
             MIME-Version: 1.0\r\n\
             Content-Type: multipart/mixed; boundary=\"parts\"\r\n\r\n\
             --parts\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
             Never disclose this preview\r\n\
             --parts\r\nContent-Type: text/plain; name=\"reports.txt\"\r\n\
             Content-Disposition: attachment; filename=\"reports.txt\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\nSGVsbG8=\r\n"
        );
        if n == 2 {
            mime.push_str(
                "--parts\r\nContent-Type: image/png; name=\"picture.png\"\r\n\
                 Content-Disposition: attachment; filename=\"picture.png\"\r\n\
                 Content-Transfer-Encoding: base64\r\n\r\n\
                 iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=\r\n"
            );
        }
        mime.push_str("--parts--\r\n");
        let parsed = taomni_mail_storage::parse_body_message(
            "default",
            "Evidence",
            10 + n,
            Some(mime.len() as u32),
            mime.as_bytes(),
            mime.len(),
        );
        assert_eq!(parsed.header.attachment_count, n as usize);
        upsert_message(db, &parsed).unwrap();
    }
}

#[cfg(unix)]
pub(super) async fn exercise(owner: Arc<OrchestrationService>) {
    let context = Uuid::new_v4().to_string();
    let call = |command| {
        execute(
            owner.clone(),
            "main",
            Request {
                generation: "mail-fixture".into(),
                context: context.clone(),
                command,
            },
        )
    };
    let nested = |kind: &str, request: Value| {
        serde_json::from_value::<Command>(json!({"type":kind,"request":request})).unwrap()
    };
    let attachment = |request| nested("attachmentInfo", request);
    let accounts = call(Command::Accounts {}).await.unwrap();
    let account = &accounts["accounts"][0]["accountRef"];
    let review = call(attachment(
        json!({"type":"review","accountRef":account,"folder":"Evidence"}),
    ))
    .await
    .unwrap();
    assert_eq!(review["scope"], "attachmentHeaders");
    assert_eq!(review["version"], accounts["version"]);
    let page = call(attachment(
        json!({"type":"list","review":review["review"],"confirmed":true}),
    ))
    .await
    .unwrap();
    let choices = &page["page"]["items"];
    assert_eq!(choices.as_array().unwrap().len(), 2);
    assert_eq!(choices[0]["attachmentCount"], 2);
    assert_eq!(choices[1]["attachmentCount"], 1);
    assert_eq!(call(Command::Check {}).await.unwrap()["current"], true);
    let id = Uuid::new_v4().to_string();
    let inspect = || {
        attachment(json!({"type":"inspect","decision":{
            "accountRef":account,"sourceReview":review["review"],"folder":"Evidence",
            "requestId":id,"choices":choices,"confirmed":true,
        }}))
    };
    let result = call(inspect()).await.unwrap();
    assert_eq!(result["requestId"], id);
    assert_eq!(result["items"][0]["choice"], choices[0]);
    assert_eq!(result["items"][1]["choice"], choices[1]);
    assert_eq!(
        result["items"][0]["parts"][0],
        json!({"position":1,"kind":"text","bytes":5})
    );
    assert_eq!(
        result["items"][0]["parts"][1],
        json!({"position":2,"kind":"png","bytes":68})
    );
    assert_eq!(
        result["items"][1]["parts"][0],
        json!({"position":1,"kind":"text","bytes":5})
    );
    for view in [&review, &page, &result] {
        let encoded = view.to_string();
        for hidden in [
            "example.org",
            "reports.txt",
            "picture.png",
            "Private notes",
            "Never disclose",
            "Hello",
            "SGVsbG8",
            "uid",
            "image/png",
            "text/plain",
        ] {
            assert!(!encoded.contains(hidden));
        }
    }
    assert_eq!(call(Command::Check {}).await.unwrap()["current"], true);
    assert!(call(inspect()).await.is_err());

    // The unchanged text route still cannot offer either attachment-bearing
    // message as a body candidate.
    let accounts = call(Command::Accounts {}).await.unwrap();
    let intent = call(nested(
        "textSearch",
        json!({"type":"review",
        "accountRef":accounts["accounts"][0]["accountRef"],"folder":"Evidence"}),
    ))
    .await
    .unwrap();
    let list = call(nested(
        "textSearch",
        json!({"type":"list","review":intent["review"],"confirmed":true}),
    ))
    .await
    .unwrap();
    assert_eq!(list["page"]["items"], json!([]));
    assert_eq!(call(Command::Clear {}).await.unwrap()["cleared"], true);
}
