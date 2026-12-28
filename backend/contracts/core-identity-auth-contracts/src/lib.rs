//! Public CORE identity and authentication boundary. No persistence or crypto types cross it.
use std::{future::Future, pin::Pin};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod grpc;

#[derive(Clone)]
pub struct GrpcIdentityAuthentication {
    client: grpc::IdentityAuthenticationClient,
}
impl GrpcIdentityAuthentication {
    pub fn connect_lazy(endpoint: &str) -> Result<Self, tonic::transport::Error> {
        let client = grpc::IdentityAuthenticationClient::connect_lazy(endpoint.to_owned())?;
        Ok(Self { client })
    }
    pub async fn connect(endpoint: &str) -> Result<Self, tonic::transport::Error> {
        let client = grpc::IdentityAuthenticationClient::connect(endpoint.to_owned()).await?;
        Ok(Self { client })
    }
    pub async fn connect_with_tls(
        endpoint: &str,
        tls: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error> {
        let client =
            grpc::IdentityAuthenticationClient::connect_with_tls(endpoint.to_owned(), tls).await?;
        Ok(Self { client })
    }
    pub fn connect_with_tls_lazy(
        endpoint: &str,
        tls: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error> {
        let client =
            grpc::IdentityAuthenticationClient::connect_with_tls_lazy(endpoint.to_owned(), tls)?;
        Ok(Self { client })
    }
    async fn execute(
        &self,
        operation: grpc::execute_request::Operation,
    ) -> Result<grpc::ExecuteResponse, AuthenticationFailure> {
        let response = self
            .client
            .execute(grpc::ExecuteRequest {
                operation: Some(operation),
            })
            .await
            .map_err(|_| AuthenticationFailure::Unavailable)?;
        if let Some(grpc::execute_response::Result::Failure(failure)) = &response.result {
            use grpc::authentication_failure_code::Code;
            return Err(match Code::try_from(failure.code) {
                Ok(Code::InvalidInput) => AuthenticationFailure::InvalidInput,
                Ok(Code::InvalidCredentials) => AuthenticationFailure::InvalidCredentials,
                Ok(Code::TemporarilyLocked) => AuthenticationFailure::TemporarilyLocked,
                Ok(Code::InvalidAccessToken) => AuthenticationFailure::InvalidAccessToken,
                Ok(Code::InvalidRefreshToken) => AuthenticationFailure::InvalidRefreshToken,
                Ok(Code::RefreshReuseDetected) => AuthenticationFailure::RefreshReuseDetected,
                Ok(Code::InvalidRecoveryToken) => AuthenticationFailure::InvalidRecoveryToken,
                Ok(Code::InvalidVerificationToken) => {
                    AuthenticationFailure::InvalidVerificationToken
                }
                Ok(Code::InvalidChallenge) => AuthenticationFailure::InvalidChallenge,
                Ok(Code::InvalidMfaFactor) => AuthenticationFailure::InvalidMfaFactor,
                Ok(Code::MfaNotEnabled) => AuthenticationFailure::MfaNotEnabled,
                Ok(Code::MfaAlreadyEnabled) => AuthenticationFailure::MfaAlreadyEnabled,
                Ok(Code::MfaEnrollmentNotFound) => AuthenticationFailure::MfaEnrollmentNotFound,
                Ok(Code::RateLimited) => AuthenticationFailure::RateLimited,
                Ok(Code::InvalidConfiguration) => AuthenticationFailure::InvalidConfiguration,
                Ok(Code::Cryptography) => AuthenticationFailure::Cryptography,
                Ok(Code::Storage) => AuthenticationFailure::Storage,
                Ok(Code::Unavailable) | Ok(Code::Unspecified) | Err(_) => {
                    AuthenticationFailure::Unavailable
                }
            });
        }
        Ok(response)
    }
}

fn session_from_grpc(value: grpc::SessionResult) -> Result<AuthSession, AuthenticationFailure> {
    Ok(AuthSession {
        identity_id: Uuid::parse_str(&value.identity_id)
            .map_err(|_| AuthenticationFailure::Unavailable)?,
        session_id: Uuid::parse_str(&value.session_id)
            .map_err(|_| AuthenticationFailure::Unavailable)?,
        access_token: value.access_token,
        refresh_token: value.refresh_token,
        access_expires_at_unix: value.access_expires_at_unix,
        refresh_expires_at_unix: value.refresh_expires_at_unix,
    })
}

impl IdentityAuthentication for GrpcIdentityAuthentication {
    fn register<'a>(
        &'a self,
        email: &'a str,
        display_name: Option<&'a str>,
        password: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>> {
        Box::pin(async move {
            use grpc::execute_request::Operation as O;
            match self
                .execute(O::Register(grpc::RegisterRequest {
                    email: email.into(),
                    display_name: display_name.map(str::to_owned),
                    password: password.into(),
                }))
                .await?
                .result
            {
                Some(grpc::execute_response::Result::Completed(_)) => Ok(()),
                _ => Err(AuthenticationFailure::Unavailable),
            }
        })
    }
    fn login<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> ContractFuture<'a, Result<LoginOutcome, AuthenticationFailure>> {
        Box::pin(async move {
            use grpc::{execute_request::Operation as O, execute_response::Result as R};
            match self
                .execute(O::Login(grpc::LoginRequest {
                    email: email.into(),
                    password: password.into(),
                }))
                .await?
                .result
            {
                Some(R::Login(value)) => match value.outcome {
                    Some(grpc::login_result::Outcome::Authenticated(session)) => {
                        Ok(LoginOutcome::Authenticated(session_from_grpc(session)?))
                    }
                    Some(grpc::login_result::Outcome::ChallengeToken(challenge_token)) => {
                        Ok(LoginOutcome::MfaRequired { challenge_token })
                    }
                    None => Err(AuthenticationFailure::Unavailable),
                },
                _ => Err(AuthenticationFailure::Unavailable),
            }
        })
    }
    fn verify_email<'a>(
        &'a self,
        token: &'a str,
    ) -> ContractFuture<'a, Result<Uuid, AuthenticationFailure>> {
        Box::pin(async move {
            identity_result(
                self.execute(grpc::execute_request::Operation::VerifyEmail(
                    grpc::VerifyEmailRequest {
                        token: token.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn request_recovery<'a>(
        &'a self,
        email: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>> {
        Box::pin(async move {
            completed(
                self.execute(grpc::execute_request::Operation::RequestRecovery(
                    grpc::RequestRecoveryRequest {
                        email: email.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn complete_recovery<'a>(
        &'a self,
        token: &'a str,
        new_password: &'a str,
    ) -> ContractFuture<'a, Result<Uuid, AuthenticationFailure>> {
        Box::pin(async move {
            identity_result(
                self.execute(grpc::execute_request::Operation::CompleteRecovery(
                    grpc::CompleteRecoveryRequest {
                        token: token.into(),
                        new_password: new_password.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn refresh_session<'a>(
        &'a self,
        refresh_token: &'a str,
    ) -> ContractFuture<'a, Result<AuthSession, AuthenticationFailure>> {
        Box::pin(async move {
            session_result(
                self.execute(grpc::execute_request::Operation::RefreshSession(
                    grpc::RefreshSessionRequest {
                        refresh_token: refresh_token.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn verify_mfa_challenge<'a>(
        &'a self,
        challenge_token: &'a str,
        factor: &'a str,
    ) -> ContractFuture<'a, Result<AuthSession, AuthenticationFailure>> {
        Box::pin(async move {
            session_result(
                self.execute(grpc::execute_request::Operation::VerifyMfaChallenge(
                    grpc::VerifyMfaChallengeRequest {
                        challenge_token: challenge_token.into(),
                        factor: factor.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn resend_verification<'a>(
        &'a self,
        email: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>> {
        Box::pin(async move {
            completed(
                self.execute(grpc::execute_request::Operation::ResendVerification(
                    grpc::ResendVerificationRequest {
                        email: email.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn begin_totp_enrollment<'a>(
        &'a self,
        access_token: &'a str,
        current_password: &'a str,
    ) -> ContractFuture<'a, Result<String, AuthenticationFailure>> {
        Box::pin(async move {
            text_result(
                self.execute(grpc::execute_request::Operation::BeginTotpEnrollment(
                    grpc::BeginTotpEnrollmentRequest {
                        access_token: access_token.into(),
                        current_password: current_password.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn confirm_totp_enrollment<'a>(
        &'a self,
        access_token: &'a str,
        current_password: &'a str,
        code: &'a str,
    ) -> ContractFuture<'a, Result<Vec<String>, AuthenticationFailure>> {
        Box::pin(async move {
            match self
                .execute(grpc::execute_request::Operation::ConfirmTotpEnrollment(
                    grpc::ConfirmTotpEnrollmentRequest {
                        access_token: access_token.into(),
                        current_password: current_password.into(),
                        code: code.into(),
                    },
                ))
                .await?
                .result
            {
                Some(grpc::execute_response::Result::TextList(value)) => Ok(value.values),
                _ => Err(AuthenticationFailure::Unavailable),
            }
        })
    }
    fn disable_totp<'a>(
        &'a self,
        access_token: &'a str,
        current_password: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>> {
        Box::pin(async move {
            completed(
                self.execute(grpc::execute_request::Operation::DisableTotp(
                    grpc::DisableTotpRequest {
                        access_token: access_token.into(),
                        current_password: current_password.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn logout<'a>(
        &'a self,
        access_token: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>> {
        Box::pin(async move {
            completed(
                self.execute(grpc::execute_request::Operation::Logout(
                    grpc::LogoutRequest {
                        access_token: access_token.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn logout_all<'a>(
        &'a self,
        access_token: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>> {
        Box::pin(async move {
            completed(
                self.execute(grpc::execute_request::Operation::LogoutAll(
                    grpc::LogoutAllRequest {
                        access_token: access_token.into(),
                    },
                ))
                .await?,
            )
        })
    }
    fn authenticate_bearer<'a>(
        &'a self,
        bearer_token: &'a str,
    ) -> ContractFuture<'a, Result<AuthenticatedIdentity, AuthenticationFailure>> {
        Box::pin(async move {
            let response = self
                .execute(grpc::execute_request::Operation::AuthenticateBearer(
                    grpc::AuthenticateBearerRequest {
                        bearer_token: bearer_token.into(),
                    },
                ))
                .await?;
            match response.result {
                Some(grpc::execute_response::Result::Authenticated(value)) => {
                    Ok(AuthenticatedIdentity {
                        identity_id: Uuid::parse_str(&value.identity_id)
                            .map_err(|_| AuthenticationFailure::Unavailable)?,
                    })
                }
                _ => Err(AuthenticationFailure::Unavailable),
            }
        })
    }
}

fn completed(response: grpc::ExecuteResponse) -> Result<(), AuthenticationFailure> {
    match response.result {
        Some(grpc::execute_response::Result::Completed(_)) => Ok(()),
        _ => Err(AuthenticationFailure::Unavailable),
    }
}
fn identity_result(response: grpc::ExecuteResponse) -> Result<Uuid, AuthenticationFailure> {
    match response.result {
        Some(grpc::execute_response::Result::Identity(value)) => {
            Uuid::parse_str(&value.identity_id).map_err(|_| AuthenticationFailure::Unavailable)
        }
        _ => Err(AuthenticationFailure::Unavailable),
    }
}
fn session_result(response: grpc::ExecuteResponse) -> Result<AuthSession, AuthenticationFailure> {
    match response.result {
        Some(grpc::execute_response::Result::Session(value)) => session_from_grpc(value),
        _ => Err(AuthenticationFailure::Unavailable),
    }
}
fn text_result(response: grpc::ExecuteResponse) -> Result<String, AuthenticationFailure> {
    match response.result {
        Some(grpc::execute_response::Result::Text(value)) => Ok(value.value),
        _ => Err(AuthenticationFailure::Unavailable),
    }
}

pub type ContractFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AuthenticatedIdentity {
    /// Stable identity reference; session and credential internals remain CORE-owned.
    pub identity_id: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthSession {
    pub identity_id: Uuid,
    pub session_id: Uuid,
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at_unix: i64,
    pub refresh_expires_at_unix: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginOutcome {
    Authenticated(AuthSession),
    MfaRequired { challenge_token: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthenticationFailure {
    InvalidInput,
    InvalidCredentials,
    TemporarilyLocked,
    InvalidAccessToken,
    InvalidRefreshToken,
    RefreshReuseDetected,
    InvalidRecoveryToken,
    InvalidVerificationToken,
    InvalidChallenge,
    InvalidMfaFactor,
    MfaNotEnabled,
    MfaAlreadyEnabled,
    MfaEnrollmentNotFound,
    RateLimited,
    InvalidConfiguration,
    Cryptography,
    Storage,
    Unavailable,
}

impl std::fmt::Display for AuthenticationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidInput => "authentication input is invalid",
            Self::InvalidCredentials => "email or password is invalid",
            Self::TemporarilyLocked => "authentication is temporarily unavailable",
            Self::InvalidAccessToken => "access token is invalid or expired",
            Self::InvalidRefreshToken => "refresh token is invalid or expired",
            Self::RefreshReuseDetected => "refresh token reuse detected; sessions were revoked",
            Self::InvalidRecoveryToken => "recovery token is invalid or expired",
            Self::InvalidVerificationToken => "verification token is invalid or expired",
            Self::InvalidChallenge => "MFA challenge is invalid or expired",
            Self::InvalidMfaFactor => "MFA factor is invalid",
            Self::MfaNotEnabled => "MFA is not enabled for this identity",
            Self::MfaAlreadyEnabled => "MFA is already enabled",
            Self::MfaEnrollmentNotFound => "MFA enrollment was not found",
            Self::RateLimited => "too many authentication attempts",
            Self::InvalidConfiguration => "authentication service configuration is invalid",
            Self::Cryptography => "authentication cryptographic operation failed",
            Self::Storage => "authentication persistence operation failed",
            Self::Unavailable => "CORE identity service unavailable",
        })
    }
}

impl std::error::Error for AuthenticationFailure {}

/// Public CORE port. Implemented by CORE and consumed through this contract only.
pub trait IdentityAuthentication: Send + Sync {
    fn register<'a>(
        &'a self,
        email: &'a str,
        display_name: Option<&'a str>,
        password: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>>;
    fn login<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> ContractFuture<'a, Result<LoginOutcome, AuthenticationFailure>>;
    fn verify_email<'a>(
        &'a self,
        token: &'a str,
    ) -> ContractFuture<'a, Result<Uuid, AuthenticationFailure>>;
    fn request_recovery<'a>(
        &'a self,
        email: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>>;
    fn complete_recovery<'a>(
        &'a self,
        token: &'a str,
        new_password: &'a str,
    ) -> ContractFuture<'a, Result<Uuid, AuthenticationFailure>>;
    fn refresh_session<'a>(
        &'a self,
        refresh_token: &'a str,
    ) -> ContractFuture<'a, Result<AuthSession, AuthenticationFailure>>;
    fn verify_mfa_challenge<'a>(
        &'a self,
        challenge_token: &'a str,
        factor: &'a str,
    ) -> ContractFuture<'a, Result<AuthSession, AuthenticationFailure>>;
    fn resend_verification<'a>(
        &'a self,
        email: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>>;
    fn begin_totp_enrollment<'a>(
        &'a self,
        access_token: &'a str,
        current_password: &'a str,
    ) -> ContractFuture<'a, Result<String, AuthenticationFailure>>;
    fn confirm_totp_enrollment<'a>(
        &'a self,
        access_token: &'a str,
        current_password: &'a str,
        code: &'a str,
    ) -> ContractFuture<'a, Result<Vec<String>, AuthenticationFailure>>;
    fn disable_totp<'a>(
        &'a self,
        access_token: &'a str,
        current_password: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>>;
    fn logout<'a>(
        &'a self,
        access_token: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>>;
    fn logout_all<'a>(
        &'a self,
        access_token: &'a str,
    ) -> ContractFuture<'a, Result<(), AuthenticationFailure>>;
    fn authenticate_bearer<'a>(
        &'a self,
        bearer_token: &'a str,
    ) -> ContractFuture<'a, Result<AuthenticatedIdentity, AuthenticationFailure>>;
}
