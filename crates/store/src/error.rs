use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorKind {
    Db,
    DbWriteFailed,
    SchemaMigrationFailed,
    SchemaTooNew,
    InvalidData,
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoreError {
    pub kind: StoreErrorKind,
    pub message: String,
}

impl StoreError {
    pub fn new(kind: StoreErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn db(err: impl fmt::Display) -> Self {
        Self::new(StoreErrorKind::Db, err.to_string())
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::InvalidData, message)
    }

    pub fn migration(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::SchemaMigrationFailed, message)
    }

    pub fn schema_too_new(found: u32, supported: u32) -> Self {
        Self::new(
            StoreErrorKind::SchemaTooNew,
            format!("database schema version {found} is newer than supported version {supported}"),
        )
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        StoreError::db(err)
    }
}
