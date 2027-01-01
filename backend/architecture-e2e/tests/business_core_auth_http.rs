use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use axum::serve;
use ensambria_business::service::BusinessService;
use ensambria_business_runtime::http::{ApiState, router};
use ensambria_core::{
    core_migrations::run_core_migrations_from_path,
    identity_authentication::{
        crypto::{secret_encryption::Aes256GcmSecretProtector, totp::TotpSecret},
        grpc::CoreIdentityAuthenticationGrpc,
        service::{AuthenticationService, EmailDelivery, EmailDeliveryError, EmailMessage},
    },
    tenancy_access::CoreTenancyAccess,
    tenancy_grpc::CoreTenancyAccessGrpc,
};
use ensambria_core_identity_auth_contracts::{
    GrpcIdentityAuthentication,
    grpc::{
        BoxFuture, ExecuteRequest, ExecuteResponse, IdentityAuthenticationGrpc,
        IdentityAuthenticationServer, execute_request::Operation,
    },
};
use ensambria_core_tenancy_contracts::{GrpcTenancyAccess, grpc::TenancyAccessServer};
use sqlx::{PgConnection, PgPool};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::Server;
use uuid::Uuid;

#[derive(Clone, Default)]
struct CapturingEmailDelivery {
    messages: Arc<Mutex<Vec<EmailMessage>>>,
}

impl CapturingEmailDelivery {
    fn capture(&self, message: EmailMessage) {
        self.messages
            .lock()
            .expect("email capture lock must remain healthy")
            .push(message);
    }

    fn token_from_latest_message(&self, marker: &str) -> String {
        let messages = self
            .messages
            .lock()
            .expect("email capture lock must remain healthy");
        let body = messages
            .iter()
            .rev()
            .find(|message| message.text_body.contains(marker))
            .expect("the expected transactional message must be captured")
            .text_body
            .clone();

        body.split(marker)
            .nth(1)
            .and_then(|value| value.split_whitespace().next())
            .map(|value| value.trim_end_matches(|character: char| !character.is_ascii_hexdigit()))
            .filter(|value| value.len() == 64)
            .expect("the captured link must contain a 256-bit opaque token")
            .to_owned()
    }
}

impl EmailDelivery for CapturingEmailDelivery {
    fn send<'a>(
        &'a self,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        self.capture(message);
        Box::pin(async { Ok(()) })
    }

    fn send_in_transaction<'a>(
        &'a self,
        _connection: &'a mut PgConnection,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        self.capture(message);
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct PasswordBoundaryCapture {
    recovery_password: Option<Vec<u8>>,
    login_password: Option<Vec<u8>>,
}

struct RecordingIdentityAuthenticationGrpc {
    inner: Arc<CoreIdentityAuthenticationGrpc<CapturingEmailDelivery>>,
    passwords: Arc<Mutex<PasswordBoundaryCapture>>,
}

impl IdentityAuthenticationGrpc for RecordingIdentityAuthenticationGrpc {
    fn execute(
        &self,
        request: tonic::Request<ExecuteRequest>,
    ) -> BoxFuture<Result<tonic::Response<ExecuteResponse>, tonic::Status>> {
        if let Some(operation) = request.get_ref().operation.as_ref() {
            let mut captured = self
                .passwords
                .lock()
                .expect("password boundary capture must remain healthy");
            match operation {
                Operation::CompleteRecovery(value) => {
                    captured.recovery_password = Some(value.new_password.as_bytes().to_vec());
                }
                Operation::Login(value) => {
                    captured.login_password = Some(value.password.as_bytes().to_vec());
                }
                _ => {}
            }
        }

        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.execute(request).await })
    }
}

struct HttpResponse {
    status: u16,
    headers: String,
    body: Vec<u8>,
}

