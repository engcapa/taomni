//! Snapshot only the QA session's own WebView2, even behind another app.
//! The COM stream and callback stay on the WebView's UI thread. Only the
//! completed bytes cross to the request handler. There is no desktop fallback.
use std::time::Duration;
use tauri::{Runtime, WebviewWindow};
use tokio::sync::oneshot;
use webview2_com::{
    CapturePreviewCompletedHandler,
    Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
};
use windows::Win32::{
    System::Com::{IStream, STREAM_SEEK_END, STREAM_SEEK_SET},
    UI::Shell::SHCreateMemStream,
};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn read_png(stream: &IStream) -> Result<Vec<u8>, String> {
    let mut len = 0u64;
    // SAFETY: the newly created, in-memory stream is owned by this callback.
    // WebView2 has finished writing it. All output pointers remain live for
    // the duration of their synchronous COM calls.
    unsafe {
        stream
            .Seek(0, STREAM_SEEK_END, Some(&mut len))
            .map_err(|_| "WebView2 snapshot size unavailable")?;
        if !(PNG.len() as u64..=MAX_BYTES).contains(&len) {
            return Err("WebView2 snapshot size out of range".into());
        }
        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|_| "Cannot rewind WebView2 snapshot")?;
        let mut bytes = vec![0u8; len as usize];
        let mut count = 0u32;
        stream
            .Read(bytes.as_mut_ptr().cast(), len as u32, Some(&mut count))
            .ok()
            .map_err(|_| "Cannot read WebView2 snapshot")?;
        if u64::from(count) != len || !bytes.starts_with(PNG) {
            return Err("Invalid WebView2 PNG snapshot".into());
        }
        Ok(bytes)
    }
}

pub(super) async fn snapshot<R: Runtime>(window: &WebviewWindow<R>) -> Result<Vec<u8>, String> {
    let (sender, receiver) = oneshot::channel();
    window
        .with_webview(move |view| {
            // SAFETY: with_webview runs on the owning UI thread. The completion
            // handler holds an IStream reference until CapturePreview completes.
            let Some(stream) = (unsafe { SHCreateMemStream(None) }) else {
                let _ = sender.send(Err("Cannot allocate WebView2 snapshot stream".into()));
                return;
            };
            let Ok(core) = (unsafe { view.controller().CoreWebView2() }) else {
                let _ = sender.send(Err("QA WebView2 is unavailable".into()));
                return;
            };
            let captured = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |status| {
                let result = status
                    .map_err(|_| "WebView2 capture failed".to_string())
                    .and_then(|()| read_png(&captured));
                let _ = sender.send(result);
                Ok(())
            }));
            // An immediate failure drops the handler and closes the channel.
            if let Err(error) = unsafe {
                core.CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
            } {
                log::warn!("Cannot start the QA WebView2 snapshot: {error}");
            }
        })
        .map_err(|_| "Cannot schedule QA WebView2 snapshot")?;
    tokio::time::timeout(Duration::from_secs(12), receiver)
        .await
        .map_err(|_| "QA WebView2 snapshot timed out")?
        .map_err(|_| "QA WebView2 snapshot callback was dropped".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    #[test]
    fn private_stream_preserves_a_png_and_rejects_empty_or_non_image_bytes() {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[10, 40, 90], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        for data in [&[][..], b"no image here", &png] {
            // SAFETY: the in-memory stream copies the live source bytes.
            let stream = unsafe { SHCreateMemStream(Some(data)) }.unwrap();
            if data == png {
                assert_eq!(read_png(&stream).unwrap(), png);
                assert_eq!(read_png(&stream).unwrap(), png);
            } else {
                assert!(read_png(&stream).is_err());
            }
        }
    }
}
