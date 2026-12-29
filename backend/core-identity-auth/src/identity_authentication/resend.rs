use std::{future::Future, pin::Pin, time::Duration};

use http::{
    HeaderValue, Method, Request, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use lettre::message::Mailbox;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::service::{EmailDelivery, EmailDeliveryError, EmailMessage};

const RESEND_EMAILS_ENDPOINT: &str = "https://api.resend.com/emails";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BODY_BYTES: usize = 8 * 1024;

type ResendHttpsConnector = HttpsConnector<HttpConnector>;
type ResendHttpClient = Client<ResendHttpsConnector, Full<Bytes>>;

/// Direct HTTPS adapter for the Resend Email API.
///
/// The API key is held in zeroizing memory, the connector is HTTPS-only and
/// trusts the bundled Mozilla root set, and provider responses are never logged.
pub struct ResendEmailDelivery {
    client: ResendHttpClient,
    api_key: Zeroizing<String>,
    from: String,
}

#[derive(Serialize)]
struct ResendEmailRequest {
    from: String,
    to: Vec<String>,
    subject: String,
    text: String,
}


#[derive(Deserialize)]
struct ResendApiError {
    name: String,
}

/// Classifies provider responses without logging or exposing their bodies.
///
/// Resend uses HTTP 409 for both a permanent payload/key mismatch and a
/// temporary concurrent request using the same idempotency key. Only the
/// latter is safe to retry with the same durable Outbox UUID.
fn classify_resend_response(
    status: StatusCode,
    response_body: &[u8],
) -> Result<(), EmailDeliveryError> {
    if status.is_success() {
        return Ok(());
    }

    if status == StatusCode::CONFLICT {
        let error_name = serde_json::from_slice::<ResendApiError>(response_body)
            .map(|error| error.name)
            .unwrap_or_default();
        return if error_name == "concurrent_idempotent_requests" {
            Err(EmailDeliveryError::retryable())
        } else {
            Err(EmailDeliveryError::permanent())
        };
    }

    if status.is_server_error()
        || status == StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::TOO_MANY_REQUESTS
    {
        Err(EmailDeliveryError::retryable())
    } else {
        Err(EmailDeliveryError::permanent())
    }
}

impl ResendEmailDelivery {
    pub fn new(api_key: String, from_address: &str) -> Result<Self, EmailDeliveryError> {
        let api_key = Zeroizing::new(api_key);
        if api_key.trim().is_empty()
            || api_key.as_str() != api_key.trim()
            || api_key.bytes().any(|byte| byte.is_ascii_whitespace())
            || api_key.to_ascii_lowercase().contains("replace_with")
        {
            return Err(EmailDeliveryError::permanent());
        }

        let from = from_address
            .parse::<Mailbox>()
            .map_err(|_| EmailDeliveryError::permanent())?
            .to_string();

        let connector = HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::aws_lc_rs::default_provider())
            .map_err(|_| EmailDeliveryError::permanent())?
            .https_only()
            .enable_http1()
            .build();
        let mut builder = Client::builder(TokioExecutor::new());
        builder.pool_idle_timeout(Duration::from_secs(60));
        let client = builder.build::<_, Full<Bytes>>(connector);

        Ok(Self {
            client,
            api_key,
            from,
        })
    }

    fn build_request(
        &self,
        message_id: Uuid,
        message: EmailMessage,
    ) -> Result<Request<Full<Bytes>>, EmailDeliveryError> {
        // Validate the destination with the same address parser used by SMTP.
        message
            .recipient
            .parse::<Mailbox>()
            .map_err(|_| EmailDeliveryError::permanent())?;

        let payload = ResendEmailRequest {
            from: self.from.clone(),
            to: vec![message.recipient],
            subject: message.subject,
            text: message.text_body,
        };
        let body = serde_json::to_vec(&payload).map_err(|_| EmailDeliveryError::permanent())?;
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", self.api_key.as_str()))
            .map_err(|_| EmailDeliveryError::permanent())?;
        authorization.set_sensitive(true);

        Request::builder()
            .method(Method::POST)
            .uri(RESEND_EMAILS_ENDPOINT)
            .header(AUTHORIZATION, authorization)
            .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .header(
                "Idempotency-Key",
                format!("ensambria-core-email-{message_id}"),
            )
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| EmailDeliveryError::permanent())
    }

    async fn send_email(
        &self,
        message_id: Uuid,
        message: EmailMessage,
    ) -> Result<(), EmailDeliveryError> {
        let request = self.build_request(message_id, message)?;
        let exchange = async {
            let response = self
                .client
                .request(request)
                .await
                // Replaying this exact Outbox key is safe within the provider window.
                .map_err(|_| EmailDeliveryError::retryable())?;
            let status = response.status();
            let mut body = response.into_body();
            let mut response_body = Vec::new();

            // Consume only a bounded response body so the connection can be
            // reused without allowing an unexpected provider response to grow
            // memory without limit. The bounded bytes are also used to
            // distinguish Resend's retryable and permanent HTTP 409 errors.
            while let Some(frame) = body.frame().await {
                let frame = frame.map_err(|_| EmailDeliveryError::retryable())?;
                if let Ok(data) = frame.into_data() {
                    let response_bytes = response_body
                        .len()
                        .checked_add(data.len())
                        .ok_or(EmailDeliveryError::retryable())?;
                    if response_bytes > MAX_RESPONSE_BODY_BYTES {
                        return Err(EmailDeliveryError::retryable());
                    }
                    response_body.extend_from_slice(&data);
                }
            }

            classify_resend_response(status, &response_body)
        };

        timeout(REQUEST_TIMEOUT, exchange)
            .await
            .map_err(|_| EmailDeliveryError::retryable())?
    }
}