async fn http_request(
    address: std::net::SocketAddr,
    method: &str,
    path: &str,
    content_type: Option<&str>,
    extra_headers: &[(&str, String)],
    body: &[u8],
) -> HttpResponse {
    let mut stream = TcpStream::connect(address)
        .await
        .expect("BUSINESS HTTP test server must accept a connection");

    let mut request_headers = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(content_type) = content_type {
        request_headers.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    for (name, value) in extra_headers {
        request_headers.push_str(&format!("{name}: {value}\r\n"));
    }
    request_headers.push_str("\r\n");

    stream
        .write_all(request_headers.as_bytes())
        .await
        .expect("HTTP request headers must be written");
    stream
        .write_all(body)
        .await
        .expect("HTTP request body must be written");
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stream.read_to_end(&mut response),
    )
    .await
    .expect("BUSINESS HTTP response must arrive within ten seconds")
    .expect("BUSINESS HTTP response must be read");

    let header_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap_or_else(|| {
            let status_line = response
                .split(|byte| *byte == b'\n')
                .next()
                .unwrap_or_default();
            panic!(
                "BUSINESS HTTP {method} {} returned {} bytes without complete response headers (status line: {})",
                path.split('?').next().unwrap_or(path),
                response.len(),
                String::from_utf8_lossy(status_line).trim()
            );
        });
    let headers = String::from_utf8(response[..header_end].to_vec())
        .expect("HTTP response headers must be valid UTF-8");
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .expect("HTTP response status must be valid");

    let raw_body = &response[header_end + 4..];
    let body = if headers.lines().any(|line| {
        line.to_ascii_lowercase().starts_with("transfer-encoding:")
            && line.to_ascii_lowercase().contains("chunked")
    }) {
        decode_chunked_body(raw_body)
    } else {
        raw_body.to_vec()
    };

    HttpResponse {
        status,
        headers,
        body,
    }
}

fn decode_chunked_body(raw: &[u8]) -> Vec<u8> {
    let mut cursor = 0;
    let mut decoded = Vec::new();

    loop {
        let line_end = raw[cursor..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .map(|offset| cursor + offset)
            .expect("chunked response must contain a chunk-size line");
        let size_line =
            std::str::from_utf8(&raw[cursor..line_end]).expect("chunk size must be valid ASCII");
        let size =
            usize::from_str_radix(size_line.split(';').next().unwrap_or_default().trim(), 16)
                .expect("chunk size must be hexadecimal");
        cursor = line_end + 2;

        if size == 0 {
            break;
        }

        let chunk_end = cursor + size;
        decoded.extend_from_slice(
            raw.get(cursor..chunk_end)
                .expect("chunk payload must be complete"),
        );
        assert_eq!(
            raw.get(chunk_end..chunk_end + 2),
            Some(&b"\r\n"[..]),
            "chunk payload must end with CRLF"
        );
        cursor = chunk_end + 2;
    }

    decoded
}

fn form_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                encoded.push(char::from(*byte));
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

fn json_body(value: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&value).expect("HTTP JSON request must serialize")
}

fn response_token(body: &[u8], field: &str) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .expect("authentication response must be valid JSON")
        .get(field)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .expect("authenticated response must contain the requested token")
        .to_owned()
}

fn assert_http_status(response: &HttpResponse, expected: u16, operation: &str) {
    assert!(
        response.status == expected,
        "{operation} returned an unexpected HTTP status"
    );
}

