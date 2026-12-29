use std::{error::Error, io, time::Duration};

use ensambria_aws_runtime_config::{resolve_postgres_pool_limit, resolve_postgres_url_for_role};
use ensambria_core::{
    health::{
        LIVENESS_SERVICE, READINESS_SERVICE, initialize_health_status, monitor_database_readiness,
    },
    identity_authentication::grpc::authentication_grpc_from_env,
    observability::{initialize_tracing, install_metrics_exporter},
    postgres::PgDatabaseConfiguration,
    runtime_config::CoreRuntimeConfiguration,
    tenancy_access::CoreTenancyAccess,
    tenancy_grpc::CoreTenancyAccessGrpc,
};
use ensambria_core_identity_auth_contracts::grpc::IdentityAuthenticationServer;
use ensambria_core_tenancy_contracts::grpc::TenancyAccessServer;
use sqlx::PgPool;
use tokio::{
    net::TcpListener,
    sync::{oneshot, watch},
    time::timeout,
};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::{Certificate, Endpoint, Identity, Server, ServerTlsConfig};
use tonic_health::pb::{HealthCheckRequest, health_client::HealthClient};
use tonic_health::{ServingStatus, server::health_reporter};
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    match arguments.next() {
        None => run_service().await,
        Some(option) if option == "--healthcheck" => {
            let address = arguments
                .next()
                .ok_or_else(|| io::Error::other("--healthcheck requires a gRPC address"))?;
            if arguments.next().is_some() {
                return Err(io::Error::other("unexpected health-check argument").into());
            }
            let address = address
                .to_str()
                .ok_or_else(|| io::Error::other("health-check address is invalid"))?
                .parse()?;
            health_check(address).await
        }
        Some(_) => Err(io::Error::other("unsupported command-line argument").into()),
    }
}

async fn run_service() -> Result<(), Box<dyn Error>> {
    initialize_tracing()?;
    if let Err(error) = run().await {
        tracing::error!(
            event = "service.startup_or_runtime.failed",
            component = "backend-core",
            operation = "process.run",
            result = "failure",
            failure_class = "startup_or_runtime"
        );
        return Err(error);
    }
    Ok(())
}

async fn health_check(address: std::net::SocketAddr) -> Result<(), Box<dyn Error>> {
    let endpoint = Endpoint::from_shared(format!("http://{address}"))
        .map_err(|_| io::Error::other("health-check address is invalid"))?;
    let channel = timeout(Duration::from_secs(3), endpoint.connect()).await??;
    let mut client = HealthClient::new(channel);

    for service in [LIVENESS_SERVICE, READINESS_SERVICE] {
        let response = timeout(
            Duration::from_secs(3),
            client.check(HealthCheckRequest {
                service: service.to_owned(),
            }),
        )
        .await??
        .into_inner();
        if response.status != ServingStatus::Serving as i32 {
            return Err(
                io::Error::other(format!("CORE health service {service} is not serving")).into(),
            );
        }
    }

    Ok(())
}

