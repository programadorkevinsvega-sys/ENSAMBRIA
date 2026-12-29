use std::sync::Arc;

use crate::grpc_security::client_plaintext_is_authorized;
use ensambria_core_identity_auth_contracts::{
    AuthenticatedIdentity, AuthenticationFailure, GrpcIdentityAuthentication,
    IdentityAuthentication,
};
use ensambria_core_tenancy_contracts::{
    ActiveTenantMembership, GrpcTenancyAccess, TenancyAccess, TenancyFailure,
};
use tonic::transport::{Certificate, ClientTlsConfig, Identity};
use uuid::Uuid;

#[derive(Clone)]
pub struct CoreAuthenticationClient {
    identity: Arc<dyn IdentityAuthentication>,
    tenancy: Arc<dyn TenancyAccess>,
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
            let environment = std::env::var("ENSAMBRIA_ENV")
                .map_err(|_| CoreAuthenticationError::InvalidConfiguration)?;
            let flag = std::env::var("ENSAMBRIA_DEV_INSECURE_GRPC").ok();
            return Self::connect_plaintext(&endpoint, &environment, flag.as_deref()).await;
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
        let identity = GrpcIdentityAuthentication::connect_with_tls(&endpoint, tls.clone())
            .await
            .map_err(|_| CoreAuthenticationError::Unavailable)?;
        let tenancy = GrpcTenancyAccess::connect_with_tls(&endpoint, tls)
            .await
            .map_err(|_| CoreAuthenticationError::Unavailable)?;
        Ok(Self {
            identity: Arc::new(identity),
            tenancy: Arc::new(tenancy),
        })
    }

    async fn connect_plaintext(
        endpoint: &str,
        environment: &str,
        dev_insecure_grpc: Option<&str>,
    ) -> Result<Self, CoreAuthenticationError> {
        if !client_plaintext_is_authorized(environment, dev_insecure_grpc, endpoint) {
            return Err(CoreAuthenticationError::InvalidConfiguration);
        }
        let identity = GrpcIdentityAuthentication::connect(endpoint)
            .await
            .map_err(|_| CoreAuthenticationError::Unavailable)?;
        let tenancy = GrpcTenancyAccess::connect(endpoint)
            .await
            .map_err(|_| CoreAuthenticationError::Unavailable)?;
        Ok(Self {
            identity: Arc::new(identity),
            tenancy: Arc::new(tenancy),
        })
    }

    pub async fn authenticate_bearer(
        &mut self,
        bearer_token: &str,
    ) -> Result<AuthenticatedIdentity, CoreAuthenticationError> {
        self.identity
            .authenticate_bearer(bearer_token)
            .await
            .map_err(map_identity_failure)
    }

    pub async fn require_active_membership(
        &mut self,
        identity_id: Uuid,
        tenant_id: Uuid,
    ) -> Result<ActiveTenantMembership, CoreAuthenticationError> {
        self.tenancy
            .require_active_membership(identity_id, tenant_id)
            .await
            .map_err(map_tenancy_failure)
    }
}

fn map_identity_failure(failure: AuthenticationFailure) -> CoreAuthenticationError {
    match failure {
        AuthenticationFailure::InvalidAccessToken | AuthenticationFailure::InvalidCredentials => {
            CoreAuthenticationError::InvalidCredential
        }
        AuthenticationFailure::InvalidConfiguration
        | AuthenticationFailure::Cryptography
        | AuthenticationFailure::Storage
        | AuthenticationFailure::Unavailable => CoreAuthenticationError::Unavailable,
        _ => CoreAuthenticationError::Forbidden,
    }
}

fn map_tenancy_failure(failure: TenancyFailure) -> CoreAuthenticationError {
    match failure {
        TenancyFailure::Forbidden | TenancyFailure::NotFound => CoreAuthenticationError::Forbidden,
        TenancyFailure::Unavailable => CoreAuthenticationError::Unavailable,
    }
}
#[cfg(test)]
mod tests {
    use super::{CoreAuthenticationClient, CoreAuthenticationError};
    use crate::grpc_security::client_plaintext_is_authorized;
    use tokio::net::TcpListener;
    #[test]
    fn plaintext_endpoint_authorization_accepts_only_loopback_hosts() {
        assert!(client_plaintext_is_authorized(
            "development",
            Some("1"),
            "http://127.0.0.1:22081"
        ));
        assert!(client_plaintext_is_authorized(
            "development",
            Some("1"),
            "http://[::1]:22081"
        ));
        for (environment, flag, endpoint) in [
            ("development", None, "http://127.0.0.1:22081"),
            ("staging", Some("1"), "http://127.0.0.1:22081"),
            ("production", Some("1"), "http://127.0.0.1:22081"),
            ("development", Some("1"), "http://10.0.0.5:22081"),
            ("development", Some("1"), "https://127.0.0.1:22081"),
            ("development", Some("1"), "http://localhost:22081"),
        ] {
            assert!(
                !client_plaintext_is_authorized(environment, flag, endpoint),
                "unexpected plaintext authorization for {environment} {endpoint}"
            );
        }
    }

    #[tokio::test]
    async fn client_configuration_rejects_staging_plaintext_before_connecting() {
        for (environment, flag, endpoint) in [
            ("staging", Some("1"), "http://127.0.0.1:1"),
            ("production", Some("1"), "http://127.0.0.1:1"),
            ("development", None, "http://127.0.0.1:1"),
            ("development", Some("1"), "http://10.0.0.1:22081"),
        ] {
            assert_eq!(
                CoreAuthenticationClient::connect_plaintext(endpoint, environment, flag)
                    .await
                    .err(),
                Some(CoreAuthenticationError::InvalidConfiguration)
            );
        }
    }

    #[tokio::test]
    async fn development_loopback_plaintext_opens_both_core_contract_channels() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test loopback listener must bind");
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let client =
            CoreAuthenticationClient::connect_plaintext(&endpoint, "development", Some("1")).await;

        assert!(client.is_ok());
    }
}
