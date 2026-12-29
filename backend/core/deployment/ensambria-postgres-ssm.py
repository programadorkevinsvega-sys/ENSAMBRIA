#!/usr/bin/python3
"""Narrow SSM Parameter Store broker for unprivileged ENSAMBRIA services.

Operates as a systemd socket-activated daemon (ensambria-postgres-ssm.socket +
ensambria-postgres-ssm@.service). Runs as root; service accounts connect over
a Unix socket and are authorized by their kernel-verified UID. The app-principal
private key and AWS config remain root-only; decrypted values are written only
to the requesting connection and never logged.

The legacy CLI mode (sudo-based) is intentionally removed. NoNewPrivileges=true
in service units is incompatible with SUID sudo escalation; the socket protocol
is the only supported access path.

Protocol (newline-delimited over the Unix socket):
  Request:  <operation> <environment> <name>\\n
  Response: <json-value>\\n   on success
            ERROR <message>\\n on failure

Allowed operations:
  role     <env> <role-name>   → JSON credential object
  capacity <env> <name>        → decimal string (pool size)
  identity <env> check         → AWS account ID string
"""

from __future__ import annotations

from email.utils import parseaddr
import json
import os
import pwd
import re
import shutil
import socket
import subprocess
import sys
from typing import Any

AWS_PROFILE = "ensambria-staging"
AWS_REGION = "us-east-1"
AWS_CONFIG_FILE = "/root/.aws/config"
AWS_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
ACCOUNT_ID = "939529920494"

# Unix socket path; must match ensambria-postgres-ssm.socket ListenStream=
SOCKET_PATH = "/run/ensambria-postgres-ssm.sock"

# Systemd socket activation: fd 3 is the first passed socket
SD_LISTEN_FDS_START = 3

ROLE_ACCESS: dict[str, set[str]] = {
    "ensambria-core": {
        "core_identity_auth_runtime",
        "core_outbox_relay",
    },
    "ensambria-core-email-worker": {"core_email_worker"},
    "ensambria-core-migrator": {"core_migrator"},
    "ensambria-business": {
        "core_identity_auth_runtime",
        "core_tenancy_runtime",
        "business_establishment_catalog_runtime",
    },
}
CAPACITY_ACCESS: dict[str, set[str]] = {
    "ensambria-core": {"client-pool-max"},
    "ensambria-core-email-worker": {"worker-pool-max"},
    "ensambria-business": {"client-pool-max"},
    "ensambria-core-migrator": set(),
}
SECRET_ACCESS: dict[str, set[str]] = {
    "ensambria-core-email-worker": {"smtp", "resend"},
}

ENVIRONMENT_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,31}$")
ROLE_PATTERN = re.compile(r"^[a-z_][a-z0-9_]{0,62}$")
HOST_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9.-]{0,252}$")
DATABASE_PATTERN = re.compile(r"^[A-Za-z0-9_-]{1,63}$")


class BrokerError(Exception):
    pass


# ---------------------------------------------------------------------------
# SSM helpers (unchanged from previous version)
# ---------------------------------------------------------------------------

def postgres_secret_prefix_parameter_name(environment: str) -> str:
    if not ENVIRONMENT_PATTERN.fullmatch(environment):
        raise BrokerError("environment name is invalid")
    return f"/ensambria/{environment}/postgres/secret-prefix"


def postgres_role_parameter_name(environment: str, prefix: str, role: str) -> str:
    if not ENVIRONMENT_PATTERN.fullmatch(environment):
        raise BrokerError("environment name is invalid")
    if not ROLE_PATTERN.fullmatch(role):
        raise BrokerError("PostgreSQL role name is invalid")
    postgres_root = f"/ensambria/{environment}/postgres"
    expected_prefix = f"{postgres_root}/credentials"
    if prefix != expected_prefix:
        raise BrokerError("PostgreSQL credential prefix does not match the installer contract")
    return f"{expected_prefix}/{role}"


def aws_cli(*arguments: str) -> dict[str, Any]:
    aws = shutil.which("aws", path=AWS_PATH)
    if aws is None:
        raise BrokerError("AWS CLI is unavailable")
    environment = {
        "PATH": AWS_PATH,
        "HOME": "/root",
        "AWS_CONFIG_FILE": AWS_CONFIG_FILE,
        "AWS_PROFILE": AWS_PROFILE,
        "AWS_REGION": AWS_REGION,
    }
    result = subprocess.run(
        [aws, *arguments, "--output", "json"],
        check=False,
        capture_output=True,
        text=True,
        env=environment,
        timeout=20,
    )
    if result.returncode != 0:
        raise BrokerError("AWS request failed")
    try:
        document = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise BrokerError("AWS returned invalid JSON") from error
    if not isinstance(document, dict):
        raise BrokerError("AWS returned an invalid response")
    return document


