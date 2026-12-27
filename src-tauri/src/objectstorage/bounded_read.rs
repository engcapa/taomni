pub(super) async fn read_response(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, String> {
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|len| len > limit as u64)
    {
        return Err("Object preview unavailable or too large".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Object preview read failed")?
    {
        append(&mut bytes, &chunk, limit)?;
    }
    Ok(bytes)
}

fn append(bytes: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), String> {
    if bytes.len().saturating_add(chunk.len()) > limit {
        return Err("Object preview too large".into());
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

#[test]
fn bounded_preview_never_keeps_bytes_beyond_limit() {
    let mut bytes = vec![];
    append(&mut bytes, b"ab", 4).unwrap();
    append(&mut bytes, b"cd", 4).unwrap();
    assert!(append(&mut bytes, b"e", 4).is_err());
    assert_eq!(bytes, b"abcd");
}
