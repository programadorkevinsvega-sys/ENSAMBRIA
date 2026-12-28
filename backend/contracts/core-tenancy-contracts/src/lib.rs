//! Public CORE tenancy boundary. IDs are opaque references owned by CORE.
use std::{future::Future, pin::Pin};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod grpc;

#[derive(Clone)]
pub struct GrpcTenancyAccess {
    client: grpc::TenancyAccessClient,
}
impl GrpcTenancyAccess {
    pub fn connect_lazy(endpoint: &str) -> Result<Self, tonic::transport::Error> {
        Ok(Self {
            client: grpc::TenancyAccessClient::connect_lazy(endpoint.to_owned())?,
        })
    }
    pub async fn connect(endpoint: &str) -> Result<Self, tonic::transport::Error> {
        Ok(Self {
            client: grpc::TenancyAccessClient::connect(endpoint.to_owned()).await?,
        })
    }
    pub async fn connect_with_tls(
        endpoint: &str,
        tls: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error> {
        Ok(Self {
            client: grpc::TenancyAccessClient::connect_with_tls(endpoint.to_owned(), tls).await?,
        })
    }
    pub fn connect_with_tls_lazy(
        endpoint: &str,
        tls: tonic::transport::ClientTlsConfig,
    ) -> Result<Self, tonic::transport::Error> {
        Ok(Self {
            client: grpc::TenancyAccessClient::connect_with_tls_lazy(endpoint.to_owned(), tls)?,
        })
    }
    async fn check(
        &self,
        operation: grpc::check_request::Operation,
    ) -> Result<grpc::CheckResponse, TenancyFailure> {
        self.client
            .check(grpc::CheckRequest {
                operation: Some(operation),
            })
            .await
            .map_err(|status| match status.code() {
                tonic::Code::NotFound => TenancyFailure::NotFound,
                tonic::Code::PermissionDenied | tonic::Code::Unauthenticated => {
                    TenancyFailure::Forbidden
                }
                _ => TenancyFailure::Unavailable,
            })
    }
}

impl TenancyAccess for GrpcTenancyAccess {
    fn require_active_membership<'a>(
        &'a self,
        identity_id: Uuid,
        tenant_id: Uuid,
    ) -> ContractFuture<'a, Result<ActiveTenantMembership, TenancyFailure>> {
        Box::pin(async move {
            match self
                .check(grpc::check_request::Operation::Membership(
                    grpc::RequireActiveMembershipRequest {
                        identity_id: identity_id.to_string(),
                        tenant_id: tenant_id.to_string(),
                    },
                ))
                .await?
                .value
            {
                Some(grpc::check_response::Value::Membership(value)) => {
                    Ok(ActiveTenantMembership {
                        membership_id: Uuid::parse_str(&value.membership_id)
                            .map_err(|_| TenancyFailure::Unavailable)?,
                        tenant_id: Uuid::parse_str(&value.tenant_id)
                            .map_err(|_| TenancyFailure::Unavailable)?,
                        identity_id: Uuid::parse_str(&value.identity_id)
                            .map_err(|_| TenancyFailure::Unavailable)?,
                        role_codes: value.role_codes,
                    })
                }
                _ => Err(TenancyFailure::Unavailable),
            }
        })
    }
    fn require_active_organization<'a>(
        &'a self,
        tenant_id: Uuid,
        organization_id: Uuid,
    ) -> ContractFuture<'a, Result<ActiveOrganization, TenancyFailure>> {
        Box::pin(async move {
            match self
                .check(grpc::check_request::Operation::Organization(
                    grpc::RequireActiveOrganizationRequest {
                        tenant_id: tenant_id.to_string(),
                        organization_id: organization_id.to_string(),
                    },
                ))
                .await?
                .value
            {
                Some(grpc::check_response::Value::Organization(value)) => Ok(ActiveOrganization {
                    organization_id: Uuid::parse_str(&value.organization_id)
                        .map_err(|_| TenancyFailure::Unavailable)?,
                    tenant_id: Uuid::parse_str(&value.tenant_id)
                        .map_err(|_| TenancyFailure::Unavailable)?,
                }),
                _ => Err(TenancyFailure::Unavailable),
            }
        })
    }
    fn require_active_branch<'a>(
        &'a self,
        tenant_id: Uuid,
        organization_id: Uuid,
        branch_id: Uuid,
    ) -> ContractFuture<'a, Result<ActiveBranch, TenancyFailure>> {
        Box::pin(async move {
            match self
                .check(grpc::check_request::Operation::Branch(
                    grpc::RequireActiveBranchRequest {
                        tenant_id: tenant_id.to_string(),
                        organization_id: organization_id.to_string(),
                        branch_id: branch_id.to_string(),
                    },
                ))
                .await?
                .value
            {
                Some(grpc::check_response::Value::Branch(value)) => Ok(ActiveBranch {
                    branch_id: Uuid::parse_str(&value.branch_id)
                        .map_err(|_| TenancyFailure::Unavailable)?,
                    tenant_id: Uuid::parse_str(&value.tenant_id)
                        .map_err(|_| TenancyFailure::Unavailable)?,
                    organization_id: Uuid::parse_str(&value.organization_id)
                        .map_err(|_| TenancyFailure::Unavailable)?,
                }),
                _ => Err(TenancyFailure::Unavailable),
            }
        })
    }
}

pub type ContractFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ActiveTenantMembership {
    pub membership_id: Uuid,
    pub tenant_id: Uuid,
    pub identity_id: Uuid,
    pub role_codes: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ActiveOrganization {
    pub organization_id: Uuid,
    pub tenant_id: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ActiveBranch {
    pub branch_id: Uuid,
    pub tenant_id: Uuid,
    pub organization_id: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TenancyFailure {
    NotFound,
    Forbidden,
    Unavailable,
}

/// Implemented by CORE. BUSINESS must not query CORE tables or receive its pool.
pub trait TenancyAccess: Send + Sync {
    fn require_active_membership<'a>(
        &'a self,
        identity_id: Uuid,
        tenant_id: Uuid,
    ) -> ContractFuture<'a, Result<ActiveTenantMembership, TenancyFailure>>;

    fn require_active_organization<'a>(
        &'a self,
        tenant_id: Uuid,
        organization_id: Uuid,
    ) -> ContractFuture<'a, Result<ActiveOrganization, TenancyFailure>>;

    fn require_active_branch<'a>(
        &'a self,
        tenant_id: Uuid,
        organization_id: Uuid,
        branch_id: Uuid,
    ) -> ContractFuture<'a, Result<ActiveBranch, TenancyFailure>>;
}
