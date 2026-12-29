use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use ensambria_platform_saas_subscriptions_contracts::{
    ChangeSubscription, CreateSubscription, SaaSSubscriptionPort, SubscriptionAction,
    SubscriptionError,
};

use crate::core_authentication::{CoreAuthenticationClient, CoreAuthenticationError};

#[derive(Clone)]
pub struct PlatformHttpState {
    subscriptions: Arc<dyn SaaSSubscriptionPort>,
    core: CoreAuthenticationClient,
    readiness_pools: [PgPool; 3],
}

impl PlatformHttpState {
    pub fn new(
        subscriptions: Arc<dyn SaaSSubscriptionPort>,
        core: CoreAuthenticationClient,
        readiness_pools: [PgPool; 3],
    ) -> Self {
        Self {
            subscriptions,
            core,
            readiness_pools,
        }
    }

    pub fn router(self) -> Router {
        Router::new()
            .route("/health/live", get(liveness))
            .route("/health/ready", get(readiness))
            .route("/v1/subscriptions", post(create_subscription))
            .route(
                "/v1/subscriptions/{subscription_id}/changes",
                post(change_subscription),
            )
            .route("/v1/subscriptions/{subscription_id}", get(get_subscription))
            .with_state(Arc::new(self))
    }
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn liveness() -> impl IntoResponse {
    (StatusCode::OK, Json(HealthResponse { status: "ok" }))
}

async fn readiness(
    State(state): State<Arc<PlatformHttpState>>,
) -> Result<impl IntoResponse, HttpError> {
    let [product_catalog, commercial_policies, saas_subscriptions] =
        &state.readiness_pools;

    let (product_ready, commercial_ready, subscriptions_ready) = tokio::join!(
        database_pool_ready(product_catalog),
        database_pool_ready(commercial_policies),
        database_pool_ready(saas_subscriptions),
    );

    if product_ready && commercial_ready && subscriptions_ready {
        Ok((StatusCode::OK, Json(HealthResponse { status: "ok" })))
    } else {
        Err(HttpError::Unavailable)
    }
}

async fn database_pool_ready(pool: &PgPool) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_secs(2),
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool),
        )
        .await,
        Ok(Ok(1))
    )
}
struct AuthorizedTenant {
    actor_id: Uuid,
    tenant_id: Uuid,
}

#[derive(Debug, Deserialize)]
struct CreateSubscriptionRequest {
    product_id: Uuid,
    offer_id: Uuid,
    offer_version: i32,
    idempotency_key: String,
    ends_at_epoch: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ChangeSubscriptionRequest {
    idempotency_key: String,
    expected_version: i64,
    action: SubscriptionAction,
    new_ends_at_epoch: Option<i64>,
    reason_code: Option<String>,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    code: &'static str,
    message: &'static str,
}

async fn create_subscription(
    State(state): State<Arc<PlatformHttpState>>,
    headers: HeaderMap,
    Json(request): Json<CreateSubscriptionRequest>,
) -> Result<impl IntoResponse, HttpError> {
    let authorized = authorize(&state, &headers, "tenant_admin").await?;
    let snapshot = state
        .subscriptions
        .create(CreateSubscription {
            tenant_id: authorized.tenant_id,
            product_id: request.product_id,
            offer_id: request.offer_id,
            offer_version: request.offer_version,
            actor_id: authorized.actor_id,
            idempotency_key: request.idempotency_key,
            ends_at_epoch: request.ends_at_epoch,
        })
        .await
        .map_err(map_subscription_error)?;
    Ok((StatusCode::CREATED, Json(snapshot)))
}

async fn change_subscription(
    State(state): State<Arc<PlatformHttpState>>,
    headers: HeaderMap,
    Path(subscription_id): Path<Uuid>,
    Json(request): Json<ChangeSubscriptionRequest>,
) -> Result<impl IntoResponse, HttpError> {
    let authorized = authorize(&state, &headers, "tenant_admin").await?;
    let snapshot = state
        .subscriptions
        .change(ChangeSubscription {
            tenant_id: authorized.tenant_id,
            subscription_id,
            actor_id: authorized.actor_id,
            idempotency_key: request.idempotency_key,
            expected_version: request.expected_version,
            action: request.action,
            new_ends_at_epoch: request.new_ends_at_epoch,
            reason_code: request.reason_code,
        })
        .await
        .map_err(map_subscription_error)?;
    Ok((StatusCode::OK, Json(snapshot)))
}

async fn get_subscription(
    State(state): State<Arc<PlatformHttpState>>,
    headers: HeaderMap,
    Path(subscription_id): Path<Uuid>,
) -> Result<impl IntoResponse, HttpError> {
    let authorized = authorize(&state, &headers, "tenant_admin").await?;
    let snapshot = state
        .subscriptions
        .get(authorized.tenant_id, subscription_id)
        .await
        .map_err(map_subscription_error)?
        .ok_or(HttpError::NotFound)?;
    Ok((StatusCode::OK, Json(snapshot)))
}

async fn authorize(
    state: &PlatformHttpState,
    headers: &HeaderMap,
    required_role: &'static str,
) -> Result<AuthorizedTenant, HttpError> {
    let bearer = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or(HttpError::Unauthorized)?;
    let tenant_id = headers
        .get("x-tenant-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(HttpError::InvalidInput)?;
    let mut core = state.core.clone();
    let identity = core
        .authenticate_bearer(bearer)
        .await
        .map_err(map_core_auth_error)?;
    let identity_id = identity.identity_id;
    let membership = core
        .require_active_membership(identity_id, tenant_id)
        .await
        .map_err(map_core_auth_error)?;
    if !membership
        .role_codes
        .iter()
        .any(|role| role == required_role)
    {
        return Err(HttpError::Forbidden);
    }
    Ok(AuthorizedTenant {
        actor_id: identity_id,
        tenant_id,
    })
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum HttpError {
    Unauthorized,
    Forbidden,
    InvalidInput,
    NotFound,
    Conflict,
    Unavailable,
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "authentication is required",
            ),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "forbidden",
                "the authenticated actor lacks permission",
            ),
            Self::InvalidInput => (
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "the request is invalid",
            ),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "the requested resource was not found",
            ),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "conflict",
                "the request conflicts with current state",
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "the service is temporarily unavailable",
            ),
        };
        (status, Json(ErrorResponse { code, message })).into_response()
    }
}

fn map_core_auth_error(error: CoreAuthenticationError) -> HttpError {
    match error {
        CoreAuthenticationError::InvalidCredential => HttpError::Unauthorized,
        CoreAuthenticationError::Forbidden => HttpError::Forbidden,
        CoreAuthenticationError::InvalidConfiguration | CoreAuthenticationError::Unavailable => {
            HttpError::Unavailable
        }
    }
}

fn map_subscription_error(error: SubscriptionError) -> HttpError {
    match error {
        SubscriptionError::InvalidInput => HttpError::InvalidInput,
        SubscriptionError::OfferUnavailable | SubscriptionError::NotFound => HttpError::NotFound,
        SubscriptionError::AlreadyExists
        | SubscriptionError::InvalidTransition
        | SubscriptionError::VersionConflict
        | SubscriptionError::IdempotencyConflict => HttpError::Conflict,
        SubscriptionError::Storage => HttpError::Unavailable,
    }
}

pub async fn serve(
    listen_address: SocketAddr,
    state: PlatformHttpState,
) -> Result<(), std::io::Error> {
    let listener = tokio::net::TcpListener::bind(listen_address).await?;
    axum::serve(listener, state.router())
        .await
        .map_err(std::io::Error::other)
}
