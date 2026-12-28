use super::{
    production::authentication_service_from_env,
    service::{AuthenticationService, EmailDelivery},
};
use ensambria_core_identity_auth_contracts::grpc::{
    self, BoxFuture, IdentityAuthenticationGrpc, execute_request::Operation,
    execute_response::Result as ResultKind, login_result::Outcome,
};
use std::{sync::Arc, time::Duration};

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
    fn execute(
        &self,
        request: tonic::Request<grpc::ExecuteRequest>,
    ) -> BoxFuture<Result<tonic::Response<grpc::ExecuteResponse>, tonic::Status>> {
        let service = Arc::clone(&self.service);
        Box::pin(async move {
            let request = request.into_inner().operation.ok_or_else(|| {
                tonic::Status::invalid_argument("authentication operation is required")
            })?;
            let result = tokio::time::timeout(Duration::from_secs(5), async {
                match request {
                    Operation::Register(value) => service
                        .register(&value.email, value.display_name.as_deref(), &value.password)
                        .await
                        .map(|()| ResultKind::Completed(grpc::Empty {})),
                    Operation::Login(value) => service
                        .login(&value.email, &value.password)
                        .await
                        .map(|outcome| {
                            ResultKind::Login(grpc::LoginResult {
                                outcome: Some(match outcome {
                                    super::service::LoginOutcome::Authenticated(session) => {
                                        Outcome::Authenticated(session_result(session))
                                    }
                                    super::service::LoginOutcome::MfaRequired {
                                        challenge_token,
                                    } => Outcome::ChallengeToken(challenge_token),
                                }),
                            })
                        }),
                    Operation::VerifyEmail(value) => {
                        service.verify_email(&value.token).await.map(|identity_id| {
                            ResultKind::Identity(grpc::IdentityResult {
                                identity_id: identity_id.to_string(),
                            })
                        })
                    }
                    Operation::RequestRecovery(value) => service
                        .request_recovery(&value.email)
                        .await
                        .map(|()| ResultKind::Completed(grpc::Empty {})),
                    Operation::CompleteRecovery(value) => service
                        .complete_recovery(&value.token, &value.new_password)
                        .await
                        .map(|identity_id| {
                            ResultKind::Identity(grpc::IdentityResult {
                                identity_id: identity_id.to_string(),
                            })
                        }),
                    Operation::RefreshSession(value) => service
                        .refresh_session(&value.refresh_token)
                        .await
                        .map(|session| ResultKind::Session(session_result(session))),
                    Operation::VerifyMfaChallenge(value) => service
                        .verify_mfa_challenge(&value.challenge_token, &value.factor)
                        .await
                        .map(|session| ResultKind::Session(session_result(session))),
                    Operation::ResendVerification(value) => service
                        .resend_verification(&value.email)
                        .await
                        .map(|()| ResultKind::Completed(grpc::Empty {})),
                    Operation::BeginTotpEnrollment(value) => service
                        .begin_totp_enrollment(&value.access_token, &value.current_password)
                        .await
                        .map(|uri| ResultKind::Text(grpc::TextResult { value: uri })),
                    Operation::ConfirmTotpEnrollment(value) => service
                        .confirm_totp_enrollment(
                            &value.access_token,
                            &value.current_password,
                            &value.code,
                        )
                        .await
                        .map(|values| ResultKind::TextList(grpc::TextListResult { values })),
                    Operation::DisableTotp(value) => service
                        .disable_totp(&value.access_token, &value.current_password)
                        .await
                        .map(|()| ResultKind::Completed(grpc::Empty {})),
                    Operation::Logout(value) => service
                        .logout(&value.access_token)
                        .await
                        .map(|()| ResultKind::Completed(grpc::Empty {})),
                    Operation::LogoutAll(value) => service
                        .logout_all(&value.access_token)
                        .await
                        .map(|()| ResultKind::Completed(grpc::Empty {})),
                    Operation::AuthenticateBearer(value) => service
                        .authenticate_access_token_context(&value.bearer_token)
                        .await
                        .map(|context| {
                            ResultKind::Authenticated(grpc::AuthenticatedIdentity {
                                identity_id: context.identity_id.to_string(),
                                session_id: context.session_id.to_string(),
                                authenticated_at_unix: context.authenticated_at_unix,
                            })
                        }),
                }
            })
            .await
            .map_err(|_| tonic::Status::deadline_exceeded("CORE identity operation timed out"))?;
            let response = match result {
                Ok(response) => response,
                Err(failure) => ResultKind::Failure(grpc::FailureResult {
                    code: authentication_failure_code(failure) as i32,
                }),
            };
            Ok(tonic::Response::new(grpc::ExecuteResponse {
                result: Some(response),
            }))
        })
    }
}

fn session_result(session: super::service::AuthSession) -> grpc::SessionResult {
    use std::time::UNIX_EPOCH;
    grpc::SessionResult {
        identity_id: session.identity_id.to_string(),
        session_id: session.session_id.to_string(),
        access_token: session.access_token,
        refresh_token: session.refresh_token,
        access_expires_at_unix: session
            .access_expires_at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs() as i64),
        refresh_expires_at_unix: session
            .refresh_expires_at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_secs() as i64),
    }
}
fn authentication_failure_code(
    failure: super::service::AuthenticationError,
) -> grpc::authentication_failure_code::Code {
    use grpc::authentication_failure_code::Code;
    match failure {
        super::service::AuthenticationError::InvalidInput => Code::InvalidInput,
        super::service::AuthenticationError::InvalidCredentials => Code::InvalidCredentials,
        super::service::AuthenticationError::TemporarilyLocked => Code::TemporarilyLocked,
        super::service::AuthenticationError::InvalidAccessToken => Code::InvalidAccessToken,
        super::service::AuthenticationError::InvalidRefreshToken => Code::InvalidRefreshToken,
        super::service::AuthenticationError::RefreshReuseDetected => Code::RefreshReuseDetected,
        super::service::AuthenticationError::InvalidRecoveryToken => Code::InvalidRecoveryToken,
        super::service::AuthenticationError::InvalidVerificationToken => {
            Code::InvalidVerificationToken
        }
        super::service::AuthenticationError::InvalidChallenge => Code::InvalidChallenge,
        super::service::AuthenticationError::InvalidMfaFactor => Code::InvalidMfaFactor,
        super::service::AuthenticationError::MfaNotEnabled => Code::MfaNotEnabled,
        super::service::AuthenticationError::MfaAlreadyEnabled => Code::MfaAlreadyEnabled,
        super::service::AuthenticationError::MfaEnrollmentNotFound => Code::MfaEnrollmentNotFound,
        super::service::AuthenticationError::RateLimited => Code::RateLimited,
        super::service::AuthenticationError::InvalidConfiguration => Code::InvalidConfiguration,
        super::service::AuthenticationError::Cryptography => Code::Cryptography,
        super::service::AuthenticationError::Storage => Code::Storage,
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
