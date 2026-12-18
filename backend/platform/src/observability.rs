use tracing_subscriber::{EnvFilter, fmt};

pub fn initialize_tracing() -> Result<(), std::io::Error> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    fmt()
        .with_env_filter(filter)
        .json()
        .try_init()
        .map_err(std::io::Error::other)
}
