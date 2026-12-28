use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tonic::codegen::{Body, Service, StdError, http};

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

#[derive(Clone, PartialEq, prost::Message)]
pub struct ExecuteRequest {
    #[prost(
        oneof = "execute_request::Operation",
        tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14"
    )]
    pub operation: Option<execute_request::Operation>,
}
pub mod execute_request {
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Operation {
        #[prost(message, tag = "1")]
        Register(super::RegisterRequest),
        #[prost(message, tag = "2")]
        Login(super::LoginRequest),
        #[prost(message, tag = "3")]
        VerifyEmail(super::VerifyEmailRequest),
        #[prost(message, tag = "4")]
        RequestRecovery(super::RequestRecoveryRequest),
        #[prost(message, tag = "5")]
        CompleteRecovery(super::CompleteRecoveryRequest),
        #[prost(message, tag = "6")]
        RefreshSession(super::RefreshSessionRequest),
        #[prost(message, tag = "7")]
        VerifyMfaChallenge(super::VerifyMfaChallengeRequest),
        #[prost(message, tag = "8")]
        ResendVerification(super::ResendVerificationRequest),
        #[prost(message, tag = "9")]
        BeginTotpEnrollment(super::BeginTotpEnrollmentRequest),
        #[prost(message, tag = "10")]
        ConfirmTotpEnrollment(super::ConfirmTotpEnrollmentRequest),
        #[prost(message, tag = "11")]
        DisableTotp(super::DisableTotpRequest),
        #[prost(message, tag = "12")]
        Logout(super::LogoutRequest),
        #[prost(message, tag = "13")]
        LogoutAll(super::LogoutAllRequest),
        #[prost(message, tag = "14")]
        AuthenticateBearer(super::AuthenticateBearerRequest),
    }
}
macro_rules! request_message { ($name:ident { $($field:ident = $tag:literal),* $(,)? }) => { #[derive(Clone, PartialEq, prost::Message)] pub struct $name { $(#[prost(string, tag = $tag)] pub $field: String),* } }; }
#[derive(Clone, PartialEq, prost::Message)]
pub struct RegisterRequest {
    #[prost(string, tag = "1")]
    pub email: String,
    #[prost(string, optional, tag = "2")]
    pub display_name: Option<String>,
    #[prost(string, tag = "3")]
    pub password: String,
}
request_message!(LoginRequest { email = "1", password = "2" });
request_message!(VerifyEmailRequest { token = "1" });
request_message!(RequestRecoveryRequest { email = "1" });
request_message!(CompleteRecoveryRequest { token = "1", new_password = "2" });
request_message!(RefreshSessionRequest { refresh_token = "1" });
request_message!(VerifyMfaChallengeRequest { challenge_token = "1", factor = "2" });
request_message!(ResendVerificationRequest { email = "1" });
request_message!(BeginTotpEnrollmentRequest { access_token = "1", current_password = "2" });
request_message!(ConfirmTotpEnrollmentRequest { access_token = "1", current_password = "2", code = "3" });
request_message!(DisableTotpRequest { access_token = "1", current_password = "2" });
request_message!(LogoutRequest { access_token = "1" });
request_message!(LogoutAllRequest { access_token = "1" });
request_message!(AuthenticateBearerRequest { bearer_token = "1" });

#[derive(Clone, PartialEq, prost::Message)]
pub struct ExecuteResponse {
    #[prost(oneof = "execute_response::Result", tags = "1, 2, 3, 4, 5, 6, 7, 8")]
    pub result: Option<execute_response::Result>,
}
pub mod execute_response {
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Completed(super::Empty),
        #[prost(message, tag = "2")]
        Identity(super::IdentityResult),
        #[prost(message, tag = "3")]
        Session(super::SessionResult),
        #[prost(message, tag = "4")]
        Login(super::LoginResult),
        #[prost(message, tag = "5")]
        Text(super::TextResult),
        #[prost(message, tag = "6")]
        TextList(super::TextListResult),
        #[prost(message, tag = "7")]
        Authenticated(super::AuthenticatedIdentity),
        #[prost(message, tag = "8")]
        Failure(super::FailureResult),
    }
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct Empty {}
#[derive(Clone, PartialEq, prost::Message)]
pub struct IdentityResult {
    #[prost(string, tag = "1")]
    pub identity_id: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct SessionResult {
    #[prost(string, tag = "1")]
    pub identity_id: String,
    #[prost(string, tag = "2")]
    pub session_id: String,
    #[prost(string, tag = "3")]
    pub access_token: String,
    #[prost(string, tag = "4")]
    pub refresh_token: String,
    #[prost(int64, tag = "5")]
    pub access_expires_at_unix: i64,
    #[prost(int64, tag = "6")]
    pub refresh_expires_at_unix: i64,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct LoginResult {
    #[prost(oneof = "login_result::Outcome", tags = "1, 2")]
    pub outcome: Option<login_result::Outcome>,
}
pub mod login_result {
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Outcome {
        #[prost(message, tag = "1")]
        Authenticated(super::SessionResult),
        #[prost(string, tag = "2")]
        ChallengeToken(String),
    }
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct TextResult {
    #[prost(string, tag = "1")]
    pub value: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct TextListResult {
    #[prost(string, repeated, tag = "1")]
    pub values: Vec<String>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct AuthenticatedIdentity {
    #[prost(string, tag = "1")]
    pub identity_id: String,
    #[prost(string, tag = "2")]
    pub session_id: String,
    #[prost(int64, tag = "3")]
    pub authenticated_at_unix: i64,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct FailureResult {
    #[prost(enumeration = "authentication_failure_code::Code", tag = "1")]
    pub code: i32,
}
pub mod authentication_failure_code {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, prost::Enumeration)]
    #[repr(i32)]
    pub enum Code {
        Unspecified = 0,
        InvalidInput = 1,
        InvalidCredentials = 2,
        TemporarilyLocked = 3,
        InvalidAccessToken = 4,
        InvalidRefreshToken = 5,
        RefreshReuseDetected = 6,
        InvalidRecoveryToken = 7,
        InvalidVerificationToken = 8,
        InvalidChallenge = 9,
        InvalidMfaFactor = 10,
        MfaNotEnabled = 11,
        MfaAlreadyEnabled = 12,
        MfaEnrollmentNotFound = 13,
        RateLimited = 14,
        Unavailable = 15,
        InvalidConfiguration = 16,
        Cryptography = 17,
        Storage = 18,
    }
}

pub trait IdentityAuthenticationGrpc: Send + Sync + 'static {
    fn execute(
        &self,
        request: tonic::Request<ExecuteRequest>,
    ) -> BoxFuture<Result<tonic::Response<ExecuteResponse>, tonic::Status>>;
}

#[derive(Debug, Clone)]
pub struct IdentityAuthenticationClient {
    channel: tonic::transport::Channel,
}
impl IdentityAuthenticationClient {
    pub fn connect_lazy<D>(destination: D) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        Ok(Self {
            channel: tonic::transport::Endpoint::new(destination)?.connect_lazy(),
        })
    }
    pub async fn connect<D>(destination: D) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        Ok(Self {
            channel: tonic::transport::Endpoint::new(destination)?
                .connect()
                .await?,
        })
    }
    pub async fn connect_with_tls<D>(
        destination: D,
        tls_config: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        Ok(Self {
            channel: tonic::transport::Endpoint::new(destination)?
                .tls_config(tls_config)?
                .connect()
                .await?,
        })
    }
    pub fn connect_with_tls_lazy<D>(
        destination: D,
        tls_config: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        Ok(Self {
            channel: tonic::transport::Endpoint::new(destination)?
                .tls_config(tls_config)?
                .connect_lazy(),
        })
    }
    pub async fn execute(&self, request: ExecuteRequest) -> Result<ExecuteResponse, tonic::Status> {
        let mut grpc = tonic::client::Grpc::new(self.channel.clone());
        grpc.ready().await.map_err(|error| {
            tonic::Status::unavailable(format!("CORE identity service unavailable: {error}"))
        })?;
        let response = grpc
            .unary(
                tonic::Request::new(request),
                http::uri::PathAndQuery::from_static(
                    "/ensambria.core.identity_authentication.v2.IdentityAuthentication/Execute",
                ),
                tonic_prost::ProstCodec::default(),
            )
            .await?;
        Ok(response.into_inner())
    }
}

#[derive(Debug)]
pub struct IdentityAuthenticationServer<T> {
    inner: Arc<T>,
}
impl<T> IdentityAuthenticationServer<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }
}
impl<T> Clone for IdentityAuthenticationServer<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}
impl<T, B> Service<http::Request<B>> for IdentityAuthenticationServer<T>
where
    T: IdentityAuthenticationGrpc,
    B: Body + Send + 'static,
    B::Error: Into<StdError> + Send + 'static,
{
    type Response = http::Response<tonic::body::Body>;
    type Error = Infallible;
    type Future =
        Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send + 'static>>;
    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, request: http::Request<B>) -> Self::Future {
        if request.uri().path()
            != "/ensambria.core.identity_authentication.v2.IdentityAuthentication/Execute"
        {
            return Box::pin(async {
                Ok(http::Response::builder()
                    .status(200)
                    .body(tonic::body::Body::empty())
                    .expect("response builder is valid"))
            });
        }
        struct Method<T: IdentityAuthenticationGrpc>(Arc<T>);
        impl<T: IdentityAuthenticationGrpc> tonic::server::UnaryService<ExecuteRequest> for Method<T> {
            type Response = ExecuteResponse;
            type Future = BoxFuture<Result<tonic::Response<Self::Response>, tonic::Status>>;
            fn call(&mut self, request: tonic::Request<ExecuteRequest>) -> Self::Future {
                self.0.execute(request)
            }
        }
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut grpc = tonic::server::Grpc::new(tonic_prost::ProstCodec::default());
            Ok(grpc.unary(Method(inner), request).await)
        })
    }
}
impl<T: IdentityAuthenticationGrpc> tonic::server::NamedService
    for IdentityAuthenticationServer<T>
{
    const NAME: &'static str = "ensambria.core.identity_authentication.v2.IdentityAuthentication";
}