def get_parameter(environment: str, parameter_type: str, name: str) -> str:
    if not ENVIRONMENT_PATTERN.fullmatch(environment):
        raise BrokerError("environment name is invalid")
    if parameter_type == "SecureString":
        if not ROLE_PATTERN.fullmatch(name):
            raise BrokerError("PostgreSQL role name is invalid")
        prefix_parameter_name = postgres_secret_prefix_parameter_name(environment)
        prefix_document = aws_cli("ssm", "get-parameter", "--name", prefix_parameter_name)
        prefix_parameter = prefix_document.get("Parameter")
        if not isinstance(prefix_parameter, dict):
            raise BrokerError("PostgreSQL credential prefix parameter is invalid")
        if (prefix_parameter.get("Name") != prefix_parameter_name
                or prefix_parameter.get("Type") != "String"):
            raise BrokerError("PostgreSQL credential prefix must be the expected SSM String")
        prefix = prefix_parameter.get("Value")
        parameter_name = postgres_role_parameter_name(environment, prefix, name)
        document = aws_cli(
            "ssm", "get-parameter", "--name", parameter_name, "--with-decryption",
        )
    elif parameter_type == "String":
        if name not in {"client-pool-max", "worker-pool-max"}:
            raise BrokerError("PostgreSQL capacity parameter is not allowed")
        parameter_name = f"/ensambria/{environment}/postgres/capacity/{name}"
        document = aws_cli("ssm", "get-parameter", "--name", parameter_name)
    else:
        raise BrokerError("parameter type is not allowed")

    parameter = document.get("Parameter")
    if not isinstance(parameter, dict) or parameter.get("Name") != parameter_name:
        raise BrokerError("SSM parameter response does not match the requested path")
    if parameter.get("Type") != parameter_type:
        raise BrokerError("SSM parameter type does not match the role contract")
    value = parameter.get("Value")
    if not isinstance(value, str) or not value:
        raise BrokerError("SSM parameter value is empty or invalid")

    if parameter_type == "SecureString":
        try:
            credentials = json.loads(value)
        except json.JSONDecodeError as error:
            raise BrokerError("PostgreSQL role parameter is invalid JSON") from error
        if not isinstance(credentials, dict):
            raise BrokerError("PostgreSQL role parameter is not an object")
        if credentials.get("username") != name:
            raise BrokerError("PostgreSQL credential username does not match its role")
        if not isinstance(credentials.get("password"), str) or not credentials["password"]:
            raise BrokerError("PostgreSQL credential password is missing")
        if not isinstance(credentials.get("database"), str) or not DATABASE_PATTERN.fullmatch(credentials["database"]):
            raise BrokerError("PostgreSQL database name is invalid")
        if not isinstance(credentials.get("host"), str) or not HOST_PATTERN.fullmatch(credentials["host"]):
            raise BrokerError("PostgreSQL server host is invalid")
        if type(credentials.get("port")) is not int or not 1 <= credentials["port"] <= 65535:
            raise BrokerError("PostgreSQL server port is invalid")
        if credentials.get("sslmode") != "verify-full":
            raise BrokerError("PostgreSQL TLS mode must be verify-full")
    else:
        if not value.isdecimal() or int(value) <= 0:
            raise BrokerError("PostgreSQL capacity must be a positive integer")

    return value


def get_smtp_secret(environment: str) -> str:
    """Return only the fixed CORE SMTP secret for the authorized email worker."""
    if not ENVIRONMENT_PATTERN.fullmatch(environment):
        raise BrokerError("environment name is invalid")

    secret_name = f"ensambria/{environment}/core/email/smtp"
    document = aws_cli(
        "secretsmanager", "get-secret-value", "--secret-id", secret_name,
    )
    if document.get("Name") != secret_name:
        raise BrokerError("SMTP secret response name does not match the requested secret")

    value = document.get("SecretString")
    if not isinstance(value, str) or not value or len(value.encode("utf-8")) > 8192:
        raise BrokerError("SMTP secret value is empty or exceeds the allowed size")
    try:
        secret = json.loads(value)
    except json.JSONDecodeError as error:
        raise BrokerError("SMTP secret is invalid JSON") from error

    required_fields = {"host", "port", "username", "password", "from"}
    if type(secret) is not dict or set(secret) != required_fields:
        raise BrokerError("SMTP secret does not match the required schema")
    if (
        not isinstance(secret["host"], str)
        or not HOST_PATTERN.fullmatch(secret["host"])
        or "replace_with" in secret["host"].casefold()
        or "://" in secret["host"]
        or type(secret["port"]) is not int
        or not 1 <= secret["port"] <= 65535
    ):
        raise BrokerError("SMTP secret host or port is invalid")
    for field in ("username", "password", "from"):
        field_value = secret[field]
        if (
            not isinstance(field_value, str)
            or not field_value.strip()
            or "replace_with" in field_value.casefold()
        ):
            raise BrokerError(f"SMTP secret field {field} is missing or unresolved")

    # Normalize formatted/multiline Secrets Manager JSON to the broker's
    # newline-delimited IPC framing. Secret values remain opaque to the broker.
    normalized = json.dumps(secret, separators=(",", ":"), ensure_ascii=True)
    if len(normalized.encode("utf-8")) > 16 * 1024:
        raise BrokerError("SMTP secret exceeds the broker response size limit")
    return normalized


