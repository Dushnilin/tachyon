//! Pure geographic metadata helpers shared by the store and config compiler.

/// Extract the first two consecutive Unicode regional-indicator symbols as an ISO country code.
pub(crate) fn extract_flag_emoji_country_code(label: &str) -> String {
    let mut previous = None;
    for ch in label.chars() {
        if let Some(first) = previous {
            let c0 = first as u32;
            let c1 = ch as u32;
            if (0x1F1E6..=0x1F1FF).contains(&c0) && (0x1F1E6..=0x1F1FF).contains(&c1) {
                let a = (b'A' + (c0 - 0x1F1E6) as u8) as char;
                let b = (b'A' + (c1 - 0x1F1E6) as u8) as char;
                return format!("{a}{b}");
            }
        }
        previous = Some(ch);
    }
    String::new()
}

/// Detect a two-letter ISO country code from a flag emoji, Russian/English country or city name,
/// or a standalone ISO token.
pub fn detect_country_code(label: &str) -> String {
    // 1. Decode any Unicode regional indicator symbol pair (U+1F1E6..=U+1F1FF).
    let flag_cc = extract_flag_emoji_country_code(label);
    if !flag_cc.is_empty() {
        return flag_cc;
    }

    // 2. Check Russian and English country names and common city aliases.
    let lower = label.to_lowercase();
    for (kw, cc) in [
        ("нидерланды", "NL"),
        ("netherlands", "NL"),
        ("holland", "NL"),
        ("германия", "DE"),
        ("germany", "DE"),
        ("frankfurt", "DE"),
        ("финляндия", "FI"),
        ("finland", "FI"),
        ("helsinki", "FI"),
        ("швеция", "SE"),
        ("sweden", "SE"),
        ("stockholm", "SE"),
        ("эстония", "EE"),
        ("estonia", "EE"),
        ("латвия", "LV"),
        ("latvia", "LV"),
        ("литва", "LT"),
        ("lithuania", "LT"),
        ("польша", "PL"),
        ("poland", "PL"),
        ("warsaw", "PL"),
        ("франция", "FR"),
        ("france", "FR"),
        ("paris", "FR"),
        ("великобритания", "GB"),
        ("англия", "GB"),
        ("united kingdom", "GB"),
        ("london", "GB"),
        ("сша", "US"),
        ("usa", "US"),
        ("united states", "US"),
        ("турция", "TR"),
        ("turkey", "TR"),
        ("istanbul", "TR"),
        ("казахстан", "KZ"),
        ("kazakhstan", "KZ"),
        ("россия", "RU"),
        ("russia", "RU"),
        ("moscow", "RU"),
        ("австрия", "AT"),
        ("austria", "AT"),
        ("vienna", "AT"),
        ("швейцария", "CH"),
        ("switzerland", "CH"),
        ("zurich", "CH"),
        ("сингапур", "SG"),
        ("singapore", "SG"),
        ("япония", "JP"),
        ("japan", "JP"),
        ("tokyo", "JP"),
        ("корея", "KR"),
        ("korea", "KR"),
        ("seoul", "KR"),
        ("гонконг", "HK"),
        ("hong kong", "HK"),
        ("канада", "CA"),
        ("canada", "CA"),
        ("италия", "IT"),
        ("italy", "IT"),
        ("испания", "ES"),
        ("spain", "ES"),
        ("чехия", "CZ"),
        ("czech", "CZ"),
        ("оаэ", "AE"),
        ("uae", "AE"),
        ("dubai", "AE"),
    ] {
        if lower.contains(kw) {
            return cc.to_string();
        }
    }

    // 3. Check standalone two-letter ISO codes.
    for token in label.split(|c: char| !c.is_ascii_alphabetic()) {
        let up = token.to_ascii_uppercase();
        if matches!(
            up.as_str(),
            "NL" | "DE"
                | "FI"
                | "US"
                | "GB"
                | "UK"
                | "FR"
                | "SE"
                | "PL"
                | "TR"
                | "SG"
                | "JP"
                | "KR"
                | "HK"
                | "KZ"
                | "RU"
                | "AT"
                | "CH"
                | "EE"
                | "LV"
                | "LT"
                | "IE"
                | "BE"
                | "NO"
                | "DK"
                | "IT"
                | "ES"
                | "CZ"
                | "AE"
                | "CA"
                | "BR"
                | "IN"
                | "AU"
                | "UA"
                | "MD"
                | "RO"
                | "BG"
                | "GR"
                | "PT"
                | "HU"
                | "SK"
                | "SI"
                | "HR"
                | "RS"
                | "IL"
        ) {
            return if up == "UK" { "GB".to_string() } else { up };
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::{detect_country_code, extract_flag_emoji_country_code};

    #[test]
    fn flag_extraction_returns_first_regional_indicator_pair() {
        assert_eq!(extract_flag_emoji_country_code("🇳🇱 Amsterdam"), "NL");
        assert_eq!(extract_flag_emoji_country_code("🇩🇪 🇳🇱"), "DE");
        assert_eq!(extract_flag_emoji_country_code("No flag"), "");
    }

    #[test]
    fn country_detection_preserves_russian_english_and_city_aliases() {
        assert_eq!(detect_country_code("Нидерланды"), "NL");
        assert_eq!(detect_country_code("Germany"), "DE");
        assert_eq!(detect_country_code("Frankfurt"), "DE");
        assert_eq!(detect_country_code("Helsinki"), "FI");
        assert_eq!(detect_country_code("Tokyo"), "JP");
    }

    #[test]
    fn country_detection_preserves_standalone_iso_tokens() {
        assert_eq!(detect_country_code("NL Edge"), "NL");
        assert_eq!(detect_country_code("UK London"), "GB");
        assert_eq!(detect_country_code("Canada CA"), "CA");
        assert_eq!(detect_country_code("Unknown region"), "");
    }

    #[test]
    fn flag_country_takes_precedence_over_other_label_tokens() {
        assert_eq!(detect_country_code("🇳🇱 Germany"), "NL");
    }
}
