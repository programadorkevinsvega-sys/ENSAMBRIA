use std::sync::Arc;

use ensambria_platform_commercial_policies_contracts::{
    CommercialPolicies, CommercialPoliciesFailure, ContractFuture, PublishedOfferVersion,
};
use ensambria_platform_product_catalog_contracts::ProductCatalog;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row, types::Json};
use uuid::Uuid;

#[derive(Clone)]
pub struct CommercialOffers {
    pool: PgPool,
    products: Arc<dyn ProductCatalog>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfferSnapshot {
    pub offer_id: Uuid,
    pub product_id: Uuid,
    pub offer_key: String,
    pub display_name: String,
    pub status: String,
    pub published_version: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfferVersionSnapshot {
    pub offer_id: Uuid,
    pub version: i32,
    pub entitlements: Value,
    pub commercial_terms: Value,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct CreateOffer {
    pub product_id: Uuid,
    pub offer_key: String,
    pub display_name: String,
    pub actor_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct CreateOfferVersion {
    pub offer_id: Uuid,
    pub version: i32,
    pub entitlements: Value,
    pub commercial_terms: Value,
    pub actor_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct PublishOffer {
    pub offer_id: Uuid,
    pub version: i32,
    pub actor_id: Uuid,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum OfferError {
    InvalidInput,
    NotFound,
    VersionConflict,
    Storage,
}

impl std::fmt::Display for OfferError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidInput => "commercial offer command is invalid",
            Self::NotFound => "commercial offer was not found",
            Self::VersionConflict => "commercial offer version conflict",
            Self::Storage => "PLATFORM commercial offer storage is unavailable",
        })
    }
}

impl std::error::Error for OfferError {}

impl CommercialOffers {
    pub fn new(pool: PgPool, products: Arc<dyn ProductCatalog>) -> Self {
        Self { pool, products }
    }

    pub async fn create(&self, command: CreateOffer) -> Result<OfferSnapshot, OfferError> {
        validate_offer_key(&command.offer_key)?;
        validate_display_name(&command.display_name)?;
        self.products
            .get_active_product(command.product_id)
            .await
            .map_err(|_| OfferError::NotFound)?;
        let offer_id = Uuid::now_v7();
        let row = sqlx::query(
            "INSERT INTO platform_commercial_policies.commercial_offers \
             (id, product_id, offer_key, display_name, status, created_by) \
             VALUES ($1, $2, $3, $4, 'draft', $5) \
             RETURNING id, product_id, offer_key, display_name, status, published_version",
        )
        .bind(offer_id)
        .bind(command.product_id)
        .bind(command.offer_key)
        .bind(command.display_name)
        .bind(command.actor_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| OfferError::Storage)?;
        offer_from_row(row)
    }

    pub async fn create_version(
        &self,
        command: CreateOfferVersion,
    ) -> Result<OfferVersionSnapshot, OfferError> {
        if command.version <= 0
            || command.entitlements.as_object().is_none()
            || command.commercial_terms.as_object().is_none()
        {
            return Err(OfferError::InvalidInput);
        }
        let row = sqlx::query(
            "INSERT INTO platform_commercial_policies.commercial_offer_versions \
             (offer_id, version, entitlements, commercial_terms, status, created_by) \
             VALUES ($1, $2, $3, $4, 'draft', $5) \
             RETURNING offer_id, version, entitlements, commercial_terms, status",
        )
        .bind(command.offer_id)
        .bind(command.version)
        .bind(Json(command.entitlements))
        .bind(Json(command.commercial_terms))
        .bind(command.actor_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| OfferError::Storage)?;
        offer_version_from_row(row)
    }

    pub async fn publish(&self, command: PublishOffer) -> Result<OfferSnapshot, OfferError> {
        if command.version <= 0 {
            return Err(OfferError::InvalidInput);
        }
        let mut transaction = self.pool.begin().await.map_err(|_| OfferError::Storage)?;
        let version_status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM platform_commercial_policies.commercial_offer_versions \
             WHERE offer_id=$1 AND version=$2 FOR UPDATE",
        )
        .bind(command.offer_id)
        .bind(command.version)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| OfferError::Storage)?;
        if version_status.as_deref() != Some("draft") {
            return Err(OfferError::VersionConflict);
        }

        sqlx::query(
            "UPDATE platform_commercial_policies.commercial_offer_versions \
             SET status='published', published_at=clock_timestamp() \
             WHERE offer_id=$1 AND version=$2 AND status='draft'",
        )
        .bind(command.offer_id)
        .bind(command.version)
        .execute(&mut *transaction)
        .await
        .map_err(|_| OfferError::Storage)?;
        let row = sqlx::query(
            "UPDATE platform_commercial_policies.commercial_offers \
             SET status='published', published_version=$2, updated_at=clock_timestamp() \
             WHERE id=$1 AND status='draft' \
             RETURNING id, product_id, offer_key, display_name, status, published_version",
        )
        .bind(command.offer_id)
        .bind(command.version)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| OfferError::Storage)?
        .ok_or(OfferError::NotFound)?;
        transaction
            .commit()
            .await
            .map_err(|_| OfferError::Storage)?;
        offer_from_row(row)
    }

    pub async fn get(&self, offer_id: Uuid) -> Result<Option<OfferSnapshot>, OfferError> {
        let row = sqlx::query(
            "SELECT id, product_id, offer_key, display_name, status, published_version \
             FROM platform_commercial_policies.commercial_offers WHERE id=$1",
        )
        .bind(offer_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| OfferError::Storage)?;
        row.map(offer_from_row).transpose()
    }
}

