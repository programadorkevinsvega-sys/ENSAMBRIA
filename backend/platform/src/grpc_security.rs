use std::{fmt, net::SocketAddr, path::PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GrpcListenerSecurity {
    DevelopmentPlaintext,
    MutualTls {
        server_certificate: PathBuf,
        server_key: PathBuf,
        client_ca_certificate: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrpcSecurityConfigurationError {
    InvalidEnvironment,
    PlaintextRequiresDevelopment,
    AddressMustBeLoopback,
    TlsConfigurationIncomplete,
}

impl fmt::Display for GrpcSecurityConfigurationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidEnvironment => "ENSAMBRIA_ENV must be development, staging, or production",
            Self::PlaintextRequiresDevelopment => "PLATFORM gRPC plaintext requires ENSAMBRIA_ENV=development, a loopback listener, and ENSAMBRIA_DEV_INSECURE_GRPC=1",
            Self::AddressMustBeLoopback => "PLATFORM_GRPC_LISTEN_ADDRESS must be loopback for development plaintext",
            Self::TlsConfigurationIncomplete => "PLATFORM gRPC TLS certificate, key, and client CA must be configured together",
        })
    }
}

impl std::error::Error for GrpcSecurityConfigurationError {}

pub fn listener_security(
    environment: &str,
    dev_insecure_grpc: Option<&str>,
    listen_address: SocketAddr,
    server_certificate: Option<PathBuf>,
    server_key: Option<PathBuf>,
    client_ca_certificate: Option<PathBuf>,
) -> Result<GrpcListenerSecurity, GrpcSecurityConfigurationError> {
    if !matches!(environment, "development" | "staging" | "production") {
        return Err(GrpcSecurityConfigurationError::InvalidEnvironment);
    }

    match (server_certificate, server_key, client_ca_certificate) {
        (Some(server_certificate), Some(server_key), Some(client_ca_certificate)) => {
            if dev_insecure_grpc.is_some_and(|value| value != "1") {
                return Err(GrpcSecurityConfigurationError::PlaintextRequiresDevelopment);
            }
            if dev_insecure_grpc == Some("1") && environment != "development" {
                return Err(GrpcSecurityConfigurationError::PlaintextRequiresDevelopment);
            }
            Ok(GrpcListenerSecurity::MutualTls {
                server_certificate,
                server_key,
                client_ca_certificate,
            })
        }
        (None, None, None) => {
            if environment != "development" || dev_insecure_grpc != Some("1") {
                return Err(GrpcSecurityConfigurationError::PlaintextRequiresDevelopment);
            }
            if !listen_address.ip().is_loopback() {
                return Err(GrpcSecurityConfigurationError::AddressMustBeLoopback);
            }
            Ok(GrpcListenerSecurity::DevelopmentPlaintext)
        }
        _ => Err(GrpcSecurityConfigurationError::TlsConfigurationIncomplete),
    }
}

pub fn client_plaintext_is_authorized(
    environment: &str,
    dev_insecure_grpc: Option<&str>,
    endpoint: &str,
) -> bool {
    environment == "development"
        && dev_insecure_grpc == Some("1")
        && endpoint_host_is_loopback(endpoint)
}

fn endpoint_host_is_loopback(endpoint: &str) -> bool {
    let Ok(uri) = endpoint.parse::<http::Uri>() else {
        return false;
    };
    if uri.scheme_str() != Some("http") {
        return false;
    }
    uri.authority()
        .filter(|authority| authority.port_u16().is_some_and(|port| port > 0))
        .and_then(|authority| {
            authority
                .host()
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .ok()
        })
        .is_some_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::{
        GrpcListenerSecurity, GrpcSecurityConfigurationError, client_plaintext_is_authorized,
        listener_security,
    };
    use std::{net::SocketAddr, path::PathBuf};

    fn loopback() -> SocketAddr {
        "127.0.0.1:22090".parse().expect("valid loopback address")
    }

    fn tls_paths() -> (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) {
        (
            Some(PathBuf::from("server.crt")),
            Some(PathBuf::from("server.key")),
            Some(PathBuf::from("client-ca.crt")),
        )
    }

    #[test]
    fn plaintext_listener_requires_explicit_development_flag_and_loopback() {
        assert_eq!(
            listener_security("development", Some("1"), loopback(), None, None, None),
            Ok(GrpcListenerSecurity::DevelopmentPlaintext)
        );
        assert_eq!(
            listener_security(
                "development",
                Some("1"),
                "0.0.0.0:22090".parse().unwrap(),
                None,
                None,
                None
            ),
            Err(GrpcSecurityConfigurationError::AddressMustBeLoopback)
        );
        assert_eq!(
            listener_security("development", None, loopback(), None, None, None),
            Err(GrpcSecurityConfigurationError::PlaintextRequiresDevelopment)
        );
    }

    #[test]
    fn staging_and_production_reject_plaintext_even_with_accidental_flag() {
        for environment in ["staging", "production"] {
            for flag in [None, Some("1")] {
                assert_eq!(
                    listener_security(environment, flag, loopback(), None, None, None),
                    Err(GrpcSecurityConfigurationError::PlaintextRequiresDevelopment)
                );
            }
        }
    }

    #[test]
    fn tls_requires_complete_material_and_non_development_tls_is_allowed() {
        let (cert, key, ca) = tls_paths();
        assert!(matches!(
            listener_security("staging", None, loopback(), cert, key, ca),
            Ok(GrpcListenerSecurity::MutualTls { .. })
        ));
        assert_eq!(
            listener_security(
                "development",
                Some("1"),
                loopback(),
                Some(PathBuf::from("server.crt")),
                Some(PathBuf::from("server.key")),
                None
            ),
            Err(GrpcSecurityConfigurationError::TlsConfigurationIncomplete)
        );
    }

    #[test]
    fn client_plaintext_requires_development_flag_and_ip_loopback_destination() {
        assert!(client_plaintext_is_authorized(
            "development",
            Some("1"),
            "http://127.0.0.1:22081"
        ));
        for (environment, flag, endpoint) in [
            ("development", None, "http://127.0.0.1:22081"),
            ("staging", Some("1"), "http://127.0.0.1:22081"),
            ("production", Some("1"), "http://127.0.0.1:22081"),
            ("development", Some("1"), "http://10.0.0.5:22081"),
            ("development", Some("1"), "https://127.0.0.1:22081"),
            ("development", Some("1"), "http://127.0.0.1:0"),
            ("development", Some("1"), "http://localhost:22081"),
        ] {
            assert!(
                !client_plaintext_is_authorized(environment, flag, endpoint),
                "unexpected plaintext authorization for {environment} {endpoint}"
            );
        }
    }
}
