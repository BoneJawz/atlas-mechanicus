use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;
use uuid::Uuid;

/// Stable identity for one user-defined association.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct AssociationId(Uuid);

impl AssociationId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
    pub const fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for AssociationId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Association {
    id: AssociationId,
    name: String,
}

impl Association {
    pub fn new(name: impl Into<String>) -> Result<Self, AssociationError> {
        let name = name.into().trim().to_owned();
        if name.is_empty() {
            return Err(AssociationError::EmptyName);
        }
        Ok(Self {
            id: AssociationId::new(),
            name,
        })
    }
    pub(crate) fn restore(id: AssociationId, name: String) -> Result<Self, AssociationError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(AssociationError::EmptyName);
        }
        Ok(Self { id, name })
    }
    pub const fn id(&self) -> AssociationId {
        self.id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Backwards-compatible name retained for callers using the earlier model.
pub type ActivityAssociation = Association;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct QuotaId(Uuid);

impl QuotaId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
    pub const fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for QuotaId {
    fn default() -> Self {
        Self::new()
    }
}

/// A weekly target attached to one user-defined association.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkQuota {
    id: QuotaId,
    name: String,
    association_id: AssociationId,
    target: Duration,
}

impl WorkQuota {
    pub fn new(
        name: impl Into<String>,
        association_id: AssociationId,
        target: Duration,
    ) -> Result<Self, AssociationError> {
        let name = name.into().trim().to_owned();
        if name.is_empty() {
            return Err(AssociationError::EmptyName);
        }
        if target.is_zero() {
            return Err(AssociationError::ZeroQuotaTarget);
        }
        Ok(Self {
            id: QuotaId::new(),
            name,
            association_id,
            target,
        })
    }
    pub(crate) fn restore(
        id: QuotaId,
        name: String,
        association_id: AssociationId,
        target: Duration,
    ) -> Result<Self, AssociationError> {
        let mut quota = Self::new(name, association_id, target)?;
        quota.id = id;
        Ok(quota)
    }
    pub const fn id(&self) -> QuotaId {
        self.id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub const fn association_id(&self) -> AssociationId {
        self.association_id
    }
    pub const fn target(&self) -> Duration {
        self.target
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssociationError {
    EmptyName,
    ZeroQuotaTarget,
}

impl fmt::Display for AssociationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => f.write_str("association and quota names cannot be empty"),
            Self::ZeroQuotaTarget => f.write_str("weekly quota target must be positive"),
        }
    }
}

impl std::error::Error for AssociationError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn association_and_quota_names_are_validated_and_trimmed() {
        let association = ActivityAssociation::new("  Research  ").unwrap();
        assert_eq!(association.name(), "Research");
        assert_eq!(
            ActivityAssociation::new(" "),
            Err(AssociationError::EmptyName)
        );
        assert_eq!(
            WorkQuota::new("Weekly research", association.id(), Duration::ZERO),
            Err(AssociationError::ZeroQuotaTarget)
        );
    }
}