async fn run() -> Result<(), Box<dyn Error>> {
    let database_url =
        resolve_postgres_url_for_role("core_identity_auth_runtime", "DATABASE_URL", "backend-core")
            .await?;
    let max_connections = resolve_postgres_pool_limit(
        "client-pool-max",
        "CORE_DATABASE_MAX_CONNECTIONS",
        "DATABASE_URL",
        10,
    )
    .await?;
    let database_configuration =
        PgDatabaseConfiguration::from_url_with_max_connections(&database_url, max_connections)?;
    let tenancy_database_url = resolve_postgres_url_for_role(
        "core_tenancy_runtime",
        "CORE_TENANCY_DATABASE_URL",
        "backend-core",
    )
    .await?;
    let tenancy_max_connections = resolve_postgres_pool_limit(
        "client-pool-max",
        "CORE_TENANCY_DATABASE_MAX_CONNECTIONS",
        "CORE_TENANCY_DATABASE_URL",
        10,
    )
    .await?;
    let tenancy_database_configuration = PgDatabaseConfiguration::from_url_with_max_connections(
        &tenancy_database_url,
        tenancy_max_connections,
    )?;
    let runtime_configuration = CoreRuntimeConfiguration::from_env()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let pool = database_configuration.connect_lazy();
    let tenancy_pool = tenancy_database_configuration.connect_lazy();
    install_metrics_exporter(runtime_configuration.metrics_listen_address)?;

    let (reporter, health_service) = health_reporter();
    initialize_health_status(&reporter).await;

    let listener = TcpListener::bind(runtime_configuration.health_listen_address).await?;
    let health_address = listener.local_addr()?;
    let (shutdown_sender, shutdown_receiver) = oneshot::channel();
    let (monitor_shutdown_sender, monitor_shutdown_receiver) = watch::channel(false);
    let (grpc_shutdown_sender, grpc_shutdown_receiver) = watch::channel(false);
    let monitor = tokio::spawn(monitor_database_readiness(
        pool.clone(),
        tenancy_pool.clone(),
        reporter.clone(),
        runtime_configuration.health_check_interval,
        runtime_configuration.health_check_timeout,
        monitor_shutdown_receiver,
    ));
    let mut grpc = match runtime_configuration.grpc {
        Some(grpc_configuration) => Some(tokio::spawn(run_core_grpc_server(
            pool.clone(),
            tenancy_pool.clone(),
            grpc_configuration.listen_address,
            grpc_configuration.tls,
            grpc_shutdown_receiver,
        ))),
        None => None,
    };

    tracing::info!(
        event = "service.started",
        component = "backend-core",
        operation = "process.start",
        service = "backend-core",
        health_address = %health_address,
        liveness_service = LIVENESS_SERVICE,
        readiness_service = READINESS_SERVICE,
        result = "success"
    );

    let incoming = TcpListenerStream::new(listener);
    let server = Server::builder()
        .trace_fn(health_request_span)
        .add_service(health_service)
        .serve_with_incoming_shutdown(incoming, async {
            if shutdown_receiver.await.is_err() {
                tracing::error!(
                    event = "service.shutdown_signal.failed",
                    component = "backend-core",
                    operation = "health_server.shutdown",
                    dependency = "shutdown_channel",
                );
            }
        });
    tokio::pin!(server);

    tokio::select! {
        result = &mut server => result?,
        grpc_result = async {
            if let Some(task) = grpc.as_mut() {
                Some(task.await)
            } else {
                std::future::pending::<Option<Result<Result<(), Box<dyn Error + Send + Sync>>, tokio::task::JoinError>>>().await
            }
        } => {
            return match grpc_result {
                Some(Ok(Ok(()))) => Err(io::Error::other("CORE gRPC server stopped unexpectedly").into()),
                Some(Ok(Err(error))) => Err(error),
                Some(Err(error)) => Err(Box::new(error)),
                None => unreachable!("the gRPC task branch is pending when gRPC is disabled"),
            };
        }
        signal_result = shutdown_signal() => {
            signal_result?;
            reporter.set_service_status(LIVENESS_SERVICE, ServingStatus::NotServing).await;
            reporter.set_service_status(READINESS_SERVICE, ServingStatus::NotServing).await;
            reporter.set_service_status("", ServingStatus::NotServing).await;
            monitor_shutdown_sender.send(true)?;
            if grpc.is_some() && grpc_shutdown_sender.send(true).is_err() {
                tracing::warn!(
                    event = "service.grpc_shutdown_channel.closed",
                    component = "backend-core",
                    operation = "grpc_server.shutdown",
                    result = "grpc_task_already_finished"
                );
            }
            shutdown_sender.send(()).map_err(|_| io::Error::other("health server shutdown channel closed"))?;
            server.await?;
        }
    }

    if let Err(error) = monitor.await {
        tracing::error!(
            event = "service.readiness_monitor.join_failed",
            component = "backend-core",
            operation = "readiness.monitor.stop",
            result = "failure",
            failure_class = "task_join"
        );
        return Err(Box::new(error));
    }

    if let Some(grpc) = grpc {
        match grpc.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::error!(
                    event = "service.grpc_server.failed",
                    component = "backend-core",
                    operation = "grpc.server.run",
                    result = "failure",
                    failure_class = "grpc_runtime",
                    detail = %error
                );
                return Err(error);
            }
            Err(error) => {
                tracing::error!(
                    event = "service.grpc_server.join_failed",
                    component = "backend-core",
                    operation = "grpc.server.stop",
                    result = "failure",
                    failure_class = "task_join"
                );
                return Err(Box::new(error));
            }
        }
    }

    pool.close().await;
    tenancy_pool.close().await;
    tracing::info!(
        event = "service.stopped",
        component = "backend-core",
        operation = "process.stop",
        service = "backend-core",
        result = "success"
    );
    Ok(())
}

async fn run_core_grpc_server(
    identity_pool: PgPool,
    tenancy_pool: PgPool,
    listen_address: std::net::SocketAddr,
    tls_files: Option<ensambria_core::runtime_config::CoreGrpcTlsFiles>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let identity = authentication_grpc_from_env(identity_pool)?;
    let tenancy = CoreTenancyAccessGrpc::new(CoreTenancyAccess::new(tenancy_pool));
    let listener = TcpListener::bind(listen_address).await?;
    let incoming = TcpListenerStream::new(listener);
    let mut server = Server::builder();
    if let Some(files) = tls_files {
        let tls = core_server_tls_config(&files)?;
        server = server
            .tls_config(tls)
            .map_err(|_| io::Error::other("CORE gRPC TLS material is invalid"))?;
    } else {
        tracing::warn!(
            event = "core.grpc.dev_plaintext_listener_enabled",
            component = "backend-core",
            operation = "grpc.listen",
            listen_address = %listen_address,
            result = "development_only_plaintext"
        );
    }
    server
        .add_service(IdentityAuthenticationServer::new(identity))
        .add_service(TenancyAccessServer::new(tenancy))
        .serve_with_incoming_shutdown(incoming, async {
            while !*shutdown.borrow() {
                if shutdown.changed().await.is_err() {
                    break;
                }
            }
        })
        .await?;
    Ok(())
}