impl CommercialPolicies for CommercialOffers {
    fn get_published_version<'a>(
        &'a self,
        offer_id: Uuid,
        version: i32,
    ) -> ContractFuture<'a, Result<Option<PublishedOfferVersion>, CommercialPoliciesFailure>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT o.product_id, v.entitlements, v.commercial_terms \
                 FROM platform_commercial_policies.commercial_offers o \
                 JOIN platform_commercial_policies.commercial_offer_versions v \
                   ON v.offer_id = o.id \
                 WHERE o.id = $1 AND o.status = 'published' \
                   AND v.version = $2 AND v.status = 'published'",
            )
            .bind(offer_id)
            .bind(version)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| CommercialPoliciesFailure::Unavailable)?;
            row.map(|row| {
                Ok(PublishedOfferVersion {
                    offer_id,
                    product_id: row
                        .try_get("product_id")
                        .map_err(|_| CommercialPoliciesFailure::Unavailable)?,
                    version,
                    entitlements: row
                        .try_get::<Json<Value>, _>("entitlements")
                        .map_err(|_| CommercialPoliciesFailure::Unavailable)?
                        .0,
                    commercial_terms: row
                        .try_get::<Json<Value>, _>("commercial_terms")
                        .map_err(|_| CommercialPoliciesFailure::Unavailable)?
                        .0,
                })
            })
            .transpose()
        })
    }
}

fn validate_offer_key(key: &str) -> Result<(), OfferError> {
    if !(3..=64).contains(&key.len())
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || !key.as_bytes()[0].is_ascii_lowercase()
    {
        return Err(OfferError::InvalidInput);
    }
    Ok(())
}

fn validate_display_name(name: &str) -> Result<(), OfferError> {
    if !(1..=160).contains(&name.trim().len()) {
        return Err(OfferError::InvalidInput);
    }
    Ok(())
}

fn offer_from_row(row: sqlx::postgres::PgRow) -> Result<OfferSnapshot, OfferError> {
    Ok(OfferSnapshot {
        offer_id: row.try_get("id").map_err(|_| OfferError::Storage)?,
        product_id: row.try_get("product_id").map_err(|_| OfferError::Storage)?,
        offer_key: row.try_get("offer_key").map_err(|_| OfferError::Storage)?,
        display_name: row
            .try_get("display_name")
            .map_err(|_| OfferError::Storage)?,
        status: row.try_get("status").map_err(|_| OfferError::Storage)?,
        published_version: row
            .try_get("published_version")
            .map_err(|_| OfferError::Storage)?,
    })
}

fn offer_version_from_row(row: sqlx::postgres::PgRow) -> Result<OfferVersionSnapshot, OfferError> {
    Ok(OfferVersionSnapshot {
        offer_id: row.try_get("offer_id").map_err(|_| OfferError::Storage)?,
        version: row.try_get("version").map_err(|_| OfferError::Storage)?,
        entitlements: row
            .try_get("entitlements")
            .map_err(|_| OfferError::Storage)?,
        commercial_terms: row
            .try_get("commercial_terms")
            .map_err(|_| OfferError::Storage)?,
        status: row.try_get("status").map_err(|_| OfferError::Storage)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_key_and_display_name_are_bounded() {
        assert_eq!(validate_offer_key("basic"), Ok(()));
        assert_eq!(validate_offer_key("Basic"), Err(OfferError::InvalidInput));
        assert_eq!(validate_offer_key("x"), Err(OfferError::InvalidInput));
        assert_eq!(validate_display_name("Basic"), Ok(()));
        assert_eq!(validate_display_name(" "), Err(OfferError::InvalidInput));
    }

    #[test]
    fn terms_documents_must_be_json_objects() {
        assert!(serde_json::json!({}).as_object().is_some());
        assert!(serde_json::json!([]).as_object().is_none());
    }
}
