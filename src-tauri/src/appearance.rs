use std::collections::BTreeMap;

use font_kit::source::SystemSource;

mod document_face;

use document_face::DocumentFontStyle;

#[tauri::command]
pub async fn list_system_fonts() -> Result<Vec<String>, String> {
    let families = tokio::task::spawn_blocking(|| {
        SystemSource::new()
            .all_families()
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let mut unique = BTreeMap::new();
    for family in families {
        let family = family.trim().to_string();
        if family.is_empty() {
            continue;
        }
        unique.entry(family.to_lowercase()).or_insert(family);
    }

    Ok(unique.into_values().collect())
}

/// Resolve a family and style through the OS font collection and return the
/// selected face. Callers that omit the style receive the regular match.
#[tauri::command]
pub async fn read_system_font(
    family: String,
    style: Option<DocumentFontStyle>,
) -> Result<tauri::ipc::Response, String> {
    if family.is_empty()
        || family.len() > 256
        || family
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err("Invalid font family".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        document_face::read(&family, style.unwrap_or_default()).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::list_system_fonts;

    #[tokio::test]
    async fn lists_installed_font_families() {
        let fonts = list_system_fonts()
            .await
            .expect("system font enumeration should succeed");

        assert!(
            !fonts.is_empty(),
            "expected at least one installed font family"
        );
        assert!(
            fonts.iter().all(|font| !font.trim().is_empty()),
            "font family names should not be blank",
        );

        let mut sorted = fonts.clone();
        sorted.sort_by_key(|font| font.to_lowercase());
        sorted.dedup_by_key(|font| font.to_lowercase());
        assert_eq!(
            fonts, sorted,
            "font family names should be sorted and deduplicated"
        );
    }
}
