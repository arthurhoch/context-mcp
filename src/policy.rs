use std::sync::LazyLock;

use regex::Regex;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

static SECRET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
        -----BEGIN[[:space:]][^\r\n]{0,50}PRIVATE[[:space:]]KEY-----
        |\b(?:AKIA|ASIA)[A-Z0-9]{16}\b
        |\b(?:gh[pousr]_[a-z0-9]{20,}|github_pat_[a-z0-9_]{20,}|sk-[a-z0-9_-]{20,})
        |\bctxmcp_[a-f0-9]{64}\b
        |\b(?:[a-z][a-z0-9+.-]*)://[^\s/@:]+:[^\s/@]+@
        |\b(?:[a-z0-9_-]*(?:password|passwd|secret|token|api[_-]?key)|authorization)["']?
          [\t\x20]*[:=][\t\x20]*["']?[^\s"'\x60,;}\]]+
    "#,
    )
    .ok()
});

pub fn contains_secret(text: &str) -> bool {
    SECRET.as_ref().is_none_or(|pattern| pattern.is_match(text))
}

pub fn plain_text(text: &str) -> bool {
    !text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
}

pub fn check_text(text: &str, bytes: usize, field: &str) -> Result<()> {
    if text.trim().is_empty() || text.len() > bytes || !plain_text(text) {
        return Err(Error::invalid(format!(
            "{field} must contain 1 to {bytes} bytes of plain text."
        )));
    }
    if contains_secret(text) {
        return Err(Error::new(
            "CONTENT_FILTERED",
            format!("{field} matches a secret filter. Submit a sanitized excerpt."),
        ));
    }
    Ok(())
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn prefix(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes)]
}
