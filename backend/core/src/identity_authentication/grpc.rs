use std::{sync::Arc, time::Duration};

use ensambria_core_identity_auth_contracts::grpc::{
    AuthenticateBearerRequest, AuthenticatedIdentityResponse, BoxFuture, IdentityAuthenticationGrpc,
};

use super::{
    production::authentication_service_from_env,
    service::{AuthenticationService, EmailDelivery},
};

pub struct CoreIdentityAuthenticationGrpc<D: EmailDelivery> {
    service: Arc<AuthenticationService<D>>,
}

impl<D: EmailDelivery> CoreIdentityAuthenticationGrpc<D> {
    pub fn new(service: AuthenticationService<D>) -> Self {
        Self {
            service: Arc::new(service),
        }
    }
}

impl IdentityAuthenticationGrpc
    for CoreIdentityAuthenticationGrpc<super::email_outbox::OutboxEmailDelivery>
{
    fn authenticate_bearer(
        &self,
        request: tonic::Request<AuthenticateBearerRequest>,
    ) -> BoxFuture<Result<tonic::Response<AuthenticatedIdentityResponse>, tonic::Status>> {
        let service = Arc::clone(&self.service);
        Box::pin(async move {
            let context = tokio::time::timeout(
                Duration::from_secs(3),
                service.authenticate_access_token_context(&request.into_inner().bearer_token),
            )
            .await
            .map_err(|_| tonic::Status::deadline_exceeded("identity authentication timed out"))?
            .map_err(|error| match error {
                super::service::AuthenticationError::InvalidAccessToken => {
                    tonic::Status::unauthenticated("invalid bearer token")
                }
                _ => tonic::Status::unavailable("identity authentication unavailable"),
            })?;
            Ok(tonic::Response::new(AuthenticatedIdentityResponse {
                identity_id: context.identity_id.to_string(),
                session_id: context.session_id.to_string(),
                authenticated_at_unix: context.authenticated_at_unix,
            }))
        })
    }
}

pub fn authentication_grpc_from_env(
    pool: sqlx::PgPool,
) -> Result<
    CoreIdentityAuthenticationGrpc<super::email_outbox::OutboxEmailDelivery>,
    super::production::ProductionAuthenticationConfigurationError,
> {
    Ok(CoreIdentityAuthenticationGrpc::new(
        authentication_service_from_env(pool)?,
    ))
}
