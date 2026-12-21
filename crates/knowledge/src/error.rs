use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnowledgeErrorKind {
    /// `RULE_PACK_BAD_FORMAT`
    RulePackBadFormat,
    /// `KB_UNAVAILABLE`
    KbUnavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KnowledgeError {
    pub kind: KnowledgeErrorKind,
    pub message: String,
}

impl KnowledgeError {
    pub fn rulepack(message: impl Into<String>) -> Self {
        Self {
            kind: KnowledgeErrorKind::RulePackBadFormat,
            message: message.into(),
        }
    }

    pub fn kb(message: impl Into<String>) -> Self {
        Self {
            kind: KnowledgeErrorKind::KbUnavailable,
            message: message.into(),
        }
    }
}

impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for KnowledgeError {}

impl From<rusqlite::Error> for KnowledgeError {
    fn from(err: rusqlite::Error) -> Self {
        KnowledgeError::kb(err.to_string())
    }
}
