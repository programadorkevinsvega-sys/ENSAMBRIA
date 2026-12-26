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
pub struct AuthenticateBearerRequest {
    #[prost(string, tag = "1")]
    pub bearer_token: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct AuthenticatedIdentityResponse {
    #[prost(string, tag = "1")]
    pub identity_id: String,
    #[prost(string, tag = "2")]
    pub session_id: String,
    #[prost(int64, tag = "3")]
    pub authenticated_at_unix: i64,
}

pub trait IdentityAuthenticationGrpc: Send + Sync + 'static {
    fn authenticate_bearer(
        &self,
        request: tonic::Request<AuthenticateBearerRequest>,
    ) -> BoxFuture<Result<tonic::Response<AuthenticatedIdentityResponse>, tonic::Status>>;
}

#[derive(Debug, Clone)]
pub struct IdentityAuthenticationClient {
    inner: tonic::client::Grpc<tonic::transport::Channel>,
}

impl IdentityAuthenticationClient {
    /// Development-only plaintext transport: connects without TLS. Production
    /// callers keep using [`Self::connect_with_tls`].
    pub async fn connect<D>(destination: D) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        let channel = tonic::transport::Endpoint::new(destination)?
            .connect()
            .await?;
        Ok(Self {
            inner: tonic::client::Grpc::new(channel),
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
        let channel = tonic::transport::Endpoint::new(destination)?
            .tls_config(tls_config)?
            .connect()
            .await?;
        Ok(Self {
            inner: tonic::client::Grpc::new(channel),
        })
    }

    pub async fn authenticate_bearer(
        &mut self,
        request: AuthenticateBearerRequest,
    ) -> Result<tonic::Response<AuthenticatedIdentityResponse>, tonic::Status> {
        self.inner.ready().await.map_err(|error| {
            tonic::Status::unknown(format!("CORE identity service unavailable: {error}"))
        })?;
        self.inner
            .unary(
                tonic::Request::new(request),
                http::uri::PathAndQuery::from_static(
                    "/ensambria.core.identity_authentication.v1.IdentityAuthentication/AuthenticateBearer",
                ),
                tonic_prost::ProstCodec::default(),
            )
            .await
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

    fn poll_ready(&mut self, _context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<B>) -> Self::Future {
        match request.uri().path() {
            "/ensambria.core.identity_authentication.v1.IdentityAuthentication/AuthenticateBearer" =>
            {
                struct Method<T: IdentityAuthenticationGrpc>(Arc<T>);
                impl<T: IdentityAuthenticationGrpc>
                    tonic::server::UnaryService<AuthenticateBearerRequest> for Method<T>
                {
                    type Response = AuthenticatedIdentityResponse;
                    type Future = BoxFuture<Result<tonic::Response<Self::Response>, tonic::Status>>;

                    fn call(
                        &mut self,
                        request: tonic::Request<AuthenticateBearerRequest>,
                    ) -> Self::Future {
                        self.0.authenticate_bearer(request)
                    }
                }
                let inner = Arc::clone(&self.inner);
                Box::pin(async move {
                    let mut grpc = tonic::server::Grpc::new(tonic_prost::ProstCodec::default());
                    Ok(grpc.unary(Method(inner), request).await)
                })
            }
            _ => Box::pin(async move {
                Ok(http::Response::builder()
                    .status(200)
                    .body(tonic::body::Body::empty())
                    .expect("empty gRPC response must be constructible"))
            }),
        }
    }
}

impl<T: IdentityAuthenticationGrpc> tonic::server::NamedService
    for IdentityAuthenticationServer<T>
{
    const NAME: &'static str = "ensambria.core.identity_authentication.v1.IdentityAuthentication";
}
