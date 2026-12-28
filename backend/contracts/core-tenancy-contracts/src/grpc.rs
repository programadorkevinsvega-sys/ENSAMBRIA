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
pub struct CheckRequest {
    #[prost(oneof = "check_request::Operation", tags = "1, 2, 3")]
    pub operation: Option<check_request::Operation>,
}
pub mod check_request {
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Operation {
        #[prost(message, tag = "1")]
        Membership(super::RequireActiveMembershipRequest),
        #[prost(message, tag = "2")]
        Organization(super::RequireActiveOrganizationRequest),
        #[prost(message, tag = "3")]
        Branch(super::RequireActiveBranchRequest),
    }
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct RequireActiveMembershipRequest {
    #[prost(string, tag = "1")]
    pub identity_id: String,
    #[prost(string, tag = "2")]
    pub tenant_id: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct RequireActiveOrganizationRequest {
    #[prost(string, tag = "1")]
    pub tenant_id: String,
    #[prost(string, tag = "2")]
    pub organization_id: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct RequireActiveBranchRequest {
    #[prost(string, tag = "1")]
    pub tenant_id: String,
    #[prost(string, tag = "2")]
    pub organization_id: String,
    #[prost(string, tag = "3")]
    pub branch_id: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct CheckResponse {
    #[prost(oneof = "check_response::Value", tags = "1, 2, 3")]
    pub value: Option<check_response::Value>,
}
pub mod check_response {
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Value {
        #[prost(message, tag = "1")]
        Membership(super::ActiveTenantMembership),
        #[prost(message, tag = "2")]
        Organization(super::ActiveOrganization),
        #[prost(message, tag = "3")]
        Branch(super::ActiveBranch),
    }
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct ActiveTenantMembership {
    #[prost(string, tag = "1")]
    pub membership_id: String,
    #[prost(string, tag = "2")]
    pub tenant_id: String,
    #[prost(string, tag = "3")]
    pub identity_id: String,
    #[prost(string, repeated, tag = "4")]
    pub role_codes: Vec<String>,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct ActiveOrganization {
    #[prost(string, tag = "1")]
    pub organization_id: String,
    #[prost(string, tag = "2")]
    pub tenant_id: String,
}
#[derive(Clone, PartialEq, prost::Message)]
pub struct ActiveBranch {
    #[prost(string, tag = "1")]
    pub branch_id: String,
    #[prost(string, tag = "2")]
    pub tenant_id: String,
    #[prost(string, tag = "3")]
    pub organization_id: String,
}

pub trait TenancyAccessGrpc: Send + Sync + 'static {
    fn check(
        &self,
        request: tonic::Request<CheckRequest>,
    ) -> BoxFuture<Result<tonic::Response<CheckResponse>, tonic::Status>>;
}
#[derive(Debug, Clone)]
pub struct TenancyAccessClient {
    channel: tonic::transport::Channel,
}
impl TenancyAccessClient {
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
        tls: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        Ok(Self {
            channel: tonic::transport::Endpoint::new(destination)?
                .tls_config(tls)?
                .connect()
                .await?,
        })
    }
    pub fn connect_with_tls_lazy<D>(
        destination: D,
        tls: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error>
    where
        D: TryInto<tonic::transport::Endpoint>,
        D::Error: Into<StdError>,
    {
        Ok(Self {
            channel: tonic::transport::Endpoint::new(destination)?
                .tls_config(tls)?
                .connect_lazy(),
        })
    }
    pub async fn check(&self, request: CheckRequest) -> Result<CheckResponse, tonic::Status> {
        let mut grpc = tonic::client::Grpc::new(self.channel.clone());
        grpc.ready().await.map_err(|error| {
            tonic::Status::unavailable(format!("CORE tenancy service unavailable: {error}"))
        })?;
        Ok(grpc
            .unary(
                tonic::Request::new(request),
                http::uri::PathAndQuery::from_static(
                    "/ensambria.core.tenancy.v2.TenancyAccess/Check",
                ),
                tonic_prost::ProstCodec::default(),
            )
            .await?
            .into_inner())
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
    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, request: http::Request<B>) -> Self::Future {
        if request.uri().path() != "/ensambria.core.tenancy.v2.TenancyAccess/Check" {
            return Box::pin(async {
                Ok(http::Response::builder()
                    .status(200)
                    .body(tonic::body::Body::empty())
                    .expect("response builder is valid"))
            });
        }
        struct Method<T: TenancyAccessGrpc>(Arc<T>);
        impl<T: TenancyAccessGrpc> tonic::server::UnaryService<CheckRequest> for Method<T> {
            type Response = CheckResponse;
            type Future = BoxFuture<Result<tonic::Response<Self::Response>, tonic::Status>>;
            fn call(&mut self, request: tonic::Request<CheckRequest>) -> Self::Future {
                self.0.check(request)
            }
        }
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut grpc = tonic::server::Grpc::new(tonic_prost::ProstCodec::default());
            Ok(grpc.unary(Method(inner), request).await)
        })
    }
}
impl<T: TenancyAccessGrpc> tonic::server::NamedService for TenancyAccessServer<T> {
    const NAME: &'static str = "ensambria.core.tenancy.v2.TenancyAccess";
}
