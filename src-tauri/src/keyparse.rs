use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    CpaRelay,
    Anthropic,
    OpenAiLike,
    Generic,
}

impl KeyKind {
    fn priority(self) -> u8 {
        match self {
            Self::CpaRelay => 3,
            Self::Anthropic => 2,
            Self::OpenAiLike => 1,
            Self::Generic => 0,
        }
    }

    fn base_confidence(self) -> f32 {
        match self {
            Self::CpaRelay => 0.98,
            Self::Anthropic => 0.95,
            Self::OpenAiLike => 0.85,
            Self::Generic => 0.5,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub value: String,
    pub kind: KeyKind,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyExtraction {
    pub key: Option<String>,
    pub kind: Option<KeyKind>,
    pub confidence: f32,
    pub candidates: Vec<Candidate>,
}

fn regexes() -> &'static [(KeyKind, Regex)] {
    static SET: OnceLock<Vec<(KeyKind, Regex)>> = OnceLock::new();
    SET.get_or_init(|| {
        vec![
            (
                KeyKind::CpaRelay,
                Regex::new(r"\bsk-cpa-[A-Za-z0-9_\-]{8,}").unwrap(),
            ),
            (
                KeyKind::Anthropic,
                Regex::new(r"\bsk-ant-[A-Za-z0-9_\-]{8,}").unwrap(),
            ),
            (
                KeyKind::OpenAiLike,
                Regex::new(r"\bsk-[A-Za-z0-9_\-]{16,}").unwrap(),
            ),
            (
                KeyKind::Generic,
                Regex::new(r"[A-Za-z0-9_\-]{32,}").unwrap(),
            ),
        ]
    })
}

fn url_regex() -> &'static Regex {
    static URL: OnceLock<Regex> = OnceLock::new();
    URL.get_or_init(|| Regex::new(r#"https?://[^\s"'<>\)\]]+"#).unwrap())
}

fn uuid_regex() -> &'static Regex {
    static UUID: OnceLock<Regex> = OnceLock::new();
    UUID.get_or_init(|| {
        Regex::new(r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")
            .unwrap()
    })
}

/// Keys wrapped across lines by mail clients: glue an `sk-` fragment to the
/// next line only when that line is not itself the start of another key.
fn glue_regex() -> &'static Regex {
    static GLUE: OnceLock<Regex> = OnceLock::new();
    GLUE.get_or_init(|| {
        Regex::new(r"(\bsk-[A-Za-z0-9_\-]*)[ \t]*\r?\n[ \t]*([A-Za-z0-9_\-]{4,})").unwrap()
    })
}

fn normalize(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    for zero_width in ['\u{feff}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}'] {
        text = text.replace(zero_width, "");
    }
    for (smart, plain) in [
        ('\u{2018}', '\''),
        ('\u{2019}', '\''),
        ('\u{201c}', '"'),
        ('\u{201d}', '"'),
        ('\u{201e}', '"'),
        ('\u{2033}', '"'),
        ('\u{ff02}', '"'),
    ] {
        text = text.replace(smart, &plain.to_string());
    }
    text
}

fn glue_wrapped(text: &str) -> String {
    let mut current = text.to_string();
    loop {
        let next = glue_regex()
            .replace_all(&current, |caps: &regex::Captures| {
                if caps[2].starts_with("sk-") {
                    caps[0].to_string()
                } else {
                    format!("{}{}", &caps[1], &caps[2])
                }
            })
            .into_owned();
        if next == current {
            return current;
        }
        current = next;
    }
}

fn overlaps(spans: &[(usize, usize)], start: usize, end: usize) -> bool {
    spans.iter().any(|&(s, e)| start < e && end > s)
}

fn plausible_generic(value: &str) -> bool {
    if uuid_regex().is_match(value) {
        return false;
    }
    let has_letter = value.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = value.chars().any(|c| c.is_ascii_digit());
    has_letter && has_digit
}

fn scan(text: &str, penalty: f32, allow_generic: bool, out: &mut Vec<Candidate>) {
    let url_spans: Vec<(usize, usize)> = url_regex()
        .find_iter(text)
        .map(|m| (m.start(), m.end()))
        .collect();
    let mut consumed: Vec<(usize, usize)> = Vec::new();

    for (kind, regex) in regexes() {
        if *kind == KeyKind::Generic && !allow_generic {
            continue;
        }
        for found in regex.find_iter(text) {
            let (start, end) = (found.start(), found.end());
            if overlaps(&consumed, start, end) {
                continue;
            }
            let value = found.as_str().to_string();
            let in_url = overlaps(&url_spans, start, end);
            if *kind == KeyKind::Generic && (in_url || !plausible_generic(&value)) {
                continue;
            }
            let mut confidence = kind.base_confidence() * penalty;
            if in_url {
                confidence *= 0.5;
            }
            consumed.push((start, end));
            out.push(Candidate {
                value,
                kind: *kind,
                confidence,
            });
        }
    }
}

pub fn extract_key(raw: &str) -> KeyExtraction {
    let normalized = normalize(raw);
    let mut candidates: Vec<Candidate> = Vec::new();

    // Primary pass on the pasted text, then a pass over the line-glued
    // variant so keys wrapped across lines surface as extra candidates.
    scan(&normalized, 1.0, true, &mut candidates);
    let glued = glue_wrapped(&normalized);
    if glued != normalized {
        scan(&glued, 0.9, false, &mut candidates);
    }
    // Last resort: strip every whitespace character and rescan. Generic
    // tokens are excluded here — squashing unrelated words together must
    // not fabricate a "key".
    if candidates.is_empty() {
        let squashed: String = normalized.chars().filter(|c| !c.is_whitespace()).collect();
        if squashed != normalized {
            scan(&squashed, 0.7, false, &mut candidates);
        }
    }

    let mut seen = std::collections::HashSet::new();
    candidates.retain(|candidate| seen.insert(candidate.value.clone()));
    // A candidate that is a proper prefix of a longer same-kind candidate is
    // a line-wrap truncation of it — keep only the repaired full key.
    let snapshot = candidates.clone();
    candidates.retain(|candidate| {
        !snapshot.iter().any(|other| {
            other.kind == candidate.kind
                && other.value.len() > candidate.value.len()
                && other.value.starts_with(&candidate.value)
        })
    });
    candidates.sort_by(|a, b| {
        b.kind
            .priority()
            .cmp(&a.kind.priority())
            .then(
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(b.value.len().cmp(&a.value.len()))
    });

    match candidates.first().cloned() {
        Some(top) => KeyExtraction {
            key: Some(top.value),
            kind: Some(top.kind),
            confidence: top.confidence,
            candidates,
        },
        None => KeyExtraction {
            key: None,
            kind: None,
            confidence: 0.0,
            candidates,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_line_with_comment() {
        let result = extract_key("export ANTHROPIC_API_KEY=\"sk-cpa-abc123def456\"  # relay key");
        assert_eq!(result.key.as_deref(), Some("sk-cpa-abc123def456"));
        assert_eq!(result.kind, Some(KeyKind::CpaRelay));
    }

    #[test]
    fn prose_with_url_noise() {
        let result = extract_key(
            "Here is your key: sk-cpa-abc123def456 , base url https://quota-cpa.codeprism.tech/v1 enjoy",
        );
        assert_eq!(result.key.as_deref(), Some("sk-cpa-abc123def456"));
    }

    #[test]
    fn json_fragment_anthropic() {
        let result = extract_key("  \"api_key\": \"sk-ant-api03-Zz9_x-YY88aa\",");
        assert_eq!(result.key.as_deref(), Some("sk-ant-api03-Zz9_x-YY88aa"));
        assert_eq!(result.kind, Some(KeyKind::Anthropic));
    }

    #[test]
    fn bare_openai_key_in_prose() {
        let result = extract_key("你好，这是给你的密钥\nsk-proj-abcd1234efgh5678\n请妥善保管");
        assert_eq!(result.key.as_deref(), Some("sk-proj-abcd1234efgh5678"));
        assert_eq!(result.kind, Some(KeyKind::OpenAiLike));
    }

    #[test]
    fn multiple_keys_prefers_relay() {
        let result = extract_key("old: sk-proj-abcd1234efgh5678 new: sk-cpa-fresh9876key");
        assert_eq!(result.key.as_deref(), Some("sk-cpa-fresh9876key"));
        assert!(result.candidates.len() >= 2);
    }

    #[test]
    fn nothing_found() {
        let result = extract_key("hello there, no secrets here");
        assert!(result.key.is_none());
        assert!(result.candidates.is_empty());
    }

    #[test]
    fn uuid_is_not_a_key() {
        let result = extract_key("request id 123e4567-e89b-12d3-a456-426614174000 failed");
        assert!(result.key.is_none());
    }

    #[test]
    fn smart_quotes_are_stripped() {
        let result = extract_key("“sk-cpa-abc123def456”");
        assert_eq!(result.key.as_deref(), Some("sk-cpa-abc123def456"));
    }

    #[test]
    fn wrapped_key_repaired_and_wins() {
        let result = extract_key("sk-cpa-abcd1234\nefgh5678");
        assert_eq!(result.key.as_deref(), Some("sk-cpa-abcd1234efgh5678"));
        // The truncated fragment must not survive as a competing candidate.
        assert!(result
            .candidates
            .iter()
            .all(|candidate| candidate.value != "sk-cpa-abcd1234"));
    }

    #[test]
    fn embedded_sk_in_word_is_not_a_key() {
        let result = extract_key("see ticket task-cpa-abc123def456 for details");
        assert!(result.key.is_none());
    }

    #[test]
    fn two_keys_on_two_lines_stay_separate() {
        let result = extract_key("sk-cpa-abc123def456\nsk-cpa-zzz999yyy888");
        assert_eq!(result.candidates.len(), 2);
        assert!(result
            .candidates
            .iter()
            .all(|candidate| candidate.kind == KeyKind::CpaRelay));
    }

    #[test]
    fn generic_token_as_fallback() {
        let result = extract_key("TOKEN=Qm9vazEyMzQ1Njc4OTBhYmNkZWZnaGlqa2w3");
        assert_eq!(
            result.key.as_deref(),
            Some("Qm9vazEyMzQ1Njc4OTBhYmNkZWZnaGlqa2w3")
        );
        assert_eq!(result.kind, Some(KeyKind::Generic));
    }

    #[test]
    fn generic_inside_url_rejected() {
        let result =
            extract_key("see https://example.com/download/Qm9vazEyMzQ1Njc4OTBhYmNkZWZnaGlqa2w3");
        assert!(result.key.is_none());
    }

    #[test]
    fn zero_width_characters_removed() {
        let result = extract_key("sk-cpa-abc\u{200b}123def456");
        assert_eq!(result.key.as_deref(), Some("sk-cpa-abc123def456"));
    }
}
