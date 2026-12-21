use super::*;

/// Step the real WebView scroll position only after the capture worker has
/// accepted the preceding frame. No image data is sent to the worker.
pub(super) async fn run(app: &AppHandle) -> anyhow::Result<String> {
    let (fixture, display, region) = open_fixture(app, "horizontal").await?;
    let source = read_source(&fixture).await?;
    let overlay = begin_scroll_ui(app, &display, region, false, false)
        .await
        .map_err(anyhow::Error::msg)?;
    run_js(&overlay, r#"
        const q = id => document.querySelector('[data-testid="screenshot-scroll-' + id + '"]');
        if (!q('axis-vertical').checked) throw new Error("expected vertical default");
        q('mode-auto').click();
        q('axis-horizontal').click();
        await new Promise(r => setTimeout(r, 100));
        if (!q('mode-auto').disabled || !q('mode-manual').checked) throw new Error("automatic input available");
        q('start').click();
        return true;
    "#, Duration::from_secs(10)).await?;
    let bar = wait_window(
        app,
        super::super::surfaces::SCROLL_LABEL,
        Duration::from_secs(10),
    )
    .await?;
    wait_for_frames(1).await?;
    // Keep the complete scroll loop in one WebView2 evaluation. On Windows,
    // repeated native eval callbacks can briefly return no document while the
    // fixture is being repainted behind the capture surface. The page can
    // await its own capture status without losing the loaded document.
    let positions_value = run_js(
        &fixture,
        r#"
        const el = document.querySelector('[data-testid="screenshot-qa-fixture-ready"]');
        const invoke = window.__TAURI_INTERNALS__?.invoke;
        if (!el || !invoke) throw new Error('horizontal fixture bridge unavailable');
        const positions = [el.scrollLeft];
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        const waitForFrame = async expected => {
          for (let i = 0; i < 190; i++) {
            const status = await invoke('screenshot_scroll_status');
            if (status?.mode !== "manual" || status.axis !== "horizontal" || status.frames > expected) {
              throw new Error("unexpected capture status: " + JSON.stringify(status));
            }
            if (status.frames === expected) return;
            await sleep(80);
          }
          throw new Error(`capture did not accept horizontal frame ${expected}`);
        };
        const end = el.scrollWidth - el.clientWidth;
        for (let expected = 2; el.scrollLeft < end; expected++) {
          el.scrollLeft = Math.min(end, el.scrollLeft + 128);
          if (el.scrollLeft <= positions.at(-1)) throw new Error('fixture did not advance');
          await waitForFrame(expected);
          positions.push(el.scrollLeft);
        }
        return positions;
    "#,
        Duration::from_secs(90),
    )
    .await?;
    let positions: Vec<u64> = positions_value
        .as_array()
        .context("horizontal positions")?
        .iter()
        .map(|value| value.as_u64().context("horizontal offset"))
        .collect::<anyhow::Result<_>>()?;
    run_js(&bar, r#"
        if (document.querySelector('[data-testid="screenshot-scroll-switch-mode"]')) throw new Error("unexpected Auto switch");
        if (!document.querySelector('[data-testid="screenshot-scroll-stop"]:enabled')) throw new Error("missing stop button");
        return true;
    "#, Duration::from_secs(5)).await?;
    // The Stop action destroys the bar, including any pending reply slot on
    // WebView2. Verify completion on the surviving overlay, as in vertical mode.
    bar.eval(r#"document.querySelector('[data-testid="screenshot-scroll-stop"]').click()"#)?;
    let preview = run_js(
        &overlay,
        r#"
        for (let i = 0; i < 150; i++) {
            const img = document.querySelector('[data-testid="screenshot-scroll-result-image"]');
            if (img?.naturalWidth) return [img.naturalWidth, img.naturalHeight];
            await new Promise(r => setTimeout(r, 100));
        }
        throw new Error("missing wide preview");
    "#,
        Duration::from_secs(20),
    )
    .await?;
    let output = super::super::tool_state()
        .overlay
        .clone()
        .context("missing result")?;
    let image = image::open(&output.path)?.to_rgba8();
    let comparison = compare_scroll_original(&image, &source)?;
    let artifact = keep_image(&image, "scroll-horizontal.png").context("save stitched PNG")?;
    let passed = positions.len() > 2
        && comparison["passed"] == true
        && image.width() > region.2
        && image.height() == region.3
        && preview == json!([image.width(), image.height()]);
    Ok(report(
        passed,
        json!({"positions": positions, "preview": preview,
        "originalComparison": comparison, "artifact": artifact}),
    ))
}

async fn wait_for_frames(count: u32) -> anyhow::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = super::super::tool_state()
            .scroll
            .as_ref()
            .context("capture stopped")?
            .status();
        anyhow::ensure!(
            status["axis"] == "horizontal" && status["mode"] == "manual",
            "wrong mode: {status}"
        );
        if status["frames"] == count {
            return Ok(());
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "waiting for frame {count}: {status}"
        );
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}
