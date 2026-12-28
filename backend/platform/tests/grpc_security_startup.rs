use std::process::Command;

#[test]
fn platform_process_rejects_staging_plaintext_before_database_startup_when_flag_is_inherited() {
    let output = Command::new(env!("CARGO_BIN_EXE_platform"))
        .env_clear()
        .env("ENSAMBRIA_ENV", "staging")
        .env("ENSAMBRIA_DEV_INSECURE_GRPC", "1")
        .env("PLATFORM_GRPC_LISTEN_ADDRESS", "127.0.0.1:22090")
        .output()
        .expect("PLATFORM startup process must run");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("PLATFORM gRPC plaintext requires ENSAMBRIA_ENV=development"),
        "unexpected PLATFORM startup error: {stderr}"
    );
    assert!(!stderr.contains("DATABASE_URL"));
}