def get_resend_secret(environment: str) -> str:
    """Return only the fixed CORE Resend API secret for the authorized email worker."""
    if not ENVIRONMENT_PATTERN.fullmatch(environment):
        raise BrokerError("environment name is invalid")

    secret_name = f"ensambria/{environment}/core/email/resend"
    document = aws_cli(
        "secretsmanager", "get-secret-value", "--secret-id", secret_name,
    )
    if document.get("Name") != secret_name:
        raise BrokerError("Resend secret response name does not match the requested secret")

    value = document.get("SecretString")
    if not isinstance(value, str) or not value or len(value.encode("utf-8")) > 8192:
        raise BrokerError("Resend secret value is empty or exceeds the allowed size")
    try:
        secret = json.loads(value)
    except json.JSONDecodeError as error:
        raise BrokerError("Resend secret is invalid JSON") from error

    required_fields = {"api_key", "from"}
    if type(secret) is not dict or set(secret) != required_fields:
        raise BrokerError("Resend secret does not match the required schema")

    api_key = secret["api_key"]
    sender = secret["from"]
    if (
        not isinstance(api_key, str)
        or not api_key
        or api_key != api_key.strip()
        or any(character.isspace() for character in api_key)
        or "replace_with" in api_key.casefold()
    ):
        raise BrokerError("Resend API key is missing or invalid")
    if (
        not isinstance(sender, str)
        or not sender.strip()
        or "replace_with" in sender.casefold()
    ):
        raise BrokerError("Resend sender address is missing or unresolved")
    sender_address = parseaddr(sender)[1]
    if not sender_address or "@" not in sender_address or sender_address.startswith("@") or sender_address.endswith("@"):
        raise BrokerError("Resend sender address is invalid")

    normalized = json.dumps(secret, separators=(",", ":"), ensure_ascii=True)
    if len(normalized.encode("utf-8")) > 16 * 1024:
        raise BrokerError("Resend secret exceeds the broker response size limit")
    return normalized


# ---------------------------------------------------------------------------
# Authorization: kernel-verified UID via SO_PEERCRED
# ---------------------------------------------------------------------------

def caller_name_from_uid(uid: int) -> str:
    """Return the username for uid, raising BrokerError if not an authorized service account."""
    try:
        name = pwd.getpwuid(uid).pw_name
    except KeyError as error:
        raise BrokerError("caller UID does not map to a known user") from error
    if name not in ROLE_ACCESS:
        raise BrokerError("caller is not an authorized ENSAMBRIA service account")
    return name


def peer_uid(conn: socket.socket) -> int:
    """Return the kernel-verified UID of the connected peer via SO_PEERCRED."""
    # struct ucred: pid(int32), uid(uint32), gid(uint32) — 12 bytes on Linux
    import struct
    SO_PEERCRED = 17  # Linux constant
    cred = conn.getsockopt(socket.SOL_SOCKET, SO_PEERCRED, 12)
    _pid, uid, _gid = struct.unpack("iii", cred)
    return uid


# ---------------------------------------------------------------------------
# Request handler
# ---------------------------------------------------------------------------

def handle_request(caller: str, operation: str, environment: str, name: str) -> str:
    if operation == "role":
        if name not in ROLE_ACCESS[caller]:
            raise BrokerError("service account is not authorized for this PostgreSQL role")
        return get_parameter(environment, "SecureString", name)
    elif operation == "capacity":
        if name not in CAPACITY_ACCESS[caller]:
            raise BrokerError("service account is not authorized for this pool setting")
        return get_parameter(environment, "String", name)
    elif operation == "secret" and name in {"smtp", "resend"}:
        if name not in SECRET_ACCESS.get(caller, set()):
            raise BrokerError("service account is not authorized for this secret")
        if name == "smtp":
            return get_smtp_secret(environment)
        return get_resend_secret(environment)
    elif operation == "identity" and name == "check":
        identity = aws_cli("sts", "get-caller-identity")
        if identity.get("Account") != ACCOUNT_ID:
            raise BrokerError("IAM Roles Anywhere resolved to an unexpected AWS account")
        return ACCOUNT_ID
    else:
        raise BrokerError("operation is not allowed")


