use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::IntoResponse,
    routing::{get, post},
};
use ensambria_core_identity_auth_contracts::{
    AuthSession, AuthenticationFailure, IdentityAuthentication, LoginOutcome,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use ensambria_business::service::{BusinessError, BusinessService};

pub struct ApiState {
    pub auth: Arc<dyn IdentityAuthentication>,
    pub business: BusinessService,
    pub readiness_pool: sqlx::PgPool,
}

pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .merge(crate::auth_pages::router())
        .route("/health", get(|| async { "ok" }))
        .route("/health/ready", get(readiness))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/auth/verify-email", post(verify_email))
        .route("/v1/auth/recovery", post(recovery))
        .route("/v1/auth/recovery/complete", post(recovery_complete))
        .route("/v1/auth/refresh", post(refresh))
        .route("/v1/auth/mfa/challenge", post(mfa_challenge))
        .route("/v1/auth/mfa/enrollment/begin", post(mfa_begin))
        .route("/v1/auth/mfa/enrollment/confirm", post(mfa_confirm))
        .route("/v1/auth/mfa/disable", post(mfa_disable))
        .route("/v1/auth/logout", post(logout))
        .route("/v1/auth/logout-all", post(logout_all))
        .route("/v1/auth/verification/resend", post(resend_verification))
        .route(
            "/v1/business/establishments",
            get(list_establishments).post(create_establishment),
        )
        .with_state(state)
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn readiness(State(state): State<Arc<ApiState>>) -> impl IntoResponse {
    let ready = matches!(
        tokio::time::timeout(
            Duration::from_secs(2),
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.readiness_pool),
        )
        .await,
        Ok(Ok(1))
    );

    if ready {
        (StatusCode::OK, Json(HealthResponse { status: "ok" })).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: "unavailable",
            }),
        )
            .into_response()
    }
}
#[derive(Deserialize)]
struct RegisterRequest {
    email: String,
    display_name: Option<String>,
    password: String,
}
#[derive(Deserialize)]
struct LoginRequest {
    email: String,
    password: String,
}
#[derive(Deserialize)]
struct TokenRequest {
    token: String,
}
#[derive(Deserialize)]
struct RecoveryRequest {
    email: String,
}
#[derive(Deserialize)]
struct RecoveryCompleteRequest {
    token: String,
    new_password: String,
}
#[derive(Deserialize)]
struct RefreshRequest {
    refresh_token: String,
}
#[derive(Deserialize)]
struct MfaRequest {
    challenge_token: String,
    factor: String,
}
#[derive(Deserialize)]
struct PasswordRequest {
    current_password: String,
}
#[derive(Deserialize)]
struct MfaConfirmRequest {
    current_password: String,
    code: String,
}
#[derive(Deserialize)]
struct CreateEstablishmentRequest {
    organization_id: Uuid,
    branch_id: Option<Uuid>,
    display_name: String,
}

#[derive(Serialize)]
struct MessageResponse {
    status: &'static str,
}
#[derive(Serialize)]
struct AuthResponse {
    status: &'static str,
    identity_id: Option<Uuid>,
    session_id: Option<Uuid>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    access_expires_at: Option<u64>,
    refresh_expires_at: Option<u64>,
    challenge_token: Option<String>,
}

