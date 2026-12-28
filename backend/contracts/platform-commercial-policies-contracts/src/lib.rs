use std::{future::Future, pin::Pin};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub type ContractFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublishedOfferVersion {
    pub offer_id: Uuid,
    pub product_id: Uuid,
    pub version: i32,
    pub entitlements: Value,
    pub commercial_terms: Value,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommercialPoliciesFailure {
    Unavailable,
}

/// SaaS subscriptions consume only a published immutable offer snapshot.
pub trait CommercialPolicies: Send + Sync {
    fn get_published_version<'a>(
        &'a self,
        offer_id: Uuid,
        version: i32,
    ) -> ContractFuture<'a, Result<Option<PublishedOfferVersion>, CommercialPoliciesFailure>>;
}
