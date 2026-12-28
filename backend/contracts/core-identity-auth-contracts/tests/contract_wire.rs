use ensambria_core_identity_auth_contracts::grpc::{self, execute_request::Operation};
use prost::Message;

#[test]
fn every_existing_authentication_operation_has_a_typed_wire_variant() {
    let operations = [
        Operation::Register(grpc::RegisterRequest {
            email: "a@example.test".into(),
            display_name: Some("A".into()),
            password: "secret".into(),
        }),
        Operation::Login(grpc::LoginRequest {
            email: "a@example.test".into(),
            password: "secret".into(),
        }),
        Operation::VerifyEmail(grpc::VerifyEmailRequest {
            token: "token".into(),
        }),
        Operation::RequestRecovery(grpc::RequestRecoveryRequest {
            email: "a@example.test".into(),
        }),
        Operation::CompleteRecovery(grpc::CompleteRecoveryRequest {
            token: "token".into(),
            new_password: "secret".into(),
        }),
        Operation::RefreshSession(grpc::RefreshSessionRequest {
            refresh_token: "token".into(),
        }),
        Operation::VerifyMfaChallenge(grpc::VerifyMfaChallengeRequest {
            challenge_token: "token".into(),
            factor: "123456".into(),
        }),
        Operation::ResendVerification(grpc::ResendVerificationRequest {
            email: "a@example.test".into(),
        }),
        Operation::BeginTotpEnrollment(grpc::BeginTotpEnrollmentRequest {
            access_token: "token".into(),
            current_password: "secret".into(),
        }),
        Operation::ConfirmTotpEnrollment(grpc::ConfirmTotpEnrollmentRequest {
            access_token: "token".into(),
            current_password: "secret".into(),
            code: "123456".into(),
        }),
        Operation::DisableTotp(grpc::DisableTotpRequest {
            access_token: "token".into(),
            current_password: "secret".into(),
        }),
        Operation::Logout(grpc::LogoutRequest {
            access_token: "token".into(),
        }),
        Operation::LogoutAll(grpc::LogoutAllRequest {
            access_token: "token".into(),
        }),
        Operation::AuthenticateBearer(grpc::AuthenticateBearerRequest {
            bearer_token: "token".into(),
        }),
    ];
    assert_eq!(operations.len(), 14);
    for operation in operations {
        let request = grpc::ExecuteRequest {
            operation: Some(operation),
        };
        let decoded = grpc::ExecuteRequest::decode(request.encode_to_vec().as_slice())
            .expect("typed operation must round trip");
        assert!(decoded.operation.is_some());
    }
}

#[test]
fn authentication_failures_keep_typed_error_codes_over_the_wire() {
    use grpc::{authentication_failure_code::Code, execute_response::Result};
    for code in [
        Code::InvalidInput,
        Code::InvalidCredentials,
        Code::TemporarilyLocked,
        Code::InvalidAccessToken,
        Code::InvalidRefreshToken,
        Code::RefreshReuseDetected,
        Code::InvalidRecoveryToken,
        Code::InvalidVerificationToken,
        Code::InvalidChallenge,
        Code::InvalidMfaFactor,
        Code::MfaNotEnabled,
        Code::MfaAlreadyEnabled,
        Code::MfaEnrollmentNotFound,
        Code::RateLimited,
        Code::Unavailable,
        Code::InvalidConfiguration,
        Code::Cryptography,
        Code::Storage,
    ] {
        let response = grpc::ExecuteResponse {
            result: Some(Result::Failure(grpc::FailureResult { code: code as i32 })),
        };
        let decoded = grpc::ExecuteResponse::decode(response.encode_to_vec().as_slice())
            .expect("typed failure must round trip");
        match decoded.result {
            Some(Result::Failure(failure)) => {
                assert_eq!(Code::try_from(failure.code), Ok(code));
            }
            _ => panic!("typed failure variant must be preserved"),
        }
    }
}
