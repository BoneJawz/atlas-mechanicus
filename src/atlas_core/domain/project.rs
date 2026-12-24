use super::AssociationId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct ProjectId(Uuid);

impl ProjectId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
    pub const fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}
impl Default for ProjectId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Project {
    id: ProjectId,
    name: String,
    association_id: AssociationId,
    weekly_limit_percent: Option<u8>,
}

impl Project {
    pub fn new(
        name: impl Into<String>,
        association_id: AssociationId,
    ) -> Result<Self, ProjectError> {
        Self::restore(ProjectId::new(), name.into(), association_id, None)
    }
    pub(crate) fn restore(
        id: ProjectId,
        name: String,
        association_id: AssociationId,
        percent: Option<u8>,
    ) -> Result<Self, ProjectError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(ProjectError::EmptyName);
        }
        if percent.is_some_and(|percent| percent > 100) {
            return Err(ProjectError::InvalidPercentage);
        }
        Ok(Self {
            id,
            name,
            association_id,
            weekly_limit_percent: percent,
        })
    }
    pub const fn id(&self) -> ProjectId {
        self.id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub const fn association_id(&self) -> AssociationId {
        self.association_id
    }
    pub const fn weekly_limit_percent(&self) -> Option<u8> {
        self.weekly_limit_percent
    }
    pub fn set_weekly_limit_percent(&mut self, percent: Option<u8>) -> Result<(), ProjectError> {
        if percent.is_some_and(|percent| percent > 100) {
            return Err(ProjectError::InvalidPercentage);
        }
        self.weekly_limit_percent = percent;
        Ok(())
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum ProjectError {
    EmptyName,
    InvalidPercentage,
}
impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::EmptyName => "Project name cannot be empty.",
            Self::InvalidPercentage => "Project percentage must be from 0 to 100.",
        })
    }
}
impl std::error::Error for ProjectError {}
