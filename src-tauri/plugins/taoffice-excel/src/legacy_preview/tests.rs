use super::*;

const XLS: &[u8] =
    include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/legacy-orders.xls");
const ODS: &[u8] =
    include_bytes!("../../../../../qa-ui-auto-tests/fixtures/taoffice/legacy-orders.ods");

fn wait_for(mut probe: impl FnMut() -> Option<Value>) -> Value {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if let Some(result) = probe() {
            return result;
        }
        assert!(Instant::now() < deadline, "preview did not settle");
        thread::sleep(Duration::from_millis(5));
    }
}

fn ready(result: Result<Value, RpcError>) -> Option<Value> {
    let value = result.unwrap();
    (value["pending"] != true).then_some(value)
}

fn view(sequence: u64, row: u32, column: u32) -> Viewport {
    Viewport {
        sequence,
        sheet: "Orders".into(),
        row,
        column,
    }
}

#[test]
fn another_workbook_opens_and_reads_cells_while_a_decoder_is_occupied() {
    let slots = Arc::new(DecodeSlots::default());
    let _busy = slots.acquire(|| Ok(())).unwrap();
    let orders = LegacyPreview::open(XLS.to_vec(), LegacyFormat::Xls, slots.clone()).unwrap();
    let report = LegacyPreview::open(ODS.to_vec(), LegacyFormat::Ods, slots.clone()).unwrap();
    for preview in [&orders, &report] {
        assert_eq!(
            wait_for(|| ready(preview.opened()))["sheets"],
            json!(["Orders", "Stock"])
        );
    }
    let far = wait_for(|| ready(orders.read(view(1, 32, 12))));
    let near = wait_for(|| ready(report.read(view(1, 0, 0))));
    assert_eq!(far["cells"][0]["value"], "Far corner");
    assert!(near["cells"].as_array().unwrap().iter().any(|cell| {
        cell["row"] == 1
            && cell["column"] == 2
            && cell["value"] == "21"
            && cell["formula"] == "[.B2]*3"
    }));
}

#[test]
fn superseded_polls_and_closed_workbooks_leave_the_latest_view_intact() {
    let slots = Arc::new(DecodeSlots::default());
    let workbook = LegacyPreview::open(ODS.to_vec(), LegacyFormat::Ods, slots.clone()).unwrap();
    wait_for(|| ready(workbook.opened()));
    let first = slots.acquire(|| Ok(())).unwrap();
    let second = slots.acquire(|| Ok(())).unwrap();

    assert_eq!(workbook.read(view(1, 0, 0)).unwrap()["pending"], true);
    assert_eq!(workbook.read(view(2, 32, 12)).unwrap()["pending"], true);
    assert_eq!(
        workbook.read(view(1, 0, 0)).unwrap_err().code,
        ErrorCode::RequestCancelled.as_i32()
    );
    assert!(workbook.read(view(2, 0, 0)).is_err());

    let abandoned = LegacyPreview::open(XLS.to_vec(), LegacyFormat::Xls, slots.clone()).unwrap();
    let owner = Arc::downgrade(&abandoned.mailbox);
    assert_eq!(abandoned.opened().unwrap()["pending"], true);
    drop(abandoned);
    wait_for(|| owner.upgrade().is_none().then_some(Value::Null));

    drop(first);
    drop(second);
    let window = wait_for(|| ready(workbook.read(view(2, 32, 12))));
    assert_eq!(window["cells"][0]["value"], "Far corner");
}
