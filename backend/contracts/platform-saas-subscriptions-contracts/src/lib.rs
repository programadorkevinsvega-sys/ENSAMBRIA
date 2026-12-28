use std::{future::Future, pin::Pin};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub type ContractFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionAction {
    Suspend,
    Reactivate,
    Renew,
    Cancel,
    Expire,
}

impl SubscriptionAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suspend => "suspended",
            Self::Reactivate => "reactivated",
            Self::Renew => "renewed",
            Self::Cancel => "cancelled",
            Self::Expire => "expired",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionSnapshot {
    pub subscription_id: Uuid,
    pub tenant_id: Uuid,
    pub product_id: Uuid,
    pub offer_id: Uuid,
    pub offer_version: i32,
    pub entitlements: Value,
    pub status: String,
    pub starts_at_epoch: i64,
    pub ends_at_epoch: Option<i64>,
    pub version: i64,
}

#[derive(Debug, Clone)]
pub struct CreateSubscription {
    pub tenant_id: Uuid,
    pub product_id: Uuid,
    pub offer_id: Uuid,
    pub offer_version: i32,
    pub actor_id: Uuid,
    pub idempotency_key: String,
    pub ends_at_epoch: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ChangeSubscription {
    pub tenant_id: Uuid,
    pub subscription_id: Uuid,
    pub actor_id: Uuid,
    pub idempotency_key: String,
    pub expected_version: i64,
    pub action: SubscriptionAction,
    pub new_ends_at_epoch: Option<i64>,
    pub reason_code: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum SubscriptionError {
    InvalidInput,
    OfferUnavailable,
    AlreadyExists,
    NotFound,
    InvalidTransition,
    VersionConflict,
    IdempotencyConflict,
    Storage,
}

impl std::fmt::Display for SubscriptionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidInput => "subscription command is invalid",
            Self::OfferUnavailable => "published commercial offer version is unavailable",
            Self::AlreadyExists => "tenant already has a live subscription for this product",
            Self::NotFound => "subscription was not found in the authorized tenant scope",
            Self::InvalidTransition => "subscription lifecycle transition is not allowed",
            Self::VersionConflict => "subscription version is stale",
            Self::IdempotencyConflict => "idempotency key was reused with a different command",
            Self::Storage => "PLATFORM subscription storage is unavailable",
        })
    }
}

impl std::error::Error for SubscriptionError {}

pub trait SaaSSubscriptionPort: Send + Sync {
    fn create<'a>(
        &'a self,
        command: CreateSubscription,
    ) -> ContractFuture<'a, Result<SubscriptionSnapshot, SubscriptionError>>;
    fn change<'a>(
        &'a self,
        command: ChangeSubscription,
    ) -> ContractFuture<'a, Result<SubscriptionSnapshot, SubscriptionError>>;
    fn get<'a>(
        &'a self,
        tenant_id: Uuid,
        subscription_id: Uuid,
    ) -> ContractFuture<'a, Result<Option<SubscriptionSnapshot>, SubscriptionError>>;
}
