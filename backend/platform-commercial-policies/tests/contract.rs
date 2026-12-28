use std::sync::Arc;

use ensambria_platform_commercial_policies::CommercialOffers;
use ensambria_platform_commercial_policies_contracts::CommercialPolicies;
use ensambria_platform_product_catalog_contracts::{
    ContractFuture, ProductCatalog, ProductCatalogEntry, ProductCatalogFailure,
    ProductConfiguration,
};
use sqlx::PgPool;
use uuid::Uuid;

struct UnusedProductCatalog;

impl ProductCatalog for UnusedProductCatalog {
    fn get_active_product<'a>(
        &'a self,
        _product_id: Uuid,
    ) -> ContractFuture<'a, Result<ProductCatalogEntry, ProductCatalogFailure>> {
        Box::pin(async { Err(ProductCatalogFailure::NotFound) })
    }

    fn resolve_active_domain<'a>(
        &'a self,
        _domain_name: &'a str,
    ) -> ContractFuture<'a, Result<Option<ProductCatalogEntry>, ProductCatalogFailure>> {
        Box::pin(async { Ok(None) })
    }

    fn get_published_configuration<'a>(
        &'a self,
        _product_id: Uuid,
        _version: u32,
    ) -> ContractFuture<'a, Result<Option<ProductConfiguration>, ProductCatalogFailure>> {
        Box::pin(async { Ok(None) })
    }
}

#[tokio::test]
async fn published_offer_contract_uses_the_commercial_policies_runtime_role() {
    let database_url = std::env::var("PLATFORM_COMMERCIAL_POLICIES_TEST_DATABASE_URL")
        .expect("CI configures the commercial-policies runtime database URL");
    let pool = PgPool::connect(&database_url)
        .await
        .expect("commercial-policies runtime role must connect");
    let policies = CommercialOffers::new(pool.clone(), Arc::new(UnusedProductCatalog));

    let offer = policies
        .get_published_version(
            Uuid::parse_str("018f0f2a-7b3c-7abc-8def-0123456789b1").unwrap(),
            1,
        )
        .await
        .expect("published offer contract query must succeed")
        .expect("published fixture offer must exist");

    assert_eq!(
        offer.product_id.to_string(),
        "018f0f2a-7b3c-7abc-8def-0123456789ab"
    );
    assert_eq!(offer.entitlements["capabilities"][0], "identity.auth");
    assert_eq!(offer.commercial_terms["billing"], "out-of-scope");
    pool.close().await;
}
