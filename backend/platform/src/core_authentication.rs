use ensambria_core_identity_auth_contracts::grpc::{
    AuthenticateBearerRequest, AuthenticatedIdentityResponse, IdentityAuthenticationClient,
};
use ensambria_core_tenancy_contracts::grpc::{
    ActiveTenantMembershipResponse, RequireActiveMembershipRequest, TenancyAccessClient,
};
use tonic::{
    Code,
    transport::{Certificate, ClientTlsConfig, Identity},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct CoreAuthenticationClient {
    identity: IdentityAuthenticationClient,
    tenancy: TenancyAccessClient,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum CoreAuthenticationError {
    InvalidConfiguration,
    InvalidCredential,
    Forbidden,
    Unavailable,
}

impl std::fmt::Display for CoreAuthenticationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidConfiguration => "CORE gRPC authentication configuration is invalid",
            Self::InvalidCredential => "bearer credential is invalid",
            Self::Forbidden => "CORE tenancy access is forbidden",
            Self::Unavailable => "CORE authentication service is unavailable",
        })
    }
}

impl std::error::Error for CoreAuthenticationError {}

impl CoreAuthenticationClient {
    pub async fn from_env() -> Result<Self, CoreAuthenticationError> {
        let endpoint = std::env::var("CORE_GRPC_ENDPOINT")
            .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?;
        if endpoint.starts_with("http://") {
            if !dev_plaintext_endpoint_is_authorized(&endpoint) {
                return Err(CoreAuthenticationError::InvalidConfiguration);
            }
            let identity = IdentityAuthenticationClient::connect(endpoint.clone())
                .await
                .map_err(|_| CoreAuthenticationError::Unavailable)?;
            let tenancy = TenancyAccessClient::connect(endpoint)
                .await
                .map_err(|_| CoreAuthenticationError::Unavailable)?;
            return Ok(Self { identity, tenancy });
        }
        if !endpoint.starts_with("https://") {
            return Err(CoreAuthenticationError::InvalidConfiguration);
        }
        let domain_name = std::env::var("CORE_GRPC_DOMAIN_NAME")
            .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?;
        let ca_certificate = std::fs::read(
            std::env::var("CORE_GRPC_CA_CERT_FILE")
                .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?,
        )
        .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?;
        let client_certificate = std::fs::read(
            std::env::var("PLATFORM_GRPC_CLIENT_CERT_FILE")
                .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?,
        )
        .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?;
        let client_key = std::fs::read(
            std::env::var("PLATFORM_GRPC_CLIENT_KEY_FILE")
                .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?,
        )
        .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?;
        let tls = ClientTlsConfig::new()
            .domain_name(domain_name)
            .ca_certificate(Certificate::from_pem(ca_certificate))
            .identity(Identity::from_pem(client_certificate, client_key));
        let identity =
            IdentityAuthenticationClient::connect_with_tls(endpoint.clone(), tls.clone())
                .await
                .map_err(|_| CoreAuthenticationError::Unavailable)?;
        let tenancy = TenancyAccessClient::connect_with_tls(endpoint, tls)
            .await
            .map_err(|_| CoreAuthenticationError::Unavailable)?;
        Ok(Self { identity, tenancy })
    }

    pub async fn authenticate_bearer(
        &mut self,
        bearer_token: &str,
    ) -> Result<AuthenticatedIdentityResponse, CoreAuthenticationError> {
        let response = self
            .identity
            .authenticate_bearer(AuthenticateBearerRequest {
                bearer_token: bearer_token.to_owned(),
            })
            .await
            .map_err(map_status)?;
        Ok(response.into_inner())
    }

    pub async fn require_active_membership(
        &mut self,
        identity_id: Uuid,
        tenant_id: Uuid,
    ) -> Result<ActiveTenantMembershipResponse, CoreAuthenticationError> {
        let response = self
            .tenancy
            .require_active_membership(RequireActiveMembershipRequest {
                identity_id: identity_id.to_string(),
                tenant_id: tenant_id.to_string(),
            })
            .await
            .map_err(map_status)?;
        Ok(response.into_inner())
    }
}

fn map_status(status: tonic::Status) -> CoreAuthenticationError {
    match status.code() {
        Code::Unauthenticated => CoreAuthenticationError::InvalidCredential,
        Code::PermissionDenied => CoreAuthenticationError::Forbidden,
        _ => CoreAuthenticationError::Unavailable,
    }
}
/// Development-only plaintext CORE transport guard.
///
/// A plain `http://` endpoint is accepted exclusively when the explicit
/// development flag is set and the endpoint host is loopback. Staging and
/// production never define the flag, so mutual TLS remains mandatory there.
fn dev_plaintext_endpoint_is_authorized(endpoint: &str) -> bool {
    let flag_enabled = std::env::var("ENSAMBRIA_DEV_INSECURE_GRPC").is_ok_and(|value| value == "1");
    let host_loopback = endpoint_host_is_loopback(endpoint);
    flag_enabled && host_loopback
}
/// Returns true only if the endpoint uses plain `http://` (never `https://`)
/// with a loopback host. The function intentionally rejects `https://` even for
/// loopback: a TLS endpoint uses the mutual-TLS path, not the plaintext dev mode.
fn endpoint_host_is_loopback(endpoint: &str) -> bool {
    let Some(authority) = endpoint.strip_prefix("http://") else {
        return false;
    };
    // Bracket-quoted IPv6 `[::1]:port` — extract host without brackets.
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split_once(']').map_or(authority, |pair| pair.0)
    } else {
        authority.rsplit_once(':').map_or(authority, |pair| pair.0)
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}
#[cfg(test)]
mod tests {
    use super::endpoint_host_is_loopback;
    #[test]
    fn plaintext_endpoint_authorization_accepts_only_loopback_hosts() {
        for accepted in [
            "http://127.0.0.1:22081",
            "http://localhost:22081",
            "http://[::1]:22081",
        ] {
            assert!(endpoint_host_is_loopback(accepted), "{accepted}");
        }
        for rejected in [
            "http://10.0.0.5:22081",
            "http://postgres.tail4eafc5.ts.net:22081",
            "https://127.0.0.1:22081",
        ] {
            assert!(!endpoint_host_is_loopback(rejected), "{rejected}");
        }
    }
}
