use ensambria_core_tenancy_contracts::{
    TenancyAccess, TenancyFailure,
    grpc::{
        ActiveTenantMembershipResponse, BoxFuture, RequireActiveMembershipRequest,
        TenancyAccessGrpc,
    },
};
use uuid::Uuid;

use crate::tenancy_access::CoreTenancyAccess;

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
    fn require_active_membership(
        &self,
        request: tonic::Request<RequireActiveMembershipRequest>,
    ) -> BoxFuture<Result<tonic::Response<ActiveTenantMembershipResponse>, tonic::Status>> {
        let access = self.access.clone();
        Box::pin(async move {
            let request = request.into_inner();
            let identity_id = Uuid::parse_str(&request.identity_id)
                .map_err(|_| tonic::Status::invalid_argument("identity_id is invalid"))?;
            let tenant_id = Uuid::parse_str(&request.tenant_id)
                .map_err(|_| tonic::Status::invalid_argument("tenant_id is invalid"))?;
            let membership = access
                .require_active_membership(identity_id, tenant_id)
                .await
                .map_err(map_tenancy_failure)?;
            Ok(tonic::Response::new(ActiveTenantMembershipResponse {
                membership_id: membership.membership_id.to_string(),
                tenant_id: membership.tenant_id.to_string(),
                identity_id: membership.identity_id.to_string(),
                role_codes: membership.role_codes,
            }))
        })
    }
}

fn map_tenancy_failure(failure: TenancyFailure) -> tonic::Status {
    match failure {
        TenancyFailure::NotFound => tonic::Status::not_found("tenancy reference not found"),
        TenancyFailure::Forbidden => tonic::Status::permission_denied("tenancy access denied"),
        TenancyFailure::Unavailable => tonic::Status::unavailable("tenancy access unavailable"),
    }
}
