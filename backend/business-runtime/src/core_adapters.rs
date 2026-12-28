use std::io;

use ensambria_core_identity_auth_contracts::GrpcIdentityAuthentication;
use ensambria_core_tenancy_contracts::GrpcTenancyAccess;
use tonic::transport::{Certificate, ClientTlsConfig, Identity};

pub fn connect_core_adapters()
-> Result<(GrpcIdentityAuthentication, GrpcTenancyAccess), Box<dyn std::error::Error>> {
    let endpoint = std::env::var("CORE_GRPC_ENDPOINT")
        .map_err(|_| io::Error::other("CORE_GRPC_ENDPOINT is required"))?;
    if endpoint.starts_with("http://") {
        let insecure_allowed =
            std::env::var("ENSAMBRIA_DEV_INSECURE_GRPC").is_ok_and(|value| value == "1");
        if !insecure_allowed || !endpoint_host_is_loopback(&endpoint) {
            return Err(io::Error::other("plaintext CORE gRPC requires ENSAMBRIA_DEV_INSECURE_GRPC=1 and a loopback endpoint").into());
        }
        let identity = GrpcIdentityAuthentication::connect_lazy(&endpoint)?;
        let tenancy = GrpcTenancyAccess::connect_lazy(&endpoint)?;
        return Ok((identity, tenancy));
    }
    if !endpoint.starts_with("https://") {
        return Err(io::Error::other("CORE_GRPC_ENDPOINT must use http:// only for authorized loopback development, otherwise https://").into());
    }
    let domain_name = required("CORE_GRPC_DOMAIN_NAME")?;
    let ca = std::fs::read(required("CORE_GRPC_CA_CERT_FILE")?)?;
    let certificate = std::fs::read(required("BUSINESS_GRPC_CLIENT_CERT_FILE")?)?;
    let key = std::fs::read(required("BUSINESS_GRPC_CLIENT_KEY_FILE")?)?;
    let tls = ClientTlsConfig::new()
        .domain_name(domain_name)
        .ca_certificate(Certificate::from_pem(ca))
        .identity(Identity::from_pem(certificate, key));
    let identity = GrpcIdentityAuthentication::connect_with_tls_lazy(&endpoint, tls.clone())?;
    let tenancy = GrpcTenancyAccess::connect_with_tls_lazy(&endpoint, tls)?;
    Ok((identity, tenancy))
}

fn endpoint_host_is_loopback(endpoint: &str) -> bool {
    let Some(authority) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split_once(']').map_or(authority, |pair| pair.0)
    } else {
        authority.rsplit_once(':').map_or(authority, |pair| pair.0)
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

fn required(name: &str) -> Result<String, io::Error> {
    std::env::var(name)
        .map_err(|_| io::Error::other(format!("{name} is required for mTLS CORE gRPC")))
}

#[cfg(test)]
mod tests {
    use super::endpoint_host_is_loopback;

    #[test]
    fn plaintext_core_endpoint_requires_loopback_host() {
        for endpoint in [
            "http://127.0.0.1:22081",
            "http://localhost:22081",
            "http://[::1]:22081",
        ] {
            assert!(endpoint_host_is_loopback(endpoint), "{endpoint}");
        }
        for endpoint in ["http://10.0.0.4:22081", "https://127.0.0.1:22081"] {
            assert!(!endpoint_host_is_loopback(endpoint), "{endpoint}");
        }
    }
}
