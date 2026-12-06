#!/usr/bin/python3
"""Narrow SSM Parameter Store broker for unprivileged ENSAMBRIA services.

Runs as root only through a root-owned sudoers entry. The invoking systemd
account is read from SUDO_USER and is authorized for a fixed set of PostgreSQL
login roles and pool parameters. The app-principal private key and AWS config
remain root-only; decrypted values are emitted only to the requesting process.
"""

from __future__ import annotations

import json
import os
import pwd
import re
import shutil
import subprocess
import sys
from typing import Any

AWS_PROFILE = "ensambria-staging"
AWS_REGION = "us-east-1"
AWS_CONFIG_FILE = "/root/.aws/config"
AWS_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
ACCOUNT_ID = "939529920494"

ROLE_ACCESS = {
    "ensambria-core": {
        "core_identity_auth_runtime",
        "core_email_worker",
        "core_outbox_relay",
    },
    "ensambria-core-migrator": {"core_migrator"},
    "ensambria-business": {
        "core_identity_auth_runtime",
        "core_tenancy_runtime",
        "business_establishment_catalog_runtime",
    },
}
CAPACITY_ACCESS = {
    "ensambria-core": {"client-pool-max", "worker-pool-max"},
    "ensambria-business": {"client-pool-max"},
    "ensambria-core-migrator": set(),
}
ENVIRONMENT_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,31}$")
ROLE_PATTERN = re.compile(r"^[a-z_][a-z0-9_]{0,62}$")
HOST_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9.-]{0,252}$")
DATABASE_PATTERN = re.compile(r"^[A-Za-z0-9_-]{1,63}$")


class BrokerError(Exception):
    pass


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
    if (
        not isinstance(prefix, str)
        or (prefix != postgres_root and not prefix.startswith(postgres_root + "/"))
        or len(prefix) > 480
        or "//" in prefix
        or any(part in {"", ".", ".."} for part in prefix.strip("/").split("/"))
        or not re.fullmatch(r"/[A-Za-z0-9_./-]+", prefix)
    ):
        raise BrokerError("PostgreSQL credential prefix is outside the approved environment path")
    return f"{prefix.rstrip('/')}/{role}"


def caller_identity() -> str:
    caller = os.environ.get("SUDO_USER", "")
    caller_uid = os.environ.get("SUDO_UID", "")
    if os.geteuid() != 0 or not caller or not caller_uid.isdecimal():
        raise BrokerError("caller is not an authorized ENSAMBRIA service account")
    try:
        authenticated_caller = pwd.getpwuid(int(caller_uid)).pw_name
    except KeyError as error:
        raise BrokerError("sudo caller identity is invalid") from error
    if caller != authenticated_caller or caller not in ROLE_ACCESS:
        raise BrokerError("caller is not an authorized ENSAMBRIA service account")
    return caller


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
        raise BrokerError("AWS Systems Manager request failed")
    try:
        document = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise BrokerError("AWS Systems Manager returned invalid JSON") from error
    if not isinstance(document, dict):
        raise BrokerError("AWS Systems Manager returned an invalid response")
    return document


def get_parameter(environment: str, parameter_type: str, name: str) -> str:
    if not ENVIRONMENT_PATTERN.fullmatch(environment):
        raise BrokerError("environment name is invalid")
    if parameter_type == "SecureString":
        if not ROLE_PATTERN.fullmatch(name):
            raise BrokerError("PostgreSQL role name is invalid")

        # Resolve the existing installer-managed prefix; never assume a
        # particular directory name such as "credentials".
        prefix_parameter_name = postgres_secret_prefix_parameter_name(environment)
        prefix_document = aws_cli(
            "ssm", "get-parameter", "--name", prefix_parameter_name
        )
        prefix_parameter = prefix_document.get("Parameter")
        if not isinstance(prefix_parameter, dict):
            raise BrokerError("PostgreSQL credential prefix parameter is invalid")
        if prefix_parameter.get("Name") != prefix_parameter_name or prefix_parameter.get("Type") != "String":
            raise BrokerError("PostgreSQL credential prefix must be the expected SSM String")
        prefix = prefix_parameter.get("Value")
        parameter_name = postgres_role_parameter_name(environment, prefix, name)
        document = aws_cli(
            "ssm", "get-parameter", "--name", parameter_name,
            "--with-decryption",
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


def main(arguments: list[str]) -> int:
    if len(arguments) != 3:
        raise BrokerError("expected operation, environment and role/capacity name")
    caller = caller_identity()
    operation, environment, name = arguments
    if operation == "role":
        if name not in ROLE_ACCESS[caller]:
            raise BrokerError("service account is not authorized for this PostgreSQL role")
        value = get_parameter(environment, "SecureString", name)
    elif operation == "capacity":
        if name not in CAPACITY_ACCESS[caller]:
            raise BrokerError("service account is not authorized for this pool setting")
        value = get_parameter(environment, "String", name)
    elif operation == "identity" and name == "check":
        identity = aws_cli("sts", "get-caller-identity")
        if identity.get("Account") != ACCOUNT_ID:
            raise BrokerError("IAM Roles Anywhere resolved to an unexpected AWS account")
        value = ACCOUNT_ID
    else:
        raise BrokerError("operation is not allowed")

    sys.stdout.write(value)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main(sys.argv[1:]))
    except (BrokerError, OSError, subprocess.TimeoutExpired):
        print("ENSAMBRIA PostgreSQL SSM broker failed", file=sys.stderr)
        raise SystemExit(1)