fn core_server_tls_config(
    files: &ensambria_core::runtime_config::CoreGrpcTlsFiles,
) -> Result<ServerTlsConfig, io::Error> {
    let server_certificate = std::fs::read(&files.server_cert_file).map_err(|_| {
        io::Error::other("configured CORE gRPC server certificate could not be read")
    })?;
    let server_key = std::fs::read(&files.server_key_file)
        .map_err(|_| io::Error::other("configured CORE gRPC server key could not be read"))?;
    let client_ca_certificate = std::fs::read(&files.client_ca_cert_file).map_err(|_| {
        io::Error::other("configured CORE gRPC client CA certificate could not be read")
    })?;
    Ok(ServerTlsConfig::new()
        .identity(Identity::from_pem(server_certificate, server_key))
        .client_ca_root(Certificate::from_pem(client_ca_certificate))
        .client_auth_optional(false))
}

fn health_request_span(request: &http::Request<()>) -> tracing::Span {
    let correlation_id = request
        .headers()
        .get("x-correlation-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .unwrap_or_else(Uuid::now_v7);
    let trace_id = request
        .headers()
        .get("traceparent")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_trace_id)
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::now_v7().simple().to_string());

    tracing::info_span!(
        "grpc.health.request",
        component = "backend-core",
        operation = %request.uri().path(),
        correlation_id = %correlation_id,
        trace_id = %trace_id
    )
}

fn parse_trace_id(traceparent: &str) -> Option<&str> {
    let bytes = traceparent.as_bytes();
    if bytes.len() != 55 || bytes[2] != b'-' || bytes[35] != b'-' || bytes[52] != b'-' {
        return None;
    }
    if &bytes[..2] != b"00" {
        return None;
    }

    let trace_id = &traceparent[3..35];
    let span_id = &traceparent[36..52];
    let flags = &traceparent[53..55];
    let is_hex = |value: &str| value.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !is_hex(trace_id)
        || !is_hex(span_id)
        || !is_hex(flags)
        || trace_id.bytes().all(|byte| byte == b'0')
        || span_id.bytes().all(|byte| byte == b'0')
    {
        return None;
    }

    Some(trace_id)
}

async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await
    }
}

#[cfg(test)]
mod tests {
    use super::parse_trace_id;

    #[test]
    fn accepts_valid_w3c_traceparent_and_rejects_malformed_context() {
        assert_eq!(
            parse_trace_id("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"),
            Some("4bf92f3577b34da6a3ce929d0e0e4736")
        );
        assert_eq!(
            parse_trace_id("00-00000000000000000000000000000000-00f067aa0ba902b7-01"),
            None
        );
        assert_eq!(parse_trace_id("invalid"), None);
    }
}

#[cfg(test)]
mod tls_tests {
    use super::core_server_tls_config;
    use ensambria_core::runtime_config::CoreGrpcTlsFiles;
    use std::{fs, io, path::PathBuf, process::Command};
    use tonic::transport::Server;

    struct TemporaryTlsMaterial(PathBuf);

    impl TemporaryTlsMaterial {
        fn generate() -> Self {
            let directory = std::env::temp_dir()
                .join(format!("ensambria-core-tls-test-{}", uuid::Uuid::now_v7()));
            fs::create_dir(&directory).expect("temporary TLS directory must be created");
            let certificate = directory.join("service.crt");
            let key = directory.join("service.key");
            let status = Command::new("openssl")
                .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout"])
                .arg(&key)
                .arg("-out")
                .arg(&certificate)
                .args(["-subj", "/CN=localhost", "-days", "1"])
                .output()
                .expect("OpenSSL must be available for ephemeral TLS test material");
            assert!(
                status.status.success(),
                "OpenSSL could not generate test TLS material"
            );
            Self(directory)
        }

        fn files(&self) -> CoreGrpcTlsFiles {
            let certificate = self.0.join("service.crt");
            CoreGrpcTlsFiles {
                server_cert_file: certificate.clone(),
                server_key_file: self.0.join("service.key"),
                client_ca_cert_file: certificate,
            }
        }
    }

    impl Drop for TemporaryTlsMaterial {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn complete_valid_tls_material_configures_mandatory_client_authentication() {
        let material = TemporaryTlsMaterial::generate();
        let tls = core_server_tls_config(&material.files()).expect("complete TLS files must load");

        Server::builder()
            .tls_config(tls)
            .expect("valid certificate, private key and client CA must configure mTLS");
    }

    #[test]
    fn invalid_tls_material_fails_closed_without_disclosing_file_contents() {
        let material = TemporaryTlsMaterial::generate();
        let files = material.files();
        fs::write(&files.server_key_file, b"not a private key")
            .expect("invalid test key must be written");
        let result = core_server_tls_config(&files).and_then(|tls| {
            Server::builder()
                .tls_config(tls)
                .map(|_| ())
                .map_err(|_| io::Error::other("CORE gRPC TLS material is invalid"))
        });

        assert!(result.is_err());
        assert!(
            !result
                .unwrap_err()
                .to_string()
                .contains("not a private key")
        );
    }
}