async fn register(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<RegisterRequest>,
) -> impl IntoResponse {
    match state
        .auth
        .register(
            &request.email,
            request.display_name.as_deref(),
            &request.password,
        )
        .await
    {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(MessageResponse { status: "accepted" }),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn login(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<LoginRequest>,
) -> impl IntoResponse {
    match state.auth.login(&request.email, &request.password).await {
        Ok(LoginOutcome::Authenticated(session)) => {
            (StatusCode::OK, Json(session_response(session))).into_response()
        }
        Ok(LoginOutcome::MfaRequired { challenge_token }) => (
            StatusCode::ACCEPTED,
            Json(AuthResponse {
                status: "mfa_required",
                identity_id: None,
                session_id: None,
                access_token: None,
                refresh_token: None,
                access_expires_at: None,
                refresh_expires_at: None,
                challenge_token: Some(challenge_token),
            }),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn verify_email(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<TokenRequest>,
) -> impl IntoResponse {
    match state.auth.verify_email(&request.token).await {
        Ok(identity_id) => (
            StatusCode::OK,
            Json(serde_json::json!({"status":"verified","identity_id":identity_id})),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn recovery(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<RecoveryRequest>,
) -> impl IntoResponse {
    match state.auth.request_recovery(&request.email).await {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(MessageResponse { status: "accepted" }),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn recovery_complete(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<RecoveryCompleteRequest>,
) -> impl IntoResponse {
    match state
        .auth
        .complete_recovery(&request.token, &request.new_password)
        .await
    {
        Ok(identity_id) => (
            StatusCode::OK,
            Json(serde_json::json!({"status":"recovered","identity_id":identity_id})),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn refresh(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<RefreshRequest>,
) -> impl IntoResponse {
    match state.auth.refresh_session(&request.refresh_token).await {
        Ok(session) => (StatusCode::OK, Json(session_response(session))).into_response(),
        Err(error) => auth_error(error),
    }
}
async fn mfa_challenge(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<MfaRequest>,
) -> impl IntoResponse {
    match state
        .auth
        .verify_mfa_challenge(&request.challenge_token, &request.factor)
        .await
    {
        Ok(session) => (StatusCode::OK, Json(session_response(session))).into_response(),
        Err(error) => auth_error(error),
    }
}

async fn resend_verification(
    State(state): State<Arc<ApiState>>,
    Json(request): Json<RecoveryRequest>,
) -> impl IntoResponse {
    match state.auth.resend_verification(&request.email).await {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(MessageResponse { status: "accepted" }),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn mfa_begin(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(request): Json<PasswordRequest>,
) -> impl IntoResponse {
    let token = match bearer_token(&headers) {
        Ok(token) => token,
        Err(status) => return status.into_response(),
    };
    match state
        .auth
        .begin_totp_enrollment(token, &request.current_password)
        .await
    {
        Ok(uri) => (
            StatusCode::OK,
            Json(serde_json::json!({"status":"pending","otpauth_uri":uri})),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn mfa_confirm(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(request): Json<MfaConfirmRequest>,
) -> impl IntoResponse {
    let token = match bearer_token(&headers) {
        Ok(token) => token,
        Err(status) => return status.into_response(),
    };
    match state
        .auth
        .confirm_totp_enrollment(token, &request.current_password, &request.code)
        .await
    {
        Ok(recovery_codes) => (
            StatusCode::OK,
            Json(serde_json::json!({"status":"enabled","recovery_codes":recovery_codes})),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn mfa_disable(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(request): Json<PasswordRequest>,
) -> impl IntoResponse {
    let token = match bearer_token(&headers) {
        Ok(token) => token,
        Err(status) => return status.into_response(),
    };
    match state
        .auth
        .disable_totp(token, &request.current_password)
        .await
    {
        Ok(()) => (StatusCode::OK, Json(MessageResponse { status: "disabled" })).into_response(),
        Err(error) => auth_error(error),
    }
}
async fn logout(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> impl IntoResponse {
    let token = match bearer_token(&headers) {
        Ok(token) => token,
        Err(status) => return status.into_response(),
    };
    match state.auth.logout(token).await {
        Ok(()) => (
            StatusCode::OK,
            Json(MessageResponse {
                status: "logged_out",
            }),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
async fn logout_all(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> impl IntoResponse {
    let token = match bearer_token(&headers) {
        Ok(token) => token,
        Err(status) => return status.into_response(),
    };
    match state.auth.logout_all(token).await {
        Ok(()) => (
            StatusCode::OK,
            Json(MessageResponse {
                status: "sessions_revoked",
            }),
        )
            .into_response(),
        Err(error) => auth_error(error),
    }
}
fn bearer_token(headers: &HeaderMap) -> Result<&str, StatusCode> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)
}

async fn list_establishments(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let (identity, tenant) = match authenticate_request(&state, &headers).await {
        Ok(value) => value,
        Err(status) => return status.into_response(),
    };
    match state.business.list_establishments(identity, tenant).await {
        Ok(items) => (StatusCode::OK, Json(items)).into_response(),
        Err(error) => business_error(error),
    }
}
async fn create_establishment(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(request): Json<CreateEstablishmentRequest>,
) -> impl IntoResponse {
    let (identity, tenant) = match authenticate_request(&state, &headers).await {
        Ok(value) => value,
        Err(status) => return status.into_response(),
    };
    match state
        .business
        .create_establishment(
            identity,
            tenant,
            request.organization_id,
            request.branch_id,
            request.display_name,
        )
        .await
    {
        Ok(item) => (StatusCode::CREATED, Json(item)).into_response(),
        Err(error) => business_error(error),
    }
}

async fn authenticate_request(
    state: &ApiState,
    headers: &HeaderMap,
) -> Result<(Uuid, Uuid), StatusCode> {
    let token = bearer_token(headers)?;
    let tenant = headers
        .get("x-tenant-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    let identity = state
        .auth
        .authenticate_bearer(token)
        .await
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    Ok((identity.identity_id, tenant))
}

fn session_response(session: AuthSession) -> AuthResponse {
    AuthResponse {
        status: "authenticated",
        identity_id: Some(session.identity_id),
        session_id: Some(session.session_id),
        access_token: Some(session.access_token),
        refresh_token: Some(session.refresh_token),
        access_expires_at: u64::try_from(session.access_expires_at_unix).ok(),
        refresh_expires_at: u64::try_from(session.refresh_expires_at_unix).ok(),
        challenge_token: None,
    }
}
pub(crate) fn authentication_error_status(error: &AuthenticationFailure) -> StatusCode {
    match error {
        AuthenticationFailure::InvalidInput => StatusCode::BAD_REQUEST,
        AuthenticationFailure::RateLimited | AuthenticationFailure::TemporarilyLocked => {
            StatusCode::TOO_MANY_REQUESTS
        }
        AuthenticationFailure::InvalidCredentials
        | AuthenticationFailure::InvalidAccessToken
        | AuthenticationFailure::InvalidRefreshToken
        | AuthenticationFailure::RefreshReuseDetected
        | AuthenticationFailure::InvalidRecoveryToken
        | AuthenticationFailure::InvalidVerificationToken
        | AuthenticationFailure::InvalidChallenge
        | AuthenticationFailure::InvalidMfaFactor => StatusCode::UNAUTHORIZED,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn auth_error(error: AuthenticationFailure) -> axum::response::Response {
    let status = authentication_error_status(&error);
    (status, Json(serde_json::json!({"error":error.to_string()}))).into_response()
}
fn business_error(error: BusinessError) -> axum::response::Response {
    let status = match error {
        BusinessError::Forbidden => StatusCode::FORBIDDEN,
        BusinessError::InvalidInput => StatusCode::BAD_REQUEST,
        BusinessError::OrganizationUnavailable => StatusCode::NOT_FOUND,
        BusinessError::Storage => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(serde_json::json!({"error":error.to_string()}))).into_response()
}
