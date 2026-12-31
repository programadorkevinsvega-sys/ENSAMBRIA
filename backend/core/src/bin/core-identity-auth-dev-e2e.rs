use std::{
    error::Error,
    io::{self, Write},
    process::Command,
};

use ensambria_core_identity_auth_contracts::{
    AuthenticationFailure, GrpcIdentityAuthentication, IdentityAuthentication, LoginOutcome,
};
use ring::rand::{SecureRandom, SystemRandom};

const CORE_GRPC_ENDPOINT: &str = "http://127.0.0.1:22081";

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

fn read_line(prompt: &str) -> Result<String, Box<dyn Error>> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut value = String::new();
    io::stdin().read_line(&mut value)?;
    Ok(value.trim().to_owned())
}

fn read_hidden_token(prompt: &str) -> Result<String, Box<dyn Error>> {
    print!("{prompt}");
    io::stdout().flush()?;

    let disable_echo = Command::new("stty").arg("-echo").status()?;
    if !disable_echo.success() {
        return Err(io::Error::other("could not disable terminal echo for the email token").into());
    }

    let mut value = String::new();
    let read_result = io::stdin().read_line(&mut value);
    let restore_echo = Command::new("stty").arg("echo").status();
    println!();

    if !restore_echo.is_ok_and(|status| status.success()) {
        return Err(io::Error::other("could not restore terminal echo after token input").into());
    }
    read_result?;

    let token = value.trim().to_owned();
    if !is_valid_token(&token) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the email token must contain exactly 64 hexadecimal characters",
        )
        .into());
    }
    Ok(token)
}

fn is_valid_email_address(value: &str) -> bool {
    if value.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.ends_with("@example.test")
        && !value.ends_with("@example.test")
}

fn is_valid_token(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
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

    println!(
        "Use a real controlled mailbox that has not already been registered in this DEV database."
    );
    println!(
        "A previously verified identity will not receive another verification link; use a fresh Gmail plus-address for a repeat test."
    );
    let email = read_line("New, unused controlled mailbox address for this DEV test: ")?;
    if !is_valid_email_address(&email) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "enter a valid, accessible mailbox address (example.test addresses are not accepted)",
        )
        .into());
    }

    let client = GrpcIdentityAuthentication::connect(CORE_GRPC_ENDPOINT).await?;
    let initial_password = generate_test_password("Initial")?;
    let recovered_password = generate_test_password("Recovered")?;

    println!("Registering a new DEV identity for {email}...");
    client
        .register(&email, Some("ENSAMBRIA DEV E2E"), &initial_password)
        .await?;

    println!("A verification message has been requested from the configured real email provider.");
    let verification_token = read_hidden_token(
        "Open the message and paste only the 64-character token from verify-email?token=: ",
    )?;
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
    println!(
        "A password-recovery message has been requested from the configured real email provider."
    );
    let recovery_token = read_hidden_token(
        "Open the message and paste only the 64-character token from reset-password?token=: ",
    )?;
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
    println!("email_provider_delivery=operator-confirmed");
    println!("registration_and_email_verification=passed");
    println!("login_bearer_authentication_and_refresh=passed");
    println!("password_recovery_and_relogin=passed");
    println!("logout_revocation=passed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{generate_test_password, is_valid_email_address, is_valid_token};

    #[test]
    fn generates_distinct_random_test_passwords_without_printing_them() {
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
    fn accepts_only_real_controlled_mailbox_addresses() {
        assert!(is_valid_email_address("developer@example.com"));
        assert!(is_valid_email_address(
            "identity-test+dev@ensambria.example.org"
        ));
        assert!(!is_valid_email_address("identity-e2e@example.test"));
        assert!(!is_valid_email_address("not-an-email"));
        assert!(!is_valid_email_address("user @example.org"));
    }

    #[test]
    fn accepts_only_64_character_hexadecimal_email_tokens() {
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(is_valid_token(token));
        assert!(!is_valid_token("012345"));
        assert!(!is_valid_token(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdeg"
        ));
    }
}