#[tokio::test]
async fn recovery_form_and_login_preserve_password_bytes_across_business_core_boundary() {
    let migration_url = std::env::var("CORE_TEST_MIGRATOR_DATABASE_URL")
        .expect("CORE_TEST_MIGRATOR_DATABASE_URL must be configured by repository CI");
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/migrations");
    run_core_migrations_from_path(&migration_url, &migrations)
        .await
        .expect("CORE identity and tenancy migrations must be available");

    let identity_url = std::env::var("CORE_TEST_DATABASE_URL")
        .expect("CORE_TEST_DATABASE_URL must be configured by repository CI");
    let identity_pool = PgPool::connect(&identity_url)
        .await
        .expect("CORE identity runtime role must connect");

    let tenancy_url = std::env::var("CORE_TENANCY_DATABASE_URL")
        .expect("CORE_TENANCY_DATABASE_URL must be configured by repository CI");
    let tenancy_pool = PgPool::connect(&tenancy_url)
        .await
        .expect("CORE tenancy runtime role must connect");

    let business_url = std::env::var("BUSINESS_DATABASE_URL")
        .expect("BUSINESS_DATABASE_URL must be configured by repository CI");
    let business_pool = PgPool::connect(&business_url)
        .await
        .expect("BUSINESS runtime role must connect");

    let delivery = CapturingEmailDelivery::default();
    let authentication = AuthenticationService::new(
        identity_pool.clone(),
        delivery.clone(),
        Aes256GcmSecretProtector::new("ci-auth-e2e-v1".into(), &[0x42; 32])
            .expect("test MFA protector must be valid"),
        &[0x43; 32],
        "https://business.example.test".into(),
    )
    .expect("CORE authentication test service configuration must be valid");

    let email = format!("{}@example.test", Uuid::now_v7());
    let initial_password = format!("Initial+Only!{} 世界", Uuid::now_v7());
    let replacement_password = format!("Contraseña🔐+<>&=% 世界/{}", Uuid::now_v7());

    authentication
        .register(&email, Some("BUSINESS CORE HTTP E2E"), &initial_password)
        .await
        .expect("test identity must register");
    let verification_token = delivery.token_from_latest_message("verify-email?token=");
    authentication
        .verify_email(&verification_token)
        .await
        .expect("test identity must be verified");

    let passwords = Arc::new(Mutex::new(PasswordBoundaryCapture::default()));
    let core_identity_grpc = Arc::new(CoreIdentityAuthenticationGrpc::new(authentication));
    let recording_identity_grpc = RecordingIdentityAuthenticationGrpc {
        inner: core_identity_grpc,
        passwords: Arc::clone(&passwords),
    };

    let grpc_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("CORE gRPC test listener must bind");
    let grpc_address = grpc_listener
        .local_addr()
        .expect("CORE gRPC listener address must be available");
    let (grpc_shutdown_sender, grpc_shutdown_receiver) = oneshot::channel();
    let tenancy_grpc = CoreTenancyAccessGrpc::new(CoreTenancyAccess::new(tenancy_pool.clone()));
    let grpc_server = tokio::spawn(async move {
        Server::builder()
            .add_service(IdentityAuthenticationServer::new(recording_identity_grpc))
            .add_service(TenancyAccessServer::new(tenancy_grpc))
            .serve_with_incoming_shutdown(TcpListenerStream::new(grpc_listener), async {
                let _ = grpc_shutdown_receiver.await;
            })
            .await
            .expect("CORE identity and tenancy gRPC server must run");
    });

    let grpc_endpoint = format!("http://{grpc_address}");
    let auth_client = GrpcIdentityAuthentication::connect(&grpc_endpoint)
        .await
        .expect("BUSINESS must connect through the public CORE identity contract");
    let tenancy_client = GrpcTenancyAccess::connect(&grpc_endpoint)
        .await
        .expect("BUSINESS must connect through the public CORE tenancy contract");

    let state = Arc::new(ApiState {
        auth: Arc::new(auth_client),
        business: BusinessService::new(business_pool.clone(), None, Arc::new(tenancy_client)),
        readiness_pool: business_pool.clone(),
    });

    let http_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("BUSINESS HTTP test listener must bind");
    let http_address = http_listener
        .local_addr()
        .expect("BUSINESS HTTP listener address must be available");
    let (http_shutdown_sender, http_shutdown_receiver) = oneshot::channel();
    let http_server = tokio::spawn(async move {
        serve(http_listener, router(state))
            .with_graceful_shutdown(async {
                let _ = http_shutdown_receiver.await;
            })
            .await
            .expect("BUSINESS HTTP router must serve requests");
    });

    let recovery_request = http_request(
        http_address,
        "POST",
        "/v1/auth/recovery",
        Some("application/json"),
        &[],
        &json_body(serde_json::json!({ "email": email })),
    )
    .await;
    assert_http_status(&recovery_request, 202, "HTTP recovery request");

    let recovery_token = delivery.token_from_latest_message("reset-password?token=");
    let reset_page = http_request(
        http_address,
        "GET",
        &format!("/reset-password?token={recovery_token}"),
        None,
        &[],
        &[],
    )
    .await;
    assert_http_status(&reset_page, 200, "HTTP reset-password page");
    assert!(
        reset_page
            .headers
            .to_ascii_lowercase()
            .contains("cache-control: no-store"),
        "reset-password page must not be cached"
    );
    assert!(
        String::from_utf8_lossy(&reset_page.body).contains("name=\"new_password\""),
        "reset-password page must expose its password form"
    );

    let form_body = format!(
        "token={}&new_password={}",
        form_encode(&recovery_token),
        form_encode(&replacement_password)
    );
    let reset_response = http_request(
        http_address,
        "POST",
        "/reset-password",
        Some("application/x-www-form-urlencoded"),
        &[],
        form_body.as_bytes(),
    )
    .await;
    assert_http_status(&reset_response, 200, "HTTP password recovery form");
    assert!(
        String::from_utf8_lossy(&reset_response.body).contains("Contraseña actualizada"),
        "HTTP recovery form must complete password replacement"
    );

    let login_request_body = json_body(serde_json::json!({
        "email": email,
        "password": replacement_password
    }));
    let login_response = http_request(
        http_address,
        "POST",
        "/v1/auth/login",
        Some("application/json"),
        &[],
        &login_request_body,
    )
    .await;
    assert_http_status(&login_response, 200, "HTTP login after recovery");

    let login_access_token = response_token(&login_response.body, "access_token");
    let login_refresh_token = response_token(&login_response.body, "refresh_token");

    {
        let captured = passwords
            .lock()
            .expect("password boundary capture must remain healthy");
        assert!(
            captured.recovery_password.as_deref() == Some(replacement_password.as_bytes()),
            "CORE must receive the exact UTF-8 bytes submitted by the recovery form"
        );
        assert!(
            captured.login_password.as_deref() == Some(replacement_password.as_bytes()),
            "CORE must receive the exact UTF-8 bytes submitted by HTTP login"
        );
        assert!(
            captured.recovery_password == captured.login_password,
            "BUSINESS must preserve password bytes across recovery and login contract calls"
        );
    }

    let bearer_headers = [("Authorization", format!("Bearer {login_access_token}"))];
    let enrollment_response = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/enrollment/begin",
        Some("application/json"),
        &bearer_headers,
        &json_body(serde_json::json!({ "current_password": replacement_password })),
    )
    .await;
    assert_http_status(&enrollment_response, 200, "HTTP TOTP enrollment begin");

    let enrollment_payload = serde_json::from_slice::<serde_json::Value>(&enrollment_response.body)
        .expect("TOTP enrollment response must be valid JSON");
    assert_eq!(
        enrollment_payload
            .get("status")
            .and_then(serde_json::Value::as_str),
        Some("pending"),
        "TOTP enrollment must remain pending until a valid code is confirmed"
    );
    let enrollment_uri = enrollment_payload
        .get("otpauth_uri")
        .and_then(serde_json::Value::as_str)
        .expect("TOTP enrollment must return an otpauth URI");
    let encoded_secret = enrollment_uri
        .split("secret=")
        .nth(1)
        .and_then(|value| value.split('&').next())
        .expect("otpauth URI must contain its TOTP secret");
    let totp_secret = TotpSecret::from_base32(encoded_secret)
        .expect("HTTP TOTP enrollment secret must be valid base32");
    let current_step = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock must be after the Unix epoch")
        .as_secs()
        / 30;
    let enrollment_code = totp_secret.code_at_step(current_step);

    let enrollment_confirm = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/enrollment/confirm",
        Some("application/json"),
        &bearer_headers,
        &json_body(serde_json::json!({
            "current_password": replacement_password,
            "code": enrollment_code
        })),
    )
    .await;
    assert_http_status(
        &enrollment_confirm,
        200,
        "HTTP TOTP enrollment confirmation",
    );
    let confirmation_payload =
        serde_json::from_slice::<serde_json::Value>(&enrollment_confirm.body)
            .expect("TOTP confirmation response must be valid JSON");
    assert_eq!(
        confirmation_payload
            .get("status")
            .and_then(serde_json::Value::as_str),
        Some("enabled"),
        "MFA must become enabled only after TOTP confirmation"
    );
    let recovery_codes = confirmation_payload
        .get("recovery_codes")
        .and_then(serde_json::Value::as_array)
        .expect("MFA confirmation must return one-time recovery codes");
    assert_eq!(recovery_codes.len(), 10);

    let mfa_login = http_request(
        http_address,
        "POST",
        "/v1/auth/login",
        Some("application/json"),
        &[],
        &json_body(serde_json::json!({
            "email": email,
            "password": replacement_password
        })),
    )
    .await;
    assert_http_status(&mfa_login, 202, "HTTP login requiring MFA");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&mfa_login.body)
            .expect("MFA login response must be valid JSON")
            .get("status")
            .and_then(serde_json::Value::as_str),
        Some("mfa_required"),
        "password authentication must not create a session before the second factor"
    );
    let challenge_token = response_token(&mfa_login.body, "challenge_token");
    let challenge_code = totp_secret.code_at_step(current_step + 1);
    let mfa_challenge = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/challenge",
        Some("application/json"),
        &[],
        &json_body(serde_json::json!({
            "challenge_token": challenge_token,
            "factor": challenge_code
        })),
    )
    .await;
    assert_http_status(&mfa_challenge, 200, "HTTP TOTP challenge");
    let mfa_access_token = response_token(&mfa_challenge.body, "access_token");

    let mfa_headers = [("Authorization", format!("Bearer {mfa_access_token}"))];
    let mfa_disable = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/disable",
        Some("application/json"),
        &mfa_headers,
        &json_body(serde_json::json!({ "current_password": replacement_password })),
    )
    .await;
    assert_http_status(&mfa_disable, 200, "HTTP MFA disable");

    let rotated_response = http_request(
        http_address,
        "POST",
        "/v1/auth/refresh",
        Some("application/json"),
        &[],
        &json_body(serde_json::json!({ "refresh_token": login_refresh_token })),
    )
    .await;
    assert_http_status(&rotated_response, 200, "HTTP refresh rotation");
    let rotated_access_token = response_token(&rotated_response.body, "access_token");
    let rotated_refresh_token = response_token(&rotated_response.body, "refresh_token");
    assert!(
        rotated_access_token != login_access_token && rotated_refresh_token != login_refresh_token,
        "refresh must issue new access and refresh tokens"
    );

    let revoked_access_headers = [("Authorization", format!("Bearer {login_access_token}"))];
    let revoked_access_response = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/enrollment/begin",
        Some("application/json"),
        &revoked_access_headers,
        &json_body(serde_json::json!({ "current_password": replacement_password })),
    )
    .await;
    assert_http_status(
        &revoked_access_response,
        401,
        "use of access token revoked by rotation",
    );

    let reused_refresh_response = http_request(
        http_address,
        "POST",
        "/v1/auth/refresh",
        Some("application/json"),
        &[],
        &json_body(serde_json::json!({ "refresh_token": login_refresh_token })),
    )
    .await;
    assert_http_status(
        &reused_refresh_response,
        401,
        "reuse of rotated refresh token",
    );

    let revoked_rotated_access_headers =
        [("Authorization", format!("Bearer {rotated_access_token}"))];
    let revoked_rotated_access = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/enrollment/begin",
        Some("application/json"),
        &revoked_rotated_access_headers,
        &json_body(serde_json::json!({ "current_password": replacement_password })),
    )
    .await;
    assert_http_status(
        &revoked_rotated_access,
        401,
        "access token after refresh-token reuse detection",
    );

    let second_login = http_request(
        http_address,
        "POST",
        "/v1/auth/login",
        Some("application/json"),
        &[],
        &json_body(serde_json::json!({
            "email": email,
            "password": replacement_password
        })),
    )
    .await;
    assert_http_status(&second_login, 200, "login after refresh family revocation");
    let second_access_token = response_token(&second_login.body, "access_token");

    let second_bearer_headers = [("Authorization", format!("Bearer {second_access_token}"))];
    let logout_response = http_request(
        http_address,
        "POST",
        "/v1/auth/logout",
        None,
        &second_bearer_headers,
        &[],
    )
    .await;
    assert_http_status(&logout_response, 200, "HTTP logout");

    let after_logout = http_request(
        http_address,
        "POST",
        "/v1/auth/mfa/enrollment/begin",
        Some("application/json"),
        &second_bearer_headers,
        &json_body(serde_json::json!({ "current_password": replacement_password })),
    )
    .await;
    assert_http_status(&after_logout, 401, "access token after logout");

    let _ = http_shutdown_sender.send(());
    http_server
        .await
        .expect("BUSINESS HTTP server task must stop cleanly");
    let _ = grpc_shutdown_sender.send(());
    grpc_server
        .await
        .expect("CORE gRPC server task must stop cleanly");

    business_pool.close().await;
    tenancy_pool.close().await;
    identity_pool.close().await;
}
