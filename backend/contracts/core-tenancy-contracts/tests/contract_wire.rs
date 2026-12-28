use ensambria_core_tenancy_contracts::grpc::{self, check_request::Operation};
use prost::Message;

#[test]
fn all_business_tenancy_checks_have_typed_wire_variants() {
    let operations = [
        Operation::Membership(grpc::RequireActiveMembershipRequest {
            identity_id: "01900000-0000-7000-8000-000000000001".into(),
            tenant_id: "01900000-0000-7000-8000-000000000002".into(),
        }),
        Operation::Organization(grpc::RequireActiveOrganizationRequest {
            tenant_id: "01900000-0000-7000-8000-000000000002".into(),
            organization_id: "01900000-0000-7000-8000-000000000003".into(),
        }),
        Operation::Branch(grpc::RequireActiveBranchRequest {
            tenant_id: "01900000-0000-7000-8000-000000000002".into(),
            organization_id: "01900000-0000-7000-8000-000000000003".into(),
            branch_id: "01900000-0000-7000-8000-000000000004".into(),
        }),
    ];
    assert_eq!(operations.len(), 3);
    for operation in operations {
        let request = grpc::CheckRequest {
            operation: Some(operation),
        };
        let decoded = grpc::CheckRequest::decode(request.encode_to_vec().as_slice())
            .expect("typed operation must round trip");
        assert!(decoded.operation.is_some());
    }
}
