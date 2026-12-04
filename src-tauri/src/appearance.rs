use std::collections::BTreeMap;

use font_kit::source::SystemSource;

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

/// Resolve a family through the OS font collection. The renderer supplies a
/// family name, never a filesystem path. Collections retain all their faces.
#[tauri::command]
pub async fn read_system_font(family: String) -> Result<tauri::ipc::Response, String> {
    if family.is_empty()
        || family.len() > 256
        || family
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err("Invalid font family".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        use font_kit::{family_name::FamilyName, properties::Properties};
        let source = SystemSource::new();
        let Ok(handle) = source.select_best_match(&[FamilyName::Title(family)], &Properties::new())
        else {
            return Ok(tauri::ipc::Response::new(Vec::new()));
        };
        let font = handle.load().map_err(|error| error.to_string())?;
        let data = font
            .copy_font_data()
            .ok_or("The system font has no readable data")?;
        if data.len() > 96 * 1024 * 1024 {
            return Err("The system font exceeds 96 MiB".into());
        }
        Ok(tauri::ipc::Response::new(data.as_ref().clone()))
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
