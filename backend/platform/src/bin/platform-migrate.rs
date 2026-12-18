use std::{error::Error, io, path::PathBuf};

use ensambria_aws_runtime_config::resolve_postgres_url_for_role;
use ensambria_platform::{
    observability::initialize_tracing, platform_migrations::run_platform_migrations_from_path,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    initialize_tracing()?;
    let mut arguments = std::env::args_os().skip(1);
    let migrations_path = arguments
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("platform-migrate requires a migrations directory"))?;
    if arguments.next().is_some() {
        return Err(io::Error::other("unexpected platform-migrate argument").into());
    }
    let database_url = resolve_postgres_url_for_role(
        "core_migrator",
        "MIGRATIONS_DATABASE_URL",
        "backend-platform",
    )
    .await?;
    run_platform_migrations_from_path(&database_url, &migrations_path).await?;
    Ok(())
}
