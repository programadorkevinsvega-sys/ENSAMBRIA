use std::{error::Error, io, process::Command, time::Duration};

use ensambria_core_identity_auth_contracts::{
    AuthenticationFailure, GrpcIdentityAuthentication, IdentityAuthentication, LoginOutcome,
};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::Value;
use uuid::Uuid;

const CORE_GRPC_ENDPOINT: &str = "http://127.0.0.1:22081";
const MAILPIT_API_ENDPOINT: &str = "http://127.0.0.1:8025/api/v1";
const EMAIL_WAIT_ATTEMPTS: usize = 45;

fn generate_test_password(label: &str) -> Result<String, Box<dyn Error>> {
    let rng = SystemRandom::new();
    let mut entropy = [0_u8; 32];
    rng.fill(&mut entropy)
        .map_err(|_| io::Error::other("secure random password generation failed"))?;
    let suffix = entropy
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(format!("Dev-{label}-{suffix}!"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    if std::env::var("ENSAMBRIA_ENV").as_deref() != Ok("development") {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "this E2E runner is restricted to ENSAMBRIA_ENV=development",
        )
        .into());
    }

    let client = GrpcIdentityAuthentication::connect(CORE_GRPC_ENDPOINT).await?;
    let email = format!("identity-e2e-{}@dev.ensambria.test", Uuid::now_v7());
    let initial_password = generate_test_password("Initial")?;
    let recovered_password = generate_test_password("Recovered")?;

    client
        .register(&email, Some("ENSAMBRIA DEV E2E"), &initial_password)
        .await?;

    let verification_token = wait_for_mail_token(&email, "verify-email?token=").await?;
    let identity_id = client.verify_email(&verification_token).await?;

    let login = client.login(&email, &initial_password).await?;
    let initial_session = match login {
        LoginOutcome::Authenticated(session) => session,
        LoginOutcome::MfaRequired { .. } => {
            return Err(io::Error::other("new DEV E2E identity unexpectedly requires MFA").into());
        }
    };
    let authenticated = client
        .authenticate_bearer(&initial_session.access_token)
        .await?;
    if authenticated.identity_id != identity_id {
        return Err(
            io::Error::other("CORE bearer authentication returned a different identity").into(),
        );
    }

    let refreshed_session = client
        .refresh_session(&initial_session.refresh_token)
        .await?;
    if refreshed_session.identity_id != identity_id {
        return Err(io::Error::other("CORE session refresh returned a different identity").into());
    }

    client.request_recovery(&email).await?;
    let recovery_token = wait_for_mail_token(&email, "reset-password?token=").await?;
    let recovered_identity_id = client
        .complete_recovery(&recovery_token, &recovered_password)
        .await?;
    if recovered_identity_id != identity_id {
        return Err(io::Error::other("CORE recovery returned a different identity").into());
    }

    let recovered_login = client.login(&email, &recovered_password).await?;
    let recovered_session = match recovered_login {
        LoginOutcome::Authenticated(session) => session,
        LoginOutcome::MfaRequired { .. } => {
            return Err(
                io::Error::other("recovered DEV E2E identity unexpectedly requires MFA").into(),
            );
        }
    };
    client.logout(&recovered_session.access_token).await?;
    match client
        .authenticate_bearer(&recovered_session.access_token)
        .await
    {
        Err(AuthenticationFailure::InvalidAccessToken) => {}
        Err(_) => {
            return Err(io::Error::other(
                "logout returned an unexpected CORE authentication failure",
            )
            .into());
        }
        Ok(_) => {
            return Err(io::Error::other("CORE accepted an access token after logout").into());
        }
    }

    println!("DEV_IDENTITY_AUTH_E2E=passed");
    println!("identity_id={identity_id}");
    println!("test_email={email}");
    println!("registration_and_email_verification=passed");
    println!("login_bearer_authentication_and_refresh=passed");
    println!("password_recovery_and_relogin=passed");
    println!("logout_revocation=passed");
    Ok(())
}

async fn wait_for_mail_token(email: &str, marker: &str) -> Result<String, Box<dyn Error>> {
    for _ in 0..EMAIL_WAIT_ATTEMPTS {
        if let Some(token) = latest_mail_token(email, marker)? {
            return Ok(token);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    Err(io::Error::other("Mailpit did not receive the expected CORE identity email").into())
}

fn latest_mail_token(email: &str, marker: &str) -> Result<Option<String>, Box<dyn Error>> {
    let search = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "5",
            "--get",
            "--data-urlencode",
            &format!("query=to:{email}"),
            &format!("{MAILPIT_API_ENDPOINT}/search"),
        ])
        .output()?;
    if !search.status.success() {
        return Err(io::Error::other("Mailpit search API request failed").into());
    }
    let search_json: Value = serde_json::from_slice(&search.stdout)?;
    let Some(messages) = search_json.get("messages").and_then(Value::as_array) else {
        return Err(io::Error::other("Mailpit search API returned an invalid response").into());
    };

    for summary in messages {
        let Some(message_id) = summary.get("ID").and_then(Value::as_str) else {
            continue;
        };
        if message_id.is_empty() || !message_id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            continue;
        }
        let message = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--max-time",
                "5",
                &format!("{MAILPIT_API_ENDPOINT}/message/{message_id}"),
            ])
            .output()?;
        if !message.status.success() {
            continue;
        }
        let message_json: Value = serde_json::from_slice(&message.stdout)?;
        let body = message_json
            .get("Text")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some(token) = extract_token(body, marker) {
            return Ok(Some(token));
        }
    }

    Ok(None)
}

fn extract_token(body: &str, marker: &str) -> Option<String> {
    let tail = body.split_once(marker)?.1;
    let candidate = tail
        .split(|character: char| {
            character.is_ascii_whitespace() || matches!(character, '&' | '"' | '\'')
        })
        .next()?
        .trim_end_matches(|character: char| !character.is_ascii_hexdigit());
    (candidate.len() == 64 && candidate.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| candidate.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{extract_token, generate_test_password};

    #[test]
    fn generates_distinct_non_printed_test_password_material() {
        let first = generate_test_password("Initial").expect("secure password generation");
        let second = generate_test_password("Recovered").expect("secure password generation");
        assert_ne!(first, second);
        assert!(first.starts_with("Dev-Initial-"));
        assert!(second.starts_with("Dev-Recovered-"));
        assert!(first.ends_with('!'));
        assert!(second.ends_with('!'));
        assert!(first.len() > 70);
        assert!(second.len() > 70);
    }

    #[test]
    fn extracts_only_a_256_bit_hex_token_from_the_expected_email_link() {
        let body = "Verify your email: https://dev.example.test/verify-email?token=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            extract_token(body, "verify-email?token=").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(extract_token(body, "reset-password?token="), None);
    }

    #[test]
    fn rejects_malformed_or_short_email_tokens() {
        assert_eq!(
            extract_token("reset-password?token=not-a-token", "reset-password?token="),
            None
        );
        assert_eq!(
            extract_token("reset-password?token=012345", "reset-password?token="),
            None
        );
    }
}
