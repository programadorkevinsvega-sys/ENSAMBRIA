use crate::tenancy_access::CoreTenancyAccess;
use ensambria_core_tenancy_contracts::{
    TenancyAccess, TenancyFailure,
    grpc::{self, BoxFuture, TenancyAccessGrpc, check_request::Operation, check_response::Value},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct CoreTenancyAccessGrpc {
    access: CoreTenancyAccess,
}
impl CoreTenancyAccessGrpc {
    pub fn new(access: CoreTenancyAccess) -> Self {
        Self { access }
    }
}
impl TenancyAccessGrpc for CoreTenancyAccessGrpc {
    fn check(
        &self,
        request: tonic::Request<grpc::CheckRequest>,
    ) -> BoxFuture<Result<tonic::Response<grpc::CheckResponse>, tonic::Status>> {
        let access = self.access.clone();
        Box::pin(async move {
            let operation = request
                .into_inner()
                .operation
                .ok_or_else(|| tonic::Status::invalid_argument("tenancy operation is required"))?;
            let value = match operation {
                Operation::Membership(value) => {
                    let identity_id = Uuid::parse_str(&value.identity_id)
                        .map_err(|_| tonic::Status::invalid_argument("identity_id is invalid"))?;
                    let tenant_id = Uuid::parse_str(&value.tenant_id)
                        .map_err(|_| tonic::Status::invalid_argument("tenant_id is invalid"))?;
                    let result = access
                        .require_active_membership(identity_id, tenant_id)
                        .await
                        .map_err(map_failure)?;
                    Value::Membership(grpc::ActiveTenantMembership {
                        membership_id: result.membership_id.to_string(),
                        tenant_id: result.tenant_id.to_string(),
                        identity_id: result.identity_id.to_string(),
                        role_codes: result.role_codes,
                    })
                }
                Operation::Organization(value) => {
                    let tenant_id = Uuid::parse_str(&value.tenant_id)
                        .map_err(|_| tonic::Status::invalid_argument("tenant_id is invalid"))?;
                    let organization_id =
                        Uuid::parse_str(&value.organization_id).map_err(|_| {
                            tonic::Status::invalid_argument("organization_id is invalid")
                        })?;
                    let result = access
                        .require_active_organization(tenant_id, organization_id)
                        .await
                        .map_err(map_failure)?;
                    Value::Organization(grpc::ActiveOrganization {
                        organization_id: result.organization_id.to_string(),
                        tenant_id: result.tenant_id.to_string(),
                    })
                }
                Operation::Branch(value) => {
                    let tenant_id = Uuid::parse_str(&value.tenant_id)
                        .map_err(|_| tonic::Status::invalid_argument("tenant_id is invalid"))?;
                    let organization_id =
                        Uuid::parse_str(&value.organization_id).map_err(|_| {
                            tonic::Status::invalid_argument("organization_id is invalid")
                        })?;
                    let branch_id = Uuid::parse_str(&value.branch_id)
                        .map_err(|_| tonic::Status::invalid_argument("branch_id is invalid"))?;
                    let result = access
                        .require_active_branch(tenant_id, organization_id, branch_id)
                        .await
                        .map_err(map_failure)?;
                    Value::Branch(grpc::ActiveBranch {
                        branch_id: result.branch_id.to_string(),
                        tenant_id: result.tenant_id.to_string(),
                        organization_id: result.organization_id.to_string(),
                    })
                }
            };
            Ok(tonic::Response::new(grpc::CheckResponse {
                value: Some(value),
            }))
        })
    }
}
fn map_failure(failure: TenancyFailure) -> tonic::Status {
    match failure {
        TenancyFailure::NotFound => tonic::Status::not_found("tenancy reference not found"),
        TenancyFailure::Forbidden => tonic::Status::permission_denied("tenancy access denied"),
        TenancyFailure::Unavailable => {
            tonic::Status::unavailable("CORE tenancy service unavailable")
        }
    }
}
