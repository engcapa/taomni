use super::*;

#[test]
fn mpp_is_output_only() {
    let mpp = include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/linked-tasks.mpp");
    assert!(import_to_mspdi(mpp, || Ok(())).is_err());
}

#[test]
fn imports_project_98_exchange_tasks_and_links() {
    let source =
        include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/linked-tasks.mpx");
    let bytes = import_to_mspdi(source, || Ok(())).unwrap();
    let xml = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(xml.matches("<Task>").count(), 17);
    assert_eq!(xml.matches("<PredecessorLink>").count(), 8);
    assert!(xml.contains("<Name>task-links-project98</Name>"));
    let task = xml
        .split("<Task><UID>2</UID>")
        .nth(1)
        .unwrap()
        .split("</Task>")
        .next()
        .unwrap();
    assert!(task.contains("<Start>2014-10-20T00:00:00</Start>"));
    assert!(task.contains("<PredecessorUID>1</PredecessorUID><Type>1</Type>"));
    assert!(import_to_mspdi(b"MPX", || Ok(())).is_err());
}

#[test]
fn reads_localized_exchange_columns_and_lag_from_the_file() {
    let source =
        include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/exchange-de.mpx");
    let bytes = import_to_mspdi(source, || Ok(())).unwrap();
    let xml = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(xml.matches("<Task>").count(), 20);
    assert_eq!(xml.matches("<PredecessorLink>").count(), 6);
    assert!(
        xml.contains("<PredecessorUID>11</PredecessorUID><Type>1</Type><LinkLag>4800</LinkLag>")
    );
    assert!(xml.contains("<Start>2003-01-09T00:00:00</Start>"));
}

#[test]
fn rejects_invalid_and_over_limit_input_and_can_cancel_an_import() {
    assert!(import_to_mspdi(b"Not a project file", || Ok(())).is_err());
    assert!(import_to_mspdi(&vec![0; MAX_BYTES + 1], || Ok(())).is_err());
    assert_eq!(
        import_to_mspdi(b"MPX", || Err("cancelled".into())).unwrap_err(),
        "cancelled"
    );
}
