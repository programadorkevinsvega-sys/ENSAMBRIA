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
pub struct RequireActiveMembershipRequest {
    #[prost(string, tag = "1")]
    pub identity_id: String,
    #[prost(string, tag = "2")]
    pub tenant_id: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ActiveTenantMembershipResponse {
    #[prost(string, tag = "1")]
    pub membership_id: String,
    #[prost(string, tag = "2")]
    pub tenant_id: String,
    #[prost(string, tag = "3")]
    pub identity_id: String,
    #[prost(string, repeated, tag = "4")]
    pub role_codes: Vec<String>,
}

pub trait TenancyAccessGrpc: Send + Sync + 'static {
    fn require_active_membership(
        &self,
        request: tonic::Request<RequireActiveMembershipRequest>,
    ) -> BoxFuture<Result<tonic::Response<ActiveTenantMembershipResponse>, tonic::Status>>;
}

#[derive(Debug, Clone)]
pub struct TenancyAccessClient {
    inner: tonic::client::Grpc<tonic::transport::Channel>,
}

impl TenancyAccessClient {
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

    pub async fn require_active_membership(
        &mut self,
        request: RequireActiveMembershipRequest,
    ) -> Result<tonic::Response<ActiveTenantMembershipResponse>, tonic::Status> {
        self.inner.ready().await.map_err(|error| {
            tonic::Status::unknown(format!("CORE tenancy service unavailable: {error}"))
        })?;
        self.inner
            .unary(
                tonic::Request::new(request),
                http::uri::PathAndQuery::from_static(
                    "/ensambria.core.tenancy.v1.TenancyAccess/RequireActiveMembership",
                ),
                tonic_prost::ProstCodec::default(),
            )
            .await
    }
}

#[derive(Debug)]
pub struct TenancyAccessServer<T> {
    inner: Arc<T>,
}

impl<T> TenancyAccessServer<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }
}

impl<T> Clone for TenancyAccessServer<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T, B> Service<http::Request<B>> for TenancyAccessServer<T>
where
    T: TenancyAccessGrpc,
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
            "/ensambria.core.tenancy.v1.TenancyAccess/RequireActiveMembership" => {
                struct Method<T: TenancyAccessGrpc>(Arc<T>);
                impl<T: TenancyAccessGrpc>
                    tonic::server::UnaryService<RequireActiveMembershipRequest> for Method<T>
                {
                    type Response = ActiveTenantMembershipResponse;
                    type Future = BoxFuture<Result<tonic::Response<Self::Response>, tonic::Status>>;

                    fn call(
                        &mut self,
                        request: tonic::Request<RequireActiveMembershipRequest>,
                    ) -> Self::Future {
                        self.0.require_active_membership(request)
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

impl<T: TenancyAccessGrpc> tonic::server::NamedService for TenancyAccessServer<T> {
    const NAME: &'static str = "ensambria.core.tenancy.v1.TenancyAccess";
}
