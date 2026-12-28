use std::{env, error::Error, fmt, net::SocketAddr, path::PathBuf, str::FromStr, time::Duration};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreRuntimeConfiguration {
    pub health_listen_address: SocketAddr,
    pub health_check_interval: Duration,
    pub health_check_timeout: Duration,
    pub metrics_listen_address: SocketAddr,
    pub grpc: Option<CoreGrpcRuntimeConfiguration>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreGrpcRuntimeConfiguration {
    pub listen_address: SocketAddr,
    /// `None` selects the development-only plaintext listener; it is only
    /// accepted for a loopback address. Staging/production systemd units always
    /// provide the three certificate paths and therefore keep mutual TLS.
    pub tls: Option<CoreGrpcTlsFiles>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreGrpcTlsFiles {
    pub server_cert_file: PathBuf,
    pub server_key_file: PathBuf,
    pub client_ca_cert_file: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreRuntimeConfigurationError {
    MissingVariable(&'static str),
    InvalidVariable(&'static str),
    AddressMustBeLoopback(&'static str),
    GrpcConfigurationIncomplete,
    GrpcPlaintextRequiresDevelopment,
    HealthCheckIntervalMustBePositive,
    HealthCheckTimeoutMustBePositive,
}

impl fmt::Display for CoreRuntimeConfigurationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingVariable(name) => {
                write!(formatter, "required environment variable {name} is missing")
            }
            Self::InvalidVariable(name) => {
                write!(formatter, "environment variable {name} is invalid")
            }
            Self::AddressMustBeLoopback(name) => {
                write!(
                    formatter,
                    "environment variable {name} must use a loopback address"
                )
            }
            Self::GrpcConfigurationIncomplete => formatter.write_str(
                "CORE gRPC listener address, server certificate, server key, and client CA must be configured together",
            ),
            Self::GrpcPlaintextRequiresDevelopment => formatter.write_str(
                "CORE gRPC plaintext requires ENSAMBRIA_ENV=development, a loopback listener, and ENSAMBRIA_DEV_INSECURE_GRPC=1",
            ),
            Self::HealthCheckIntervalMustBePositive => {
                formatter.write_str("CORE_HEALTH_CHECK_INTERVAL_MS must be positive")
            }
            Self::HealthCheckTimeoutMustBePositive => {
                formatter.write_str("CORE_HEALTH_CHECK_TIMEOUT_MS must be positive")
            }
        }
    }
}

impl Error for CoreRuntimeConfigurationError {}

impl CoreRuntimeConfiguration {
    pub fn from_env() -> Result<Self, CoreRuntimeConfigurationError> {
        let environment = parse_environment()?;
        let dev_insecure_grpc = parse_dev_insecure_grpc(environment)?;
        let health_listen_address = parse_loopback_address("CORE_HEALTH_LISTEN_ADDRESS")?;
        let metrics_listen_address = parse_loopback_address("CORE_METRICS_LISTEN_ADDRESS")?;
        let grpc_listen_address = parse_optional_service_address("CORE_GRPC_LISTEN_ADDRESS")?;
        let health_check_interval_ms = parse_required::<u64>("CORE_HEALTH_CHECK_INTERVAL_MS")?;
        let health_check_timeout_ms = parse_required::<u64>("CORE_HEALTH_CHECK_TIMEOUT_MS")?;
        let grpc_server_cert_file = parse_optional_path("CORE_GRPC_SERVER_CERT_FILE")?;
        let grpc_server_key_file = parse_optional_path("CORE_GRPC_SERVER_KEY_FILE")?;
        let grpc_client_ca_cert_file = parse_optional_path("CORE_GRPC_CLIENT_CA_CERT_FILE")?;

        if health_check_interval_ms == 0 {
            return Err(CoreRuntimeConfigurationError::HealthCheckIntervalMustBePositive);
        }
        if health_check_timeout_ms == 0 {
            return Err(CoreRuntimeConfigurationError::HealthCheckTimeoutMustBePositive);
        }

        Ok(Self {
            health_listen_address,
            health_check_interval: Duration::from_millis(health_check_interval_ms),
            health_check_timeout: Duration::from_millis(health_check_timeout_ms),
            metrics_listen_address,
            grpc: build_grpc_configuration(
                environment,
                dev_insecure_grpc,
                grpc_listen_address,
                grpc_server_cert_file,
                grpc_server_key_file,
                grpc_client_ca_cert_file,
            )?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RuntimeEnvironment {
    Development,
    Staging,
    Production,
}

fn parse_environment() -> Result<RuntimeEnvironment, CoreRuntimeConfigurationError> {
    match env::var("ENSAMBRIA_ENV").as_deref() {
        Ok("development") => Ok(RuntimeEnvironment::Development),
        Ok("staging") => Ok(RuntimeEnvironment::Staging),
        Ok("production") => Ok(RuntimeEnvironment::Production),
        Ok(_) => Err(CoreRuntimeConfigurationError::InvalidVariable(
            "ENSAMBRIA_ENV",
        )),
        Err(env::VarError::NotPresent) => Err(CoreRuntimeConfigurationError::MissingVariable(
            "ENSAMBRIA_ENV",
        )),
        Err(env::VarError::NotUnicode(_)) => Err(CoreRuntimeConfigurationError::InvalidVariable(
            "ENSAMBRIA_ENV",
        )),
    }
}

fn parse_dev_insecure_grpc(
    environment: RuntimeEnvironment,
) -> Result<bool, CoreRuntimeConfigurationError> {
    match env::var("ENSAMBRIA_DEV_INSECURE_GRPC") {
        Ok(value) => validate_dev_insecure_grpc(environment, Some(&value)),
        Err(env::VarError::NotPresent) => validate_dev_insecure_grpc(environment, None),
        Err(env::VarError::NotUnicode(_)) => Err(CoreRuntimeConfigurationError::InvalidVariable(
            "ENSAMBRIA_DEV_INSECURE_GRPC",
        )),
    }
}

fn validate_dev_insecure_grpc(
    environment: RuntimeEnvironment,
    value: Option<&str>,
) -> Result<bool, CoreRuntimeConfigurationError> {
    match value {
        Some("1") if environment == RuntimeEnvironment::Development => Ok(true),
        Some("1") => Err(CoreRuntimeConfigurationError::GrpcPlaintextRequiresDevelopment),
        Some(_) => Err(CoreRuntimeConfigurationError::InvalidVariable(
            "ENSAMBRIA_DEV_INSECURE_GRPC",
        )),
        None => Ok(false),
    }
}

fn parse_loopback_address(name: &'static str) -> Result<SocketAddr, CoreRuntimeConfigurationError> {
    let value = env::var(name).map_err(|error| match error {
        env::VarError::NotPresent => CoreRuntimeConfigurationError::MissingVariable(name),
        env::VarError::NotUnicode(_) => CoreRuntimeConfigurationError::InvalidVariable(name),
    })?;
    parse_loopback_address_value(name, &value)
}

fn parse_optional_service_address(
    name: &'static str,
) -> Result<Option<SocketAddr>, CoreRuntimeConfigurationError> {
    match env::var(name) {
        Ok(value) => parse_service_address_value(name, &value).map(Some),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(CoreRuntimeConfigurationError::InvalidVariable(name))
        }
    }
}

fn parse_service_address_value(
    name: &'static str,
    value: &str,
) -> Result<SocketAddr, CoreRuntimeConfigurationError> {
    let address = SocketAddr::from_str(value)
        .map_err(|_| CoreRuntimeConfigurationError::InvalidVariable(name))?;
    if address.port() == 0 {
        return Err(CoreRuntimeConfigurationError::InvalidVariable(name));
    }

    Ok(address)
}

fn build_grpc_configuration(
    environment: RuntimeEnvironment,
    dev_insecure_grpc: bool,
    listen_address: Option<SocketAddr>,
    server_cert_file: Option<PathBuf>,
    server_key_file: Option<PathBuf>,
    client_ca_cert_file: Option<PathBuf>,
) -> Result<Option<CoreGrpcRuntimeConfiguration>, CoreRuntimeConfigurationError> {
    match (
        listen_address,
        server_cert_file,
        server_key_file,
        client_ca_cert_file,
    ) {
        (None, None, None, None) => Ok(None),
        (Some(listen_address), None, None, None) => {
            if environment != RuntimeEnvironment::Development || !dev_insecure_grpc {
                return Err(CoreRuntimeConfigurationError::GrpcPlaintextRequiresDevelopment);
            }
            if !listen_address.ip().is_loopback() {
                return Err(CoreRuntimeConfigurationError::AddressMustBeLoopback(
                    "CORE_GRPC_LISTEN_ADDRESS",
                ));
            }
            Ok(Some(CoreGrpcRuntimeConfiguration {
                listen_address,
                tls: None,
            }))
        }
        (
            Some(listen_address),
            Some(server_cert_file),
            Some(server_key_file),
            Some(client_ca_cert_file),
        ) => Ok(Some(CoreGrpcRuntimeConfiguration {
            listen_address,
            tls: Some(CoreGrpcTlsFiles {
                server_cert_file,
                server_key_file,
                client_ca_cert_file,
            }),
        })),
        _ => Err(CoreRuntimeConfigurationError::GrpcConfigurationIncomplete),
    }
}

fn parse_loopback_address_value(
    name: &'static str,
    value: &str,
) -> Result<SocketAddr, CoreRuntimeConfigurationError> {
    let address = SocketAddr::from_str(value)
        .map_err(|_| CoreRuntimeConfigurationError::InvalidVariable(name))?;
    if !address.ip().is_loopback() {
        return Err(CoreRuntimeConfigurationError::AddressMustBeLoopback(name));
    }
    if address.port() == 0 {
        return Err(CoreRuntimeConfigurationError::InvalidVariable(name));
    }

    Ok(address)
}

fn parse_required<T: FromStr>(name: &'static str) -> Result<T, CoreRuntimeConfigurationError> {
    let value = env::var(name).map_err(|error| match error {
        env::VarError::NotPresent => CoreRuntimeConfigurationError::MissingVariable(name),
        env::VarError::NotUnicode(_) => CoreRuntimeConfigurationError::InvalidVariable(name),
    })?;

    value
        .parse()
        .map_err(|_| CoreRuntimeConfigurationError::InvalidVariable(name))
}

fn parse_optional_path(
    name: &'static str,
) -> Result<Option<PathBuf>, CoreRuntimeConfigurationError> {
    match env::var(name) {
        Ok(value) if value.trim().is_empty() => {
            Err(CoreRuntimeConfigurationError::InvalidVariable(name))
        }
        Ok(value) => Ok(Some(PathBuf::from(value))),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(CoreRuntimeConfigurationError::InvalidVariable(name))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        CoreRuntimeConfigurationError, RuntimeEnvironment, build_grpc_configuration,
        parse_loopback_address_value, parse_service_address_value,
    };

    #[test]
    fn rejects_non_loopback_listener_addresses() {
        let result = parse_loopback_address_value("CORE_HEALTH_LISTEN_ADDRESS", "0.0.0.0:50051");

        assert!(matches!(
            result,
            Err(CoreRuntimeConfigurationError::AddressMustBeLoopback(
                "CORE_HEALTH_LISTEN_ADDRESS"
            ))
        ));
    }

    #[test]
    fn rejects_ephemeral_runtime_listener_ports() {
        let result = parse_loopback_address_value("CORE_HEALTH_LISTEN_ADDRESS", "127.0.0.1:0");

        assert_eq!(
            result,
            Err(CoreRuntimeConfigurationError::InvalidVariable(
                "CORE_HEALTH_LISTEN_ADDRESS"
            ))
        );
    }

    #[test]
    fn optional_grpc_listener_keeps_mtls_complete_and_dev_plaintext_loopback_only() {
        assert_eq!(
            build_grpc_configuration(
                RuntimeEnvironment::Development,
                false,
                None,
                None,
                None,
                None
            ),
            Ok(None)
        );
        assert_eq!(
            build_grpc_configuration(
                RuntimeEnvironment::Development,
                true,
                Some("10.0.0.5:22081".parse().unwrap()),
                None,
                None,
                None
            ),
            Err(CoreRuntimeConfigurationError::AddressMustBeLoopback(
                "CORE_GRPC_LISTEN_ADDRESS"
            ))
        );
        assert_eq!(
            build_grpc_configuration(
                RuntimeEnvironment::Development,
                true,
                Some("10.0.0.5:22081".parse().unwrap()),
                Some(PathBuf::from("/etc/ensambria/service.crt")),
                Some(PathBuf::from("/etc/ensambria/service.key")),
                None,
            ),
            Err(CoreRuntimeConfigurationError::GrpcConfigurationIncomplete)
        );
        let plaintext = build_grpc_configuration(
            RuntimeEnvironment::Development,
            true,
            Some("127.0.0.1:22081".parse().unwrap()),
            None,
            None,
            None,
        )
        .expect("loopback-only listener selects the dev plaintext mode")
        .expect("configuration is present");
        assert_eq!(plaintext.tls, None);
        let mtls = build_grpc_configuration(
            RuntimeEnvironment::Staging,
            false,
            Some("10.0.0.5:22081".parse().unwrap()),
            Some(PathBuf::from("/etc/ensambria/service.crt")),
            Some(PathBuf::from("/etc/ensambria/service.key")),
            Some(PathBuf::from("/etc/ensambria/ca.crt")),
        )
        .expect("complete certificate set keeps the mutual-TLS listener")
        .expect("configuration is present");
        assert_eq!(mtls.listen_address, "10.0.0.5:22081".parse().unwrap());
        assert!(mtls.tls.is_some());
        for environment in [RuntimeEnvironment::Staging, RuntimeEnvironment::Production] {
            for flag_enabled in [false, true] {
                assert_eq!(
                    build_grpc_configuration(
                        environment,
                        flag_enabled,
                        Some("127.0.0.1:22081".parse().unwrap()),
                        None,
                        None,
                        None
                    ),
                    Err(CoreRuntimeConfigurationError::GrpcPlaintextRequiresDevelopment)
                );
            }
        }
        assert_eq!(
            build_grpc_configuration(
                RuntimeEnvironment::Development,
                false,
                Some("127.0.0.1:22081".parse().unwrap()),
                None,
                None,
                None
            ),
            Err(CoreRuntimeConfigurationError::GrpcPlaintextRequiresDevelopment)
        );
    }

    #[test]
    fn grpc_listener_accepts_private_interface_and_rejects_ephemeral_port() {
        assert_eq!(
            parse_service_address_value("CORE_GRPC_LISTEN_ADDRESS", "10.0.0.5:22081"),
            Ok("10.0.0.5:22081".parse().unwrap())
        );
        assert_eq!(
            parse_service_address_value("CORE_GRPC_LISTEN_ADDRESS", "10.0.0.5:0"),
            Err(CoreRuntimeConfigurationError::InvalidVariable(
                "CORE_GRPC_LISTEN_ADDRESS"
            ))
        );
    }

    #[test]
    fn accidental_development_plaintext_flag_is_rejected_outside_development() {
        assert_eq!(
            super::validate_dev_insecure_grpc(RuntimeEnvironment::Staging, Some("1")),
            Err(CoreRuntimeConfigurationError::GrpcPlaintextRequiresDevelopment)
        );
        assert_eq!(
            super::validate_dev_insecure_grpc(RuntimeEnvironment::Production, Some("1")),
            Err(CoreRuntimeConfigurationError::GrpcPlaintextRequiresDevelopment)
        );
        assert_eq!(
            super::validate_dev_insecure_grpc(RuntimeEnvironment::Development, None),
            Ok(false)
        );
    }
}