impl EmailDelivery for ResendEmailDelivery {
    fn supports_idempotent_retries(&self) -> bool {
        true
    }

    fn provider_name(&self) -> Option<&'static str> {
        Some("resend")
    }

    fn send<'a>(
        &'a self,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        Box::pin(async move { self.send_email(Uuid::now_v7(), message).await })
    }

    fn send_with_id<'a>(
        &'a self,
        message_id: Uuid,
        message: EmailMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), EmailDeliveryError>> + Send + 'a>> {
        Box::pin(async move { self.send_email(message_id, message).await })
    }
}

#[cfg(test)]
mod tests {
    use super::{EmailMessage, ResendEmailDelivery, classify_resend_response};
    use http::StatusCode;
    use crate::identity_authentication::service::EmailDeliveryFailure;
    use http_body_util::BodyExt;
    use uuid::Uuid;

    #[tokio::test]
    async fn request_contains_stable_outbox_idempotency_and_expected_payload() {
        let delivery = ResendEmailDelivery::new(
            "re_test_sending_key".to_owned(),
            "ENSAMBRIA <no-reply@example.test>",
        )
        .expect("valid Resend configuration");
        let id = Uuid::parse_str("01942b84-7b5d-7c9f-9d50-3a5f0d92db6f").expect("valid test UUID");
        let request = delivery
            .build_request(
                id,
                EmailMessage {
                    recipient: "user@example.test".to_owned(),
                    subject: "Verify your email".to_owned(),
                    text_body: "Verification link".to_owned(),
                },
            )
            .expect("request is valid");

        assert_eq!(request.method(), http::Method::POST);
        assert_eq!(request.uri().to_string(), "https://api.resend.com/emails");
        assert_eq!(
            request
                .headers()
                .get("Idempotency-Key")
                .and_then(|value| value.to_str().ok()),
            Some("ensambria-core-email-01942b84-7b5d-7c9f-9d50-3a5f0d92db6f")
        );
        assert_eq!(
            request
                .headers()
                .get(http::header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok()),
            Some("Bearer re_test_sending_key")
        );
        assert!(request.headers()[http::header::AUTHORIZATION].is_sensitive());

        let body = request
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("payload is valid JSON");
        assert_eq!(payload["from"], "ENSAMBRIA <no-reply@example.test>");
        assert_eq!(payload["to"][0], "user@example.test");
        assert_eq!(payload["subject"], "Verify your email");
        assert_eq!(payload["text"], "Verification link");
    }


    #[test]
    fn concurrent_idempotent_conflict_is_retryable_but_payload_mismatch_is_permanent() {
        let concurrent = br#"{"name":"concurrent_idempotent_requests","statusCode":409,"message":"A request with this idempotency key is already in progress."}"#;
        assert_eq!(
            classify_resend_response(StatusCode::CONFLICT, concurrent)
                .expect_err("concurrent request must be retried")
                .failure(),
            EmailDeliveryFailure::Retryable
        );

        let mismatched = br#"{"name":"invalid_idempotent_request","statusCode":409,"message":"The key was used with a different payload."}"#;
        assert_eq!(
            classify_resend_response(StatusCode::CONFLICT, mismatched)
                .expect_err("different payload must not be retried")
                .failure(),
            EmailDeliveryFailure::Permanent
        );

        assert_eq!(
            classify_resend_response(StatusCode::CONFLICT, br#"not-json"#)
                .expect_err("unknown conflict must fail closed")
                .failure(),
            EmailDeliveryFailure::Permanent
        );
    }

    #[test]
    fn resend_retryable_http_statuses_are_limited_to_transient_responses() {
        for status in [
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            assert_eq!(
                classify_resend_response(status, b"")
                    .expect_err("transient response must be retried")
                    .failure(),
                EmailDeliveryFailure::Retryable
            );
        }

        assert_eq!(
            classify_resend_response(StatusCode::UNAUTHORIZED, b"")
                .expect_err("invalid credentials must not be retried")
                .failure(),
            EmailDeliveryFailure::Permanent
        );
        assert!(classify_resend_response(StatusCode::OK, b"").is_ok());
    }

    #[test]
    fn rejects_empty_or_header_injection_api_keys_and_invalid_sender() {
        assert!(ResendEmailDelivery::new(String::new(), "no-reply@example.test").is_err());
        assert!(
            ResendEmailDelivery::new(
                "re_test_key\r\nInjected: yes".to_owned(),
                "no-reply@example.test"
            )
            .is_err()
        );
        assert!(
            ResendEmailDelivery::new("re_test_key".to_owned(), "not-an-email-address").is_err()
        );
    }
}