def serve_connection(conn: socket.socket) -> None:
    """Read one request from conn, authorize by peer UID, write one response."""
    try:
        uid = peer_uid(conn)
        caller = caller_name_from_uid(uid)

        data = b""
        conn.settimeout(10.0)
        while b"\n" not in data:
            chunk = conn.recv(256)
            if not chunk:
                return
            data += chunk
            if len(data) > 256:
                conn.sendall(b"ERROR request too long\n")
                return

        line = data.split(b"\n", 1)[0].decode("ascii", errors="replace").strip()
        parts = line.split()
        if len(parts) != 3:
            conn.sendall(b"ERROR expected: <operation> <environment> <name>\n")
            return

        operation, environment, name = parts
        value = handle_request(caller, operation, environment, name)
        conn.sendall((value + "\n").encode())
    except BrokerError as error:
        conn.sendall(f"ERROR {error}\n".encode())
    except (OSError, subprocess.TimeoutExpired):
        conn.sendall(b"ERROR broker internal failure\n")
    finally:
        conn.close()


# ---------------------------------------------------------------------------
# Socket-activated server entry point
# ---------------------------------------------------------------------------

def systemd_accepted_connection() -> socket.socket:
    """Adopt the single connected AF_UNIX socket passed by an Accept=yes unit.

    With Accept=yes, systemd creates one service instance per incoming
    connection and passes the already-accepted connection as fd 3. It is not
    a listening socket: this process must handle exactly one request and exit.
    """
    listen_pid = os.environ.get("LISTEN_PID", "")
    listen_fds = os.environ.get("LISTEN_FDS", "")

    if not listen_pid.isdecimal() or int(listen_pid) != os.getpid():
        raise BrokerError("systemd socket activation PID does not match this process")
    if listen_fds != "1":
        raise BrokerError("systemd must pass exactly one accepted connection")

    # Do not leak socket-activation metadata into the AWS CLI subprocess.
    for variable in ("LISTEN_PID", "LISTEN_PIDFDID", "LISTEN_FDS", "LISTEN_FDNAMES"):
        os.environ.pop(variable, None)

    raw_fd = SD_LISTEN_FDS_START
    try:
        connection = socket.fromfd(raw_fd, socket.AF_UNIX, socket.SOCK_STREAM)
    except OSError as error:
        raise BrokerError("could not adopt the systemd connection socket") from error
    finally:
        try:
            os.close(raw_fd)
        except OSError:
            pass

    try:
        socket_type = connection.getsockopt(socket.SOL_SOCKET, socket.SO_TYPE)
        if socket_type != socket.SOCK_STREAM:
            raise BrokerError("systemd passed a non-stream socket")
        accepting = connection.getsockopt(socket.SOL_SOCKET, socket.SO_ACCEPTCONN)
        if accepting != 0:
            raise BrokerError(
                "systemd passed a listening socket; this broker requires Accept=yes"
            )
    except (OSError, BrokerError):
        connection.close()
        raise

    return connection


def main_server() -> int:
    """Handle the one accepted connection supplied by systemd, then exit."""
    connection = systemd_accepted_connection()
    serve_connection(connection)
    return 0


# ---------------------------------------------------------------------------
# Legacy CLI kept for deploy-time identity check only (not for service access)
# ---------------------------------------------------------------------------

def main_cli(arguments: list[str]) -> int:
    """CLI mode: only 'identity <env> check' is supported (used by deploy-staging.sh)."""
    if len(arguments) != 3:
        raise BrokerError("expected operation, environment and name")
    operation, environment, name = arguments
    if operation != "identity" or name != "check":
        raise BrokerError(
            "CLI mode only supports 'identity <env> check'; "
            "service accounts must use the Unix socket"
        )
    # CLI callers must be root (deploy script verification, not a service account)
    if os.geteuid() != 0:
        raise BrokerError("CLI identity check must run as root")
    value = handle_request("ensambria-core", operation, environment, name)
    sys.stdout.write(value)
    return 0


if __name__ == "__main__":
    # If LISTEN_FDS is set, we were socket-activated; otherwise CLI mode.
    try:
        if os.environ.get("LISTEN_FDS"):
            raise SystemExit(main_server())
        else:
            raise SystemExit(main_cli(sys.argv[1:]))
    except (BrokerError, OSError, subprocess.TimeoutExpired) as exc:
        print(f"ENSAMBRIA AWS secret broker failed: {exc}", file=sys.stderr)
        raise SystemExit(1)
