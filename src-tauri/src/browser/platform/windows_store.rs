//! Compare only *reported* WebView2 storage ownership with a trusted path.
//! No filesystem access or cookie enumeration: a conflicting policy/driver
//! directory might belong to a different application and must not be opened.

const BACKSLASH: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;

/// Normalize the drive letter, transport prefix, ordinary separators and a
/// trailing separator only. Do not fold directory name case (NTFS supports
/// case-sensitive directories), perform Unicode normalization, resolve a link,
/// shorten a name, parse an alternate stream or accept a device namespace.
fn absolute_directory(raw: &[u16]) -> Option<Vec<u16>> {
    let starts = |prefix: &[u8]| {
        raw.iter()
            .copied()
            .take(prefix.len())
            .eq(prefix.iter().copied().map(u16::from))
    };
    let verbatim = starts(br"\\?\");
    let mut value = if starts(br"\\?\UNC\") {
        let mut unc = vec![BACKSLASH, BACKSLASH];
        unc.extend_from_slice(&raw[8..]);
        unc
    } else if verbatim {
        let value = &raw[4..];
        if value.get(1) != Some(&u16::from(b':')) {
            return None;
        }
        value.to_vec()
    } else {
        raw.to_vec()
    };
    if verbatim && value.contains(&SLASH) {
        return None;
    }
    for ch in &mut value {
        if *ch == SLASH {
            *ch = BACKSLASH;
        }
    }
    let unc = value.starts_with(&[BACKSLASH, BACKSLASH]);
    let offset = if unc {
        2
    } else {
        let letter = u8::try_from(*value.first()?).ok()?;
        if !letter.is_ascii_alphabetic()
            || value.get(1) != Some(&u16::from(b':'))
            || value.get(2) != Some(&BACKSLASH)
        {
            return None;
        }
        value[0] = u16::from(letter.to_ascii_uppercase());
        3
    };
    while value.len() > offset && value.last() == Some(&BACKSLASH) {
        value.pop();
    }
    let parts: Vec<_> = value[offset..].split(|v| *v == BACKSLASH).collect();
    // At least the owned child exists; an empty/relative root is not a store.
    if parts.len() < if unc { 3 } else { 1 }
        || parts.iter().any(|p| {
            // Trailing dots/spaces have different meanings in ordinary and
            // verbatim namespaces; never equate those spellings as evidence.
            p.is_empty()
                || matches!(p.last(), Some(32 | 46))
                || p.iter()
                    .any(|v| *v < 32 || [34, 42, 58, 60, 62, 63, 124].contains(v))
        })
    {
        return None;
    }
    Some(value)
}

pub(super) fn same_owned_directory(requested: &[u16], actual: &[u16]) -> bool {
    absolute_directory(requested)
        .zip(absolute_directory(actual))
        .is_some_and(|(a, b)| a == b)
}

pub(super) fn expected_profile_mode(private: bool, actual: Option<bool>) -> bool {
    actual == Some(private)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn same(a: &str, b: &str) -> bool {
        same_owned_directory(
            &a.encode_utf16().collect::<Vec<_>>(),
            &b.encode_utf16().collect::<Vec<_>>(),
        )
    }
    #[test]
    fn matches_ordinary_or_verbatim_spellings_of_only_the_complete_owned_directory() {
        assert!(same(r"c:\QA\Owned\data", r"\\?\C:\QA\Owned\data\"));
        assert!(same(r"C:/QA/Owned/data", r"C:\QA\Owned\data"));
        assert!(same(r"\\host\share\QA\data", r"\\?\UNC\host\share\QA\data"));
        assert!(!same(r"C:\QA\Owned\data", r"C:\QA\owned\data"));
        assert!(!same(r"C:\QA\Owned\data", r"C:\QA\Owned\data-other"));
        assert!(!same(r"C:\QA\Owned\data", r"C:\QA\Other\data"));
    }
    #[test]
    fn missing_ambiguous_parent_or_device_value_never_qualifies_even_against_itself() {
        for bad in [
            "",
            r"data",
            r"C:relative",
            r"C:\",
            r"C:\QA\..\data",
            r"C:\QA\.\data",
            r"C:\QA\data:x",
            r"C:\QA.\data",
            r"C:\QA \data",
            r"\\.\D\data",
            r"\\?\GLOBALROOT\child",
            r"\\?\C:\QA/data",
            r"\\host\share",
        ] {
            assert!(!same(bad, bad));
        }
    }
    #[test]
    fn keeps_non_unicode_directory_code_units_distinct_instead_of_lossy_conversion() {
        let mut requested: Vec<_> = r"C:\owned\unit-".encode_utf16().collect();
        requested.push(0xd800);
        let mut replacement = requested.clone();
        *replacement.last_mut().unwrap() = 0xfffd;
        assert!(same_owned_directory(&requested, &requested));
        assert!(!same_owned_directory(&requested, &replacement));
    }
    #[test]
    fn cannot_treat_an_unread_mode_as_regular_or_open_private_content_in_regular_storage() {
        for private in [true, false] {
            assert!(expected_profile_mode(private, Some(private)));
            assert!(!expected_profile_mode(private, Some(!private)));
            assert!(!expected_profile_mode(private, None));
        }
    }
}
